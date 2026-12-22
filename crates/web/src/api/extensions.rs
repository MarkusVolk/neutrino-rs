//! Pages that plugins add to the web interface: `ext/<id>/ext.json` and `ext/<id>/page.js` below its directory, not
//! below the one that replaces its files, which can be written to. A page runs the one command named there, with
//! arguments of its own but without a shell, at the level given. It may leave files in the directory named there.

use super::{Answer, Call, Problem, items, json, parse_uint, problem};
use crate::access::Level;
use crate::json::{parse, text};
use crate::site::Site;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{self, Advice, AtFlags, FlockOperation, Mode, OFlags, Timestamps};
use rustix::io::Errno;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Write, pipe};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The largest piece of a file.
pub const MOST_PIECE: usize = 4 * 1024 * 1024;
const MOST_FILE: u64 = 1 << 42;
const MOST_OUTPUT: usize = 256 * 1024;
const RUN_TIME: Duration = Duration::from_secs(120);
/// So much stays free for recordings, on a small drive a tenth.
const RESERVE: u64 = 5 << 30;

struct Extension {
    id: String,
    title: String,
    icon: String,
    command: String,
    upload: String,
    level: Level,
}

fn is_id(id: &str) -> bool {
    let is_good = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    (1..=32).contains(&id.len()) && id.bytes().all(is_good)
}

fn load(site: &Site, id: &str) -> Option<Extension> {
    if !is_id(id) {
        return None;
    }
    let file: Value =
        serde_json::from_slice(&std::fs::read(site.own_file(&format!("ext/{id}/ext.json"))).ok()?).ok()?;
    file.is_object().then(|| Extension {
        id: id.into(),
        title: file["title"].as_str().unwrap_or(id).into(),
        icon: text(&file, "icon"),
        command: text(&file, "command"),
        upload: text(&file, "upload"),
        level: if file["level"] == "write" { Level::Write } else { Level::System },
    })
}

/// Whether the caller may send a piece of a file; only then is a large body read.
pub fn takes_pieces(site: &Site, id: &str, level: Level) -> bool {
    load(site, id).is_some_and(|extension| level >= extension.level)
}

pub fn list(call: &Call) -> Answer {
    let entries = std::fs::read_dir(call.site.own_file("ext")).into_iter().flatten().flatten();
    let mut ids: Vec<String> = entries.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    ids.sort();
    let list = ids.iter().filter_map(|id| load(call.site, id)).map(|extension| {
        json!({"id": extension.id, "title": extension.title, "icon": extension.icon,
            "level": extension.level.name()})
    });
    Ok(json(200, &items(list)))
}

fn allowed(call: &Call, extension: &Extension) -> Result<(), Problem> {
    match call.level() >= extension.level {
        true => Ok(()),
        false => Err(problem(403, "not-permitted", "this extension is not open to this caller")),
    }
}

pub fn run(call: &Call) -> Answer {
    let extension = load(call.site, call.arg());
    let extension = extension.ok_or_else(|| problem(404, "no-such-extension", "no such extension"))?;
    allowed(call, &extension)?;
    let command = Path::new(&extension.command);
    if !command.is_absolute() || fs::access(command, fs::Access::EXEC_OK).is_err() {
        return Err(problem(404, "no-command", "the command of this extension is not installed"));
    }
    let bad = || problem(400, "bad-body", "the body is {\"args\": [up to 32 strings]}");
    let Some(Value::Object(body)) = parse(&call.request.body) else { return Err(bad()) };
    let list = body.get("args").and_then(Value::as_array).filter(|list| body.len() == 1 && list.len() <= 32);
    let args = list.ok_or_else(bad)?.iter().map(|arg| {
        let arg = arg.as_str().filter(|arg| arg.len() <= 4096 && !arg.contains('\0'));
        arg.ok_or_else(|| problem(400, "bad-body", "every argument is a string of at most 4096 bytes"))
    });
    let args = args.collect::<Result<Vec<_>, _>>()?;
    let result = execute(command, &args, RUN_TIME);
    let (status, output) = result.map_err(|_| problem(500, "not-started", "the command did not start"))?;
    Ok(json(200, &json!({"status": status, "output": output})))
}

