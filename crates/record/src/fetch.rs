//! A film of a media library as a recording: `ffmpeg` brings it, whatever it comes as, without coding it again.

use crate::names::{LocalTime, free_base, with_suffix};
use crate::recording::{Kind, Programme, base_for, describe};
use crate::{Drives, Options, library};
use nn_dvb::ChannelId;
use std::fs;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// Until it is whole; no list of films shows it.
const PART: &str = ".ts.part";
/// What nobody has written to for so long was left by a box that was switched off.
const LEFT: Duration = Duration::from_secs(3600);
/// Seconds. No film is longer, but a stream that never ends would fill the drive.
const LONGEST: &str = "36000";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    pub address: String,
    pub channel: ChannelId,
    pub channel_name: String,
    pub programme: Programme,
    /// How long it should be, 0 if nobody knows.
    pub length: Duration,
    /// Where to, else to the directory of the settings.
    pub directory: Option<PathBuf>,
    /// If much is missing at the end, it is as if it had failed.
    pub only_whole: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub path: PathBuf,
    /// False if much is missing at the end.
    pub is_whole: bool,
}

/// Takes minutes. `ErrorKind::Interrupted` if it was stopped.
pub fn fetch(job: &Fetch, options: &Options, drives: &Drives, now: &LocalTime, stop: &AtomicBool) -> Result<Fetched> {
    fetch_by("ffmpeg", job, options, drives, now, stop)
}

fn fetch_by(
    program: &str,
    job: &Fetch,
    options: &Options,
    drives: &Drives,
    now: &LocalTime,
    stop: &AtomicBool,
) -> Result<Fetched> {
    let wanted: Vec<_> = job.directory.iter().chain([&options.directory]).map(PathBuf::as_path).collect();
    let dir = drives.choose(&wanted)?;
    let base = base_for(options, dir, Kind::Recording, &job.channel_name, &job.programme, now);
    let base = base.map_err(|e| Error::other(e.to_string()))?;
    clean(base.parent().unwrap_or(dir));
    let part = with_suffix(&base, PART);
    let loaded = load(program, &job.address, &part, stop).and_then(|length| {
        let is_whole = length >= job.length.mul_f32(0.9);
        if job.only_whole && !is_whole {
            return Err(Error::other("the end is missing"));
        }
        // a recording from the tuner may have taken the name meanwhile
        let base = free_base(&base, "").ok_or_else(|| Error::other("no free name"))?;
        let path = with_suffix(&base, ".ts");
        let mut info = describe(job.channel, &job.channel_name, &job.programme);
        info.mode = 1;
        info.minutes = u32::try_from((length.as_secs() + 30) / 60).unwrap_or(0);
        // first, so that the film is never without it
        info.save(&path)?;
        fs::rename(&part, &path)?;
        library::has_ended(&path);
        Ok(Fetched { path, is_whole })
    });
    if loaded.is_err() {
        let _ = fs::remove_file(&part);
    }
    loaded
}

/// How long it is.
fn load(program: &str, address: &str, part: &Path, stop: &AtomicBool) -> Result<Duration> {
    let mut command = Command::new("nice");
    command.args(["-n", "19", program, "-nostdin", "-loglevel", "error", "-nostats", "-progress", "pipe:1"]);
    // a list from the network must not name files of the box
    command.args(["-protocol_whitelist", "http,https,tls,tcp,crypto,data", "-user_agent", "neutrino-rs"]);
    command.args(["-rw_timeout", "30000000", "-reconnect", "1", "-reconnect_streamed", "1"]);
    command.args(["-reconnect_on_network_error", "1", "-reconnect_delay_max", "30", "-i", address]);
    command.args(["-sn", "-dn", "-c", "copy", "-t", LONGEST, "-f", "mpegts", "-y"]).arg(part);
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let errors = child.stderr.take();
    let errors = std::thread::spawn(move || last_line(errors));
    let length = follow(&mut child, stop);
    if length.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let why = errors.join().unwrap_or_default();
    let length = length?;
    match status.success() && !length.is_zero() {
        true => Ok(length),
        false if why.is_empty() => Err(Error::other(format!("ffmpeg: {status}"))),
        false => Err(Error::other(why)),
    }
}

pub(crate) fn last_line(from: Option<impl Read>) -> String {
    let mut last = String::new();
    for line in from.into_iter().flat_map(|from| BufReader::new(from).split(b'\n')).map_while(Result::ok) {
        last = String::from_utf8_lossy(&line).trim().to_owned();
    }
    last
}

