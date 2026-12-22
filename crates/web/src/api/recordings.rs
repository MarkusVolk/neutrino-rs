//! The recordings of the box.

use super::{Answer, Call, Problem, found_file, items, json, problem};
use crate::http::{Body, Response};
use crate::recordings::{Recording, clean, describe, files, find, now};
use nn_record::episodes::{genre_group, is_documentary};
use nn_record::library;
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::PathBuf;

fn base(call: &Call) -> PathBuf {
    clean(call.site.tv.record_dir())
}

fn time(call: &Call) -> i64 {
    call.site.access.surroundings().now()
}

fn recording_json(call: &Call, recording: &Recording) -> Value {
    let mut out = json!({
        "id": recording.id,
        "file": recording.file,
        "title": recording.title,
        "info": recording.info,
        "channel": recording.channel,
        "length": recording.minutes,
        "time": recording.time,
        "size": recording.size,
        "cover": recording.cover.is_some(),
        "busy": recording.is_busy,
    });
    let texts = [
        ("serie", recording.series.as_str()),
        ("series", recording.of_series()),
        ("episode_name", &recording.episode_name),
    ];
    for (name, text) in texts.into_iter().filter(|(_, text)| !text.is_empty()) {
        out[name] = text.into();
    }
    if recording.is_episode {
        out["episode"] = true.into();
    }
    let genre = recording.genre;
    if genre_group(genre) != 0 {
        out["genre_class"] = genre_group(genre).into();
        out["genre"] = call.site.tv.genre(genre & 0xf0).into();
        if genre & 0x0f != 0 {
            out["genre_detail"] = call.site.tv.genre(genre).into();
        }
        if is_documentary(genre) {
            out["documentary"] = true.into();
        }
    }
    if let Some((time, is_wide)) = recording.cover {
        out["cover_time"] = time.into();
        out["cover_wide"] = is_wide.into();
    }
    out
}

/// The recording the path of the request names: below the record directory, and in full.
fn wanted(call: &Call) -> Result<(String, PathBuf), Problem> {
    let base = base(call);
    let file = find(&base, call.arg()).ok_or_else(|| problem(404, "no-such-recording", "no such recording"))?;
    let path = base.join(&file);
    Ok((file, path))
}

pub fn list(call: &Call) -> Answer {
    let (base, now) = (base(call), time(call));
    let list = files(&base).into_iter().map(|file| recording_json(call, &describe(&base, &file, now)));
    let mut answer = items(list);
    answer["dir"] = base.to_string_lossy().into();
    Ok(json(200, &answer))
}

/// What a player asks for: the last bytes or from one on, with or without an end. None for the whole file.
fn range(header: &str) -> Option<(i64, Option<i64>)> {
    let (from, to) = header.strip_prefix("bytes=")?.split_once('-')?;
    match from {
        "" => Some((-to.parse().ok()?, None)),
        from => Some((from.parse().ok()?, to.split(',').next().and_then(|to| to.trim().parse().ok()))),
    }
}

/// The recording itself, from a byte on where the player asks, so that it can seek.
pub fn file(call: &Call) -> Answer {
    let (_, path) = wanted(call)?;
    let answer = found_file(&path, "video/mp2t");
    let answer = answer.ok_or_else(|| problem(404, "no-such-recording", "no such recording"))?;
    let answer = answer.with("Accept-Ranges", "bytes");
    let Some((from, to)) = range(call.request.headers.get("Range")) else { return Ok(answer) };
    let size = answer.body.len() as i64;
    let from = if from < 0 || call.request.headers.get("Range").starts_with("bytes=-") {
        size.saturating_add(from).max(0)
    } else {
        from
    };
    if from >= size {
        return Err(problem(416, "out-of-range", "the range lies outside the file")
            .with("Accept-Ranges", "bytes")
            .with("Content-Range", format!("bytes */{size}")));
    }
    let to = to.filter(|to| (from..size).contains(to)).unwrap_or(size - 1);
    let Body::File { file, .. } = answer.body else { return Ok(answer) };
    let mut part = Response::new(206);
    part.headers = answer.headers;
    part.body = Body::File { file, start: from as u64, len: (to - from + 1) as u64 };
    Ok(part.with("Content-Range", format!("bytes {from}-{to}/{size}")))
}

pub fn cover(call: &Call) -> Answer {
    let (_, path) = wanted(call)?;
    let answer = found_file(&path.with_extension("jpg"), "image/jpeg");
    let answer = answer.ok_or_else(|| problem(404, "no-such-cover", "the recording has no cover"))?;
    // the page asks with the time of the cover in the address
    Ok(answer.with("Cache-Control", "private, max-age=2592000, immutable"))
}

/// Fetches covers for the recordings that have none, or a wide one.
pub fn covers(call: &Call) -> Answer {
    let (base, now) = (base(call), time(call));
    let mut queued = 0;
    for file in files(&base) {
        let recording = describe(&base, &file, now);
        if !matches!(recording.cover, Some((_, false))) {
            queued += u32::from(call.site.tv.fetch_cover(&base.join(file), recording.is_busy));
        }
    }
    Ok(json(200, &json!({"queued": queued})))
}

pub fn play(call: &Call) -> Answer {
    let (file, path) = wanted(call)?;
    let tv = &call.site.tv;
    if tv.is_playing() {
        return Err(problem(409, "busy", "the box plays something already"));
    }
    match tv.play(&path, &describe(&base(call), &file, time(call)).title) {
        true => Ok(Response::new(202)),
        false => Err(problem(503, "busy", "the box did not take the playback")),
    }
}

fn not_busy(call: &Call, path: &std::path::Path) -> Result<(), Problem> {
    match library::is_busy(path, now(time(call))) {
        true => Err(problem(409, "busy", "the recording is still being written")),
        false => Ok(()),
    }
}

pub fn delete(call: &Call) -> Answer {
    let (_, path) = wanted(call)?;
    not_busy(call, &path)?;
    library::delete(&path)
        .map_err(|e| problem(500, "not-deleted", format!("the recording could not be deleted: {e}")))?;
    Ok(Response::new(204))
}

pub fn rename(call: &Call) -> Answer {
    let title = call.body(&["title"], &["title"])?.text("title", 200)?;
    let (_, path) = wanted(call)?;
    let title = crate::text::trim(&title);
    if title.is_empty() {
        return Err(problem(400, "bad-string", "title is empty"));
    }
    not_busy(call, &path)?;
    let surroundings = call.site.access.surroundings();
    let local = |at: std::time::SystemTime| {
        let at = at.duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default();
        surroundings.local(at.as_secs() as i64)
    };
    let new = library::rename(&path, title, local).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => problem(409, "exists", "a recording of that name is there already"),
        _ => problem(500, "not-renamed", format!("the recording could not be renamed: {e}")),
    })?;
    let base = base(call);
    let file = new.strip_prefix(&base).unwrap_or(&new).to_string_lossy();
    Ok(json(200, &recording_json(call, &describe(&base, &file, time(call)))))
}