/// Runs a program without a shell and collects what it writes. It ends when it has closed its output, or is killed;
/// the status is -1 then.
fn execute(command: &Path, args: &[&str], most: Duration) -> std::io::Result<(i32, String)> {
    let (mut reader, writer) = pipe()?;
    let mut child = {
        let mut command = Command::new(command);
        command.args(args).stdin(Stdio::null()).stdout(writer.try_clone()?).stderr(writer);
        command.spawn()?
        // the ends for writing close here, else the output would never end
    };
    let end = Instant::now() + most;
    let mut output = Vec::new();
    let mut part = [0; 4096];
    let is_done = loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break false;
        }
        let left = Timespec::try_from(left).ok();
        match poll(&mut [PollFd::new(&reader, PollFlags::IN)], left.as_ref()) {
            Ok(1..) => {}
            Ok(_) | Err(Errno::INTR) => continue,
            Err(_) => break false,
        }
        match reader.read(&mut part) {
            Ok(0) => break true,
            Ok(len) if output.len() < MOST_OUTPUT => output.extend_from_slice(&part[..len]),
            Ok(_) => {}
            Err(_) => break false,
        }
    };
    if !is_done {
        let _ = child.kill();
    }
    let status = child.wait()?;
    Ok((status.code().filter(|_| is_done).unwrap_or(-1), crate::text::into_string(output)))
}

/// A name for a file, with folders before it or without, nothing hidden and nothing that leads out of the directory.
fn is_path(path: &str) -> bool {
    let is_name = |name: &str| {
        (1..=200).contains(&name.len()) && !name.starts_with('.') && !name.bytes().any(|b| b < 0x20 || b == 0x7f)
    };
    path.len() <= 1000 && path.split('/').all(is_name)
}

fn not_written(e: impl Into<std::io::Error>) -> Problem {
    problem(500, "not-written", e.into().to_string())
}