/// Reads how far it is until it ends.
fn follow(child: &mut Child, stop: &AtomicBool) -> Result<Duration> {
    let mut length = Duration::ZERO;
    let Some(out) = child.stdout.take() else { return Ok(length) };
    for line in BufReader::new(out).lines() {
        if stop.load(Relaxed) {
            return Err(ErrorKind::Interrupted.into());
        }
        let line = line?;
        if let Some(at) = line.strip_prefix("out_time_us=").and_then(|at| at.trim().parse().ok()) {
            length = Duration::from_micros(at);
        }
    }
    Ok(length)
}

fn clean(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let is_part = entry.file_name().to_string_lossy().ends_with(PART);
        let changed = entry.metadata().and_then(|about| about.modified());
        if is_part && changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LEFT)) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MovieInfo;
    use crate::testing::Dir;
    use nn_config::Settings;
    use std::os::unix::fs::PermissionsExt;
    use std::time::SystemTime;

    const NOW: LocalTime = LocalTime { year: 2033, month: 5, day: 8, hour: 1, minute: 2, second: 3 };

    #[test]
    fn a_film_becomes_a_recording() {
        let dir = Dir::new("fetch");
        let program = dir.path("ffmpeg");
        let settings = Settings::load(dir.path("neutrino.conf")).unwrap();
        let run_as = |script: &str, stop: bool, only_whole: bool| {
            fs::write(&program, format!("#!/bin/sh\nfor last; do :; done\n{script}\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let programme = Programme { title: "A film".into(), description: "Text".into(), ..Programme::default() };
            let job = Fetch {
                address: "https://a/b.mp4".into(),
                channel: ChannelId(7),
                channel_name: "One".into(),
                programme,
                length: Duration::from_secs(600),
                directory: only_whole.then(|| dir.path("own")),
                only_whole,
            };
            let options = Options { directory: dir.path("films"), ..Options::from_settings(&settings) };
            let drives = Drives { memory: true, ..Drives::default() };
            fetch_by(program.to_str().unwrap(), &job, &options, &drives, &NOW, &AtomicBool::new(stop))
        };
        let run = |script: &str, stop: bool| run_as(script, stop, false);
        let names = || {
            let mut names: Vec<_> = fs::read_dir(dir.path("films")).unwrap().map(|e| e.unwrap().file_name()).collect();
            names.sort();
            names
        };
        fs::create_dir_all(dir.path("films")).unwrap();
        let left = fs::File::create(dir.path("films/old.ts.part")).unwrap();
        left.set_modified(SystemTime::now() - 2 * LEFT).unwrap();
        fs::write(dir.path("films/other.ts.part"), "").unwrap();

        let done = run("echo film > \"$last\"; echo out_time_us=N/A; echo out_time_us=598000000", false).unwrap();
        assert!(done.is_whole && done.path.extension().is_some_and(|ending| ending == "ts"));
        assert_eq!(fs::read(&done.path).unwrap(), b"film\n");
        let info = MovieInfo::load(&done.path).unwrap().unwrap();
        assert_eq!((info.title.as_str(), info.channel, info.minutes, info.mode), ("A film", 7, 10, 1));
        assert_eq!(names().len(), 3);
        assert!(names().contains(&"other.ts.part".into()));
        // much of it is missing
        let short = run("echo film > \"$last\"; echo out_time_us=300000000", false).unwrap();
        assert!(!short.is_whole && short.path != done.path);
        // nothing is left of one that failed or was stopped
        let failed = run("echo film > \"$last\"; echo first >&2; echo not there >&2; exit 1", false);
        assert_eq!(failed.unwrap_err().to_string(), "not there");
        let stopped = run("echo film > \"$last\"; echo out_time_us=1; exec sleep 20", true);
        assert_eq!(stopped.unwrap_err().kind(), ErrorKind::Interrupted);
        assert_eq!(names().len(), 5);
        // the tuner began a recording of the same name after it
        let taken = "echo tuner > \"${last%.part}\"; echo film > \"$last\"; echo out_time_us=598000000";
        let beside = run(taken, false).unwrap();
        assert_eq!(fs::read(&beside.path).unwrap(), b"film\n");
        assert_eq!(names().len(), 8);
        // one beside a recording goes where that goes, and only as a whole
        fs::create_dir_all(dir.path("own")).unwrap();
        assert!(run_as("echo film > \"$last\"; echo out_time_us=300000000", false, true).is_err());
        assert_eq!(fs::read_dir(dir.path("own")).unwrap().count(), 0);
        let own = run_as("echo film > \"$last\"; echo out_time_us=598000000", false, true).unwrap();
        assert!(own.path.starts_with(dir.path("own")));
    }
}
