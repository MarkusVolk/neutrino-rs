//! A station of the internet as music files: each song has one of its own, as far as the station names them. The sound
//! stays as the station sends it.

mod frames;
mod songs;

use crate::Drives;
use crate::fetch::last_line;
use crate::names::LocalTime;
use frames::Kind;
use songs::{Names, Songs, clean, file_name};
use std::fs;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Microseconds without a sign of the station.
const PATIENCE: &str = "30000000";
/// Until it is called again.
const PAUSE: Duration = Duration::from_secs(3);
/// How often without an answer.
const TRIES: u32 = 10;
/// One that was there for so long counts as good, however it ended.
const GOOD: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub address: String,
    pub station: String,
    pub directory: PathBuf,
    /// It ends by itself then.
    pub longest: Duration,
    /// The word for a song without its beginning or its end.
    pub unfinished: String,
}

/// Goes on until it is stopped. What there is of it stays, also if the station goes away. The answer is how many files
/// there are.
pub fn record(job: &Job, drives: &Drives, now: &LocalTime, stop: &AtomicBool) -> Result<usize> {
    record_by(["curl", "ffprobe", "ffmpeg"], job, drives, now, stop)
}

fn record_by(
    [curl, probe, program]: [&str; 3],
    job: &Job,
    drives: &Drives,
    now: &LocalTime,
    stop: &AtomicBool,
) -> Result<usize> {
    let station = file_name(&job.station);
    let names = Names {
        directory: job.directory.join(&station),
        station: job.station.clone(),
        plain: format!("{station}{}", now.stamp()),
        unfinished: job.unfinished.clone(),
    };
    drives.prepare(&names.directory)?;
    clean(&names.directory);
    let until = Instant::now() + job.longest;
    let (mut songs, mut tries) = (None, 0);
    loop {
        let since = Instant::now();
        let listened = Station::call(curl, &job.address).and_then(|mut station| {
            let Some(kind) = station.kind else { return Ok(false) };
            let songs = songs.get_or_insert_with(|| Songs::new(kind, names.clone()));
            let heard = station.listen(songs, || stop.load(Relaxed) || Instant::now() >= until);
            songs.end()?;
            heard.map(|()| true)
        });
        // one that cannot be written to does not get better
        let is_over = stop.load(Relaxed) || Instant::now() >= until;
        let kept = songs.as_ref().map_or(0, |songs| songs.kept);
        let why = match listened {
            Ok(false) if kept == 0 => {
                let longest = until.saturating_duration_since(Instant::now());
                return record_whole([probe, program], job, &names, longest, stop).map(|()| 1);
            }
            Ok(_) => Error::other("nothing was sent"),
            Err(why) => why,
        };
        tries = if since.elapsed() > GOOD { 1 } else { tries + 1 };
        // nobody was ever there: more tries do not help
        let is_hopeless = tries >= TRIES || songs.is_none() || why.kind() == ErrorKind::StorageFull;
        if is_over || is_hopeless {
            let _ = fs::remove_dir(&names.directory);
            return if kept > 0 { Ok(kept) } else { Err(why) };
        }
        println!("[radio] {}: {why}, once more", job.address);
        let again = Instant::now() + PAUSE;
        while Instant::now() < again && !stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The connection to one.
struct Station {
    child: Child,
    sends: BufReader<std::process::ChildStdout>,
    /// None if it is nothing that can be cut here.
    kind: Option<Kind>,
    /// So many bytes of sound stand between two titles.
    apart: Option<usize>,
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Station {
    fn call(program: &str, address: &str) -> Result<Self> {
        let mut command = Command::new(program);
        command.args(["-sSfLgi", "--suppress-connect-headers", "--proto", "=http,https", "--max-redirs", "10"]);
        // old servers answer in a way of their own
        command.args(["--http0.9", "--connect-timeout", "10", "--speed-limit", "1", "--speed-time", "30"]);
        command.args(["-A", "neutrino-rs", "-H", "Icy-MetaData: 1", "--url", address]);
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let sends = child.stdout.take().ok_or(ErrorKind::BrokenPipe)?;
        let mut station = Self { child, sends: BufReader::new(sends), kind: None, apart: None };
        let head = match station.head() {
            Ok(head) => head,
            Err(e) => {
                let why = last_line(station.child.stderr.take());
                return Err(if why.is_empty() { e } else { Error::other(why) });
            }
        };
        let value = |name: &str| {
            let lines = head.lines().filter_map(|line| line.split_once(':'));
            let mut found = lines.filter(|(key, _)| key.trim().eq_ignore_ascii_case(name));
            found.next().map(|(_, value)| value.trim().to_lowercase())
        };
        let sent = value("content-type").unwrap_or_default();
        station.kind = match sent.split(';').next().unwrap_or_default() {
            "audio/mpeg" | "audio/mp3" | "audio/mpg" | "audio/x-mpeg" => Some(Kind::Mpeg),
            "audio/aac" | "audio/aacp" | "audio/x-aac" => Some(Kind::Aac),
            "application/ogg" | "audio/ogg" | "audio/opus" => Some(Kind::Ogg),
            _ => None,
        };
        station.apart = value("icy-metaint").and_then(|apart| apart.parse().ok()).filter(|apart| *apart > 0);
        Ok(station)
    }

    /// The last one, after those that lead elsewhere.
    fn head(&mut self) -> Result<String> {
        loop {
            let mut head = String::new();
            loop {
                let mut line = Vec::new();
                // what is no head has no end either
                if self.sends.by_ref().take(1 << 16).read_until(b'\n', &mut line)? == 0 || head.len() > 1 << 16 {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
                let line = String::from_utf8_lossy(&line);
                if line.trim_end().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let number = head.split_whitespace().nth(1).and_then(|number| number.parse::<u16>().ok());
            if !number.is_some_and(|number| (100..200).contains(&number) || (300..400).contains(&number)) {
                return Ok(head);
            }
        }
    }

    fn listen(&mut self, songs: &mut Songs, is_over: impl Fn() -> bool) -> Result<()> {
        let mut sound = [0; 4096];
        let mut left = self.apart.unwrap_or(0);
        while !is_over() {
            let wanted = if self.apart.is_some() { left.min(sound.len()) } else { sound.len() };
            let count = self.sends.read(&mut sound[..wanted])?;
            if count == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            songs.sound(&sound[..count])?;
            let Some(apart) = self.apart else { continue };
            left -= count;
            if left == 0 {
                left = apart;
                let mut size = [0];
                self.sends.read_exact(&mut size)?;
                let mut said = vec![0; usize::from(size[0]) * 16];
                self.sends.read_exact(&mut said)?;
                if let Some(title) = title_in(&said) {
                    songs.title(&title);
                }
            }
        }
        Ok(())
    }
}

/// None if it is about something else.
fn title_in(said: &[u8]) -> Option<String> {
    let said = match std::str::from_utf8(said) {
        Ok(text) => text.to_owned(),
        Err(_) => said.iter().map(|byte| char::from(*byte)).collect(),
    };
    let (_, title) = said.split_once("StreamTitle='")?;
    // the title itself may have such a sign
    let end = title.find("';").or_else(|| title.rfind('\''))?;
    Some(title[..end].trim().to_owned())
}

/// One that sends many small files instead of a stream, and does not name its songs, becomes a single file.
fn record_whole(
    [probe, program]: [&str; 2],
    job: &Job,
    names: &Names,
    longest: Duration,
    stop: &AtomicBool,
) -> Result<()> {
    let Sent { ending, muxer } = ask(probe, &job.address)?;
    let path = names.directory.join(format!("{}{ending}", names.plain));
    let mut command = Command::new("nice");
    command.args(["-n", "10", program, "-loglevel", "error", "-nostats", "-progress", "pipe:1"]);
    command.args(source());
    command.args(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_on_network_error", "1"]);
    command.args(["-reconnect_delay_max", "30", "-i", &job.address, "-map", "0:a:0", "-c", "copy"]);
    command.args(["-metadata", &format!("title={}", names.plain)]);
    command.args(["-t", &longest.as_secs().max(1).to_string(), "-f", muxer, "-n"]).arg(&path);
    let written = write(command, stop);
    if fs::metadata(&path).is_ok_and(|file| file.len() > 0) {
        if let Err(why) = written {
            eprintln!("[radio] {}: {why}", job.address);
        }
        return Ok(());
    }
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&names.directory);
    Err(written.err().unwrap_or_else(|| Error::other("nothing was sent")))
}

fn write(mut command: Command, stop: &AtomicBool) -> Result<()> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let errors = child.stderr.take();
    let errors = std::thread::spawn(move || last_line(errors));
    let mut keys = child.stdin.take();
    // it says twice a second how far it is
    for _ in child.stdout.take().into_iter().flat_map(|out| BufReader::new(out).lines()).map_while(Result::ok) {
        if stop.load(Relaxed)
            && let Some(mut keys) = keys.take()
        {
            // so that it finishes the file
            let _ = keys.write_all(b"q");
        }
    }
    let status = child.wait()?;
    let why = errors.join().unwrap_or_default();
    match status.success() {
        true => Ok(()),
        false if why.is_empty() => Err(Error::other(format!("ffmpeg: {status}"))),
        false => Err(Error::other(why)),
    }
}

/// A list from the network must not name files of the box.
fn source() -> [&'static str; 6] {
    ["-protocol_whitelist", "http,https,tls,tcp,crypto,data", "-user_agent", "neutrino-rs", "-rw_timeout", PATIENCE]
}

struct Sent {
    ending: &'static str,
    muxer: &'static str,
}

fn ask(probe: &str, address: &str) -> Result<Sent> {
    let mut command = Command::new(probe);
    command.args(["-loglevel", "error"]).args(source()).args(["-select_streams", "a:0"]);
    command.args(["-show_entries", "stream=codec_name", "-of", "default=nw=1", address]);
    let said = command.stdin(Stdio::null()).output()?;
    let text = String::from_utf8_lossy(&said.stdout);
    let value = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)).unwrap_or("").trim();
    let (ending, muxer) = match value("codec_name=") {
        "" => {
            let why = last_line(Some(&said.stderr[..]));
            return Err(Error::other(if why.is_empty() { "no sound".to_owned() } else { why }));
        }
        "mp3" => (".mp3", "mp3"),
        "aac" => (".aac", "adts"),
        "vorbis" | "opus" | "flac" => (".ogg", "ogg"),
        _ => (".mka", "matroska"),
    };
    Ok(Sent { ending, muxer })
}

/// Where the recordings of stations are, below the music.
pub fn directory(music: &Path) -> PathBuf {
    music.join("radio")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dir;
    use std::os::unix::fs::PermissionsExt;

    const NOW: LocalTime = LocalTime { year: 2033, month: 5, day: 8, hour: 1, minute: 2, second: 3 };

    fn run(dir: &Dir, sends: &[u8], script: &str, longest: Duration, stop: bool) -> Result<usize> {
        fs::write(dir.path("sent"), sends).unwrap();
        let sent = format!("cat {}; exec sleep 2", dir.path("sent").display());
        let programs = [("curl", sent.as_str()), ("ffprobe", "echo codec_name=aac"), ("ffmpeg", script)];
        let programs = programs.map(|(name, script)| {
            let path = dir.path(name);
            fs::write(&path, format!("#!/bin/sh\nfor last; do :; done\n{script}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path.into_os_string().into_string().unwrap()
        });
        let job = Job {
            address: "http://a/b".into(),
            station: "One & Two".into(),
            directory: directory(&dir.path("music")),
            longest,
            unfinished: "part".into(),
        };
        let drives = Drives { memory: true, ..Drives::default() };
        record_by(programs.each_ref().map(String::as_str), &job, &drives, &NOW, &AtomicBool::new(stop))
    }

    fn files(dir: &Dir) -> Vec<String> {
        let files = fs::read_dir(dir.path("music/radio/One & Two")).into_iter().flatten().flatten();
        let mut files: Vec<_> = files.map(|file| file.file_name().into_string().unwrap()).collect();
        files.sort();
        files
    }

    #[test]
    fn a_stream_with_titles() {
        let dir = Dir::new("radio");
        let mut frame = vec![0xff, 0xfb, 0x90, 0];
        frame.resize(417, 0);
        let sound = frame.repeat(4000);
        let mut sends = b"HTTP/1.1 302 Found\r\nLocation: b\r\n\r\nICY 200 OK\r\nContent-Type: audio/mpeg\r\n".to_vec();
        sends.extend(b"icy-metaint:16000\r\n\r\n");
        for (at, part) in sound.as_chunks::<16_000>().0.iter().enumerate() {
            sends.extend(part);
            let said: &[u8] = match at {
                0 => b"StreamTitle='A - It's one';StreamUrl='';",
                50 => b"StreamTitle='B - \xfc';",
                _ => b"",
            };
            sends.push(said.len().div_ceil(16) as u8);
            sends.extend(said);
            sends.resize(sends.len() + said.len().next_multiple_of(16) - said.len(), 0);
        }
        assert_eq!(run(&dir, &sends, "", Duration::from_secs(1), false).unwrap(), 2);
        assert_eq!(files(&dir), ["A - It's one (part).mp3", "B - \u{fc} (part).mp3"]);
    }

    #[test]
    fn one_without_a_stream_is_a_single_file() {
        let dir = Dir::new("radio-list");
        let list = b"HTTP/2 200\r\nContent-Type: application/vnd.apple.mpegurl\r\n\r\n#EXTM3U\n";
        let long = Duration::from_secs(3600);
        // it is told to stop, and finishes the file
        let until_told = "echo a > \"$last\"; echo out_time_us=1; read -r key; echo $key >> \"$last\"";
        assert_eq!(run(&dir, list, until_told, long, true).unwrap(), 1);
        assert_eq!(files(&dir), ["One & Two_20330508_010203.aac"]);
        assert_eq!(fs::read(dir.path("music/radio/One & Two/One & Two_20330508_010203.aac")).unwrap(), b"a\nq\n");
        fs::remove_dir_all(dir.path("music")).unwrap();
        // nothing is left where nothing came
        let nothing = run(&dir, list, ": > \"$last\"; echo not there >&2; exit 1", long, false);
        assert_eq!(nothing.unwrap_err().to_string(), "not there");
        assert!(run(&dir, b"", "", long, true).is_err());
        assert_eq!(fs::read_dir(dir.path("music/radio")).unwrap().count(), 0);
    }
}