/// Takes a piece of a file: `?name=&offset=&size=&modified=`, the last in milliseconds since 1970. A piece that does
/// not go on where the last one ended gets what is there as `received`, so a lost connection costs one piece, and
/// the first piece of a file that is there already is answered as complete. Until the last one the file has a name
/// with its size and time, so another one of that name is not taken for its rest.
pub fn upload(call: &Call) -> Answer {
    let extension = load(call.site, call.arg()).filter(|extension| extension.upload.starts_with('/'));
    let extension =
        extension.ok_or_else(|| problem(404, "no-such-extension", "no such extension, or it takes no files"))?;
    allowed(call, &extension)?;
    let piece = &call.request.body;
    let number = |name| call.query(name).and_then(parse_uint);
    let path = call.query("name").filter(|path| is_path(path));
    let (Some(path), Some(offset), Some(size), Some(modified)) =
        (path, number("offset"), number("size"), number("modified"))
    else {
        return Err(bad_query());
    };
    let rest = size.checked_sub(offset).filter(|_| (1..=MOST_FILE).contains(&size)).ok_or_else(bad_query)?;
    if piece.len() as u64 > rest || piece.is_empty() && rest > 0 {
        return Err(bad_query());
    }
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let top = fs::open(extension.upload.as_str(), dir_flags, Mode::empty())
        .map_err(|_| problem(409, "no-upload-directory", "the directory for the files is not there"))?;
    // one piece at a time
    fs::flock(&top, FlockOperation::LockExclusive).map_err(not_written)?;
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let mut dir = top.try_clone().map_err(not_written)?;
    for folder in folders.split('/').filter(|folder| !folder.is_empty()) {
        // it may be there already; what else is wrong, opening it tells
        let _ = fs::mkdirat(&dir, folder, Mode::from_raw_mode(0o755));
        dir = fs::openat(&dir, folder, dir_flags, Mode::empty()).map_err(not_written)?;
    }
    if offset == 0 && is_there(&dir, name, size, modified) {
        return Ok(json(200, &json!({"received": size, "complete": true})));
    }

    let part = format!("{name}.{size}.{modified}.part");
    let create = if offset == 0 { OFlags::CREATE } else { OFlags::empty() };
    let flags = OFlags::WRONLY | OFlags::APPEND | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | create;
    let file = match fs::openat(&dir, part.as_str(), flags, Mode::from_raw_mode(0o644)) {
        Ok(file) => Some(File::from(file)),
        // not begun, or deleted since
        Err(Errno::NOENT) => None,
        Err(_) => return Err(problem(500, "not-written", "the file cannot be opened")),
    };
    let about = file.as_ref().and_then(|file| file.metadata().ok());
    if file.is_some() && !about.as_ref().is_some_and(|about| about.is_file()) {
        return Err(problem(500, "not-written", "the file cannot be opened"));
    }
    let received = about.map_or(0, |about| about.len());
    let Some(mut file) = file.filter(|_| received == offset) else {
        return Err(problem(409, "other-offset", "the next piece starts elsewhere").extra("received", received));
    };
    let space = fs::fstatvfs(&dir).map(|fs| (fs.f_blocks * fs.f_frsize, fs.f_bavail * fs.f_frsize));
    if !space.is_ok_and(|(all, free)| free >= rest + RESERVE.min(all / 10)) {
        if offset == 0 {
            let _ = fs::unlinkat(&dir, part.as_str(), AtFlags::empty());
        }
        return Err(problem(507, "no-space", "not enough space on the drive"));
    }
    if let Err(e) = file.write_all(piece) {
        if file.set_len(offset).is_err() {
            let _ = fs::unlinkat(&dir, part.as_str(), AtFlags::empty());
        }
        let is_full = Errno::from_io_error(&e) == Some(Errno::NOSPC);
        return Err(match is_full {
            true => problem(507, "no-space", e.to_string()),
            false => not_written(e),
        });
    }
    let received = offset + piece.len() as u64;
    let is_complete = received == size;
    if is_complete {
        let time = fs::Timespec { tv_sec: (modified / 1000) as i64, tv_nsec: (modified % 1000 * 1_000_000) as _ };
        let _ = fs::futimens(&file, &Timestamps { last_access: time, last_modification: time });
    }
    // a recording must not wait for what piled up in memory
    fs::fdatasync(&file).map_err(not_written)?;
    let _ = fs::fadvise(&file, 0, None, Advice::DontNeed);
    if is_complete {
        fs::renameat(&dir, part.as_str(), &dir, name).map_err(not_written)?;
    }
    Ok(json(200, &json!({"received": received, "complete": is_complete})))
}

fn bad_query() -> Problem {
    problem(400, "bad-query", "name is that of a file, below folders or not, the piece at offset is within size")
}

/// The file came before, whole.
fn is_there(dir: &OwnedFd, name: &str, size: u64, modified: u64) -> bool {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let Ok(file) = fs::openat(dir, name, flags, Mode::empty()) else { return false };
    let Ok(about) = File::from(file).metadata() else { return false };
    let time = about.mtime().wrapping_mul(1000).wrapping_add(about.mtime_nsec() / 1_000_000);
    about.is_file() && about.len() == size && u64::try_from(time) == Ok(modified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(["a", "a b/c.txt", "ä/ö"].into_iter().all(is_path));
        let long = "x".repeat(201);
        for path in ["", "/a", "a/", "a//b", "..", "a/../b", ".hidden", "a/.b", "a\nb", "a\x7f", &long] {
            assert!(!is_path(path), "{path:?}");
        }
        assert!(is_id("a-b_1") && !is_id("") && !is_id("..") && !is_id("A") && !is_id(&"a".repeat(33)));
    }

    #[test]
    fn programs() {
        let run = |script: &str, most| execute(Path::new("/bin/sh"), &["-c", script], most).unwrap();
        let long = Duration::from_secs(20);
        assert_eq!(run("echo out; echo err >&2; exit 3", long), (3, "out\nerr\n".into()));
        assert_eq!(run("kill -9 $$", long), (-1, String::new()));
        assert_eq!(run("echo x; exec sleep 20", Duration::from_millis(200)), (-1, "x\n".into()));
        let (status, output) = run("head -c 1000000 /dev/zero", long);
        assert!(status == 0 && (MOST_OUTPUT..MOST_OUTPUT + 4096).contains(&output.len()));
        assert!(execute(Path::new("/none"), &[], long).is_err());
    }
}
