//! A picture beside each recording: the poster of the film or series, the picture of the programme in the media
//! library of its channel, or a frame of the recording.

mod library;
mod title;
mod tmdb;

use library::{Library, Posters};
use nn_record::MovieInfo;
use nn_record::episodes::without_part;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use title::Match;
pub use tmdb::{Access, Found};

/// Pictures come from nowhere else, whatever an answer says.
const PICTURE_HOSTS: [&str; 3] = ["ardmediathek.de", "arte.tv", "image.tmdb.org"];

// the content bytes of the guide
const FILM: u32 = 0x10;
const NEWS: u32 = 0x20;
const DOCUMENTARY: u32 = 0x23;

fn escaped(text: &str) -> String {
    let byte = |b: u8| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }
    };
    text.bytes().map(byte).collect()
}

/// The way to the libraries.
pub struct Net<'l> {
    pub load: &'l dyn Fn(&str) -> io::Result<Vec<u8>>,
}

impl Net<'_> {
    fn json(&self, address: &str) -> Option<Value> {
        serde_json::from_slice(&(self.load)(address).ok()?).ok()
    }

    fn picture(&self, address: &str) -> Option<Vec<u8>> {
        let host = address.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
        let is_ours = |ours: &str| host.strip_suffix(ours).is_some_and(|sub| sub.is_empty() || sub.ends_with('.'));
        if !PICTURE_HOSTS.iter().any(|ours| is_ours(ours)) {
            return None;
        }
        (self.load)(address).ok().filter(|data| !data.is_empty())
    }
}

/// Loads an address. It may hold a key, which nobody is to see in the list of processes.
pub fn load(address: &str) -> io::Result<Vec<u8>> {
    if address.contains(['"', '\\']) || address.contains(char::is_control) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut command = Command::new("curl");
    command.args(["-sSfLg", "--compressed", "--proto", "=https", "--connect-timeout", "20", "--max-time", "30"]);
    command.args(["--max-filesize", "16M", "-A", "neutrino-rs", "--config", "-"]);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let written = child.stdin.take().map_or(Ok(()), |mut stdin| writeln!(stdin, "url = \"{address}\""));
    let output = child.wait_with_output()?;
    written?;
    if output.status.success() { Ok(output.stdout) } else { Err(ErrorKind::NotFound.into()) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub movie: PathBuf,
    /// It has only begun, so there is no frame to take yet.
    pub begins: bool,
}

pub fn cover_of(movie: &Path) -> PathBuf {
    movie.with_extension("jpg")
}

pub struct Covers {
    posters: Posters,
    /// What was found when a recording began: the recorder may have written its description again since.
    begun: HashMap<PathBuf, Found>,
}

impl Covers {
    /// `kept` is a file for a list that is long to load.
    pub fn new(kept: PathBuf) -> Self {
        Self { posters: Posters::new(kept), begun: HashMap::new() }
    }

    /// Where the picture is from; None if there is none, or was one before.
    pub fn fetch(&mut self, job: &Job, net: &Net, access: Option<&Access>) -> io::Result<Option<&'static str>> {
        if let Some(found) = self.begun.remove(&job.movie).filter(|_| !job.begins) {
            mark(&job.movie, &found);
        }
        let cover = cover_of(&job.movie);
        if cover.exists() || !job.movie.exists() {
            return Ok(None);
        }
        let mut info = MovieInfo::load(&job.movie).ok().flatten().unwrap_or_default();
        if info.title.is_empty() {
            info.title = job.movie.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
        }
        let part = cover.with_extension("jpg.part");
        let mut take = |address: &str| {
            let taken = net.picture(address).is_some_and(|data| fs::write(&part, data).is_ok());
            taken && (is_jpeg(&part) || convert(&part, &["-frames:v", "1"]))
        };
        let (mut source, found) = self.search(&info, net, access, &mut take);
        if let Some(found) = found {
            mark(&job.movie, &found);
            if job.begins {
                self.begun.insert(job.movie.clone(), found);
            }
        }
        if source.is_none() && !job.begins && frame(&job.movie, info.minutes, &part) {
            source = Some("frame");
        }
        let done = source.is_some() && make_upright(&part);
        if done {
            fs::rename(&part, &cover)?;
        } else {
            let _ = fs::remove_file(&part);
        }
        Ok(source.filter(|_| done))
    }

    /// Offers one picture after the other until one is taken. Says which, and what TMDB knows.
    fn search(
        &mut self,
        info: &MovieInfo,
        net: &Net,
        access: Option<&Access>,
        take: &mut dyn FnMut(&str) -> bool,
    ) -> (Option<&'static str>, Option<Found>) {
        let library = Library::of(&info.channel_name);
        let told = Some(info.year).filter(|year| *year > 0);
        let year = told.or_else(|| title::year(&info.subtitle)).or_else(|| title::year(&info.description));
        let found = access.and_then(|access| access.find(net, &info.title, library.map_or(told, |_| year)));
        // without a year a title alone may be that of any show
        let is_near = |film: &Found| matches!((year, film.year), (Some(a), Some(b)) if a.abs_diff(b) <= 2);
        let found = found.filter(|found| library.is_none() || found.is_series || is_near(found));
        let source = self.offer(info, library, net, found.as_ref(), take);
        (source, found)
    }

    fn offer(
        &mut self,
        info: &MovieInfo,
        library: Option<Library>,
        net: &Net,
        found: Option<&Found>,
        take: &mut dyn FnMut(&str) -> bool,
    ) -> Option<&'static str> {
        let title = without_part(&info.title);
        let series = found.filter(|found| found.is_series).map(|found| found.name.as_str());
        let episode = title::episode(title, series);
        if library == Some(Library::Ard) {
            // the poster of this very film or episode before that of its series
            let titles: Vec<&str> = [title].into_iter().chain(episode.map(|(_, episode)| episode)).collect();
            if self.posters.find(net, &titles).is_some_and(|address| take(&address)) {
                return Some("ARD poster");
            }
            let of_episode = episode.and_then(|(series, episode)| library::ard_episode(net, series, episode));
            if of_episode.is_some_and(|address| take(&address)) {
                return Some("ARD episode");
            }
        }
        let own = library.and_then(|library| match library {
            Library::Arte => library::arte(net, &info.title),
            Library::Ard | Library::Zdf => library::ard(net, &info.title),
        });
        let (poster, picture): (Vec<_>, Vec<_>) =
            own.into_iter().partition(|picture| picture.is_upright && picture.fits == Match::Same);
        if poster.iter().any(|poster| take(&poster.address)) {
            return Some("library");
        }
        // the library knows its programmes better, but the poster of a film beats a wide picture
        let is_film = found.is_some_and(|found| !found.is_series);
        if found.filter(|_| is_film).is_some_and(|found| take(&found.address)) {
            return Some("TMDB");
        }
        if picture.iter().any(|picture| take(&picture.address)) {
            return Some("library");
        }
        found.filter(|found| !is_film && take(&found.address)).map(|_| "TMDB")
    }
}

/// Writes down what the guide did not say. What it said, or somebody by hand, stays.
fn mark(movie: &Path, found: &Found) {
    let genre = if found.is_documentary {
        DOCUMENTARY
    } else if found.is_news {
        NEWS
    } else if found.is_series {
        0
    } else {
        FILM
    };
    let Ok(Some(info)) = MovieInfo::load(movie) else { return };
    let wants_series = found.is_series && info.series.is_empty();
    if !wants_series && (genre == 0 || info.genre != 0) {
        return;
    }
    let changed = MovieInfo::update(movie, MovieInfo::default, |info| {
        if wants_series && info.series.is_empty() {
            info.series.clone_from(&found.name);
        }
        if info.genre == 0 {
            info.genre = genre;
        }
    });
    if let Err(e) = changed {
        eprintln!("[covers] {}: {e}", movie.display());
    }
}

fn is_jpeg(file: &Path) -> bool {
    let mut head = [0; 3];
    fs::File::open(file).and_then(|mut file| io::Read::read_exact(&mut file, &mut head)).is_ok()
        && head == [0xff, 0xd8, 0xff]
}

fn ffmpeg(input: &[&str], file: &Path, output: &[&str], into: &Path) -> bool {
    let _ = fs::remove_file(into);
    let mut command = Command::new("nice");
    command.args(["-n", "19", "ffmpeg", "-nostdin", "-loglevel", "error", "-y"]).args(input);
    command.arg("-i").arg(file).args(output).args(["-f", "mjpeg"]).arg(into);
    let ran = command.stdin(Stdio::null()).status().is_ok_and(|status| status.success());
    ran && is_jpeg(into)
}

/// Makes another JPEG of a picture, in its place.
fn convert(file: &Path, output: &[&str]) -> bool {
    let into = file.with_extension("new");
    let done = ffmpeg(&[], file, output, &into) && fs::rename(&into, file).is_ok();
    if !done {
        let _ = fs::remove_file(into);
    }
    done
}

/// The covers have one shape: a wide picture stands in the middle of a blurred and darkened copy of itself.
fn make_upright(file: &Path) -> bool {
    match fs::read(file).ok().and_then(|data| jpeg_size(&data)) {
        Some((width, height)) if width <= height => true,
        Some(_) => convert(file, &["-filter_complex", UPRIGHT, "-frames:v", "1"]),
        None => false,
    }
}

const UPRIGHT: &str = "[0:v]scale=600:900:force_original_aspect_ratio=increase,crop=600:900,boxblur=30:2,\
    colorchannelmixer=rr=0.6:gg=0.6:bb=0.6[bg];[0:v]scale=600:-2[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2";

/// Width and height.
fn jpeg_size(data: &[u8]) -> Option<(u16, u16)> {
    let mut at = 2;
    loop {
        let head = data.get(at..at + 9)?;
        if head[0] != 0xff {
            return None;
        }
        let word = |i: usize| u16::from_be_bytes([head[i], head[i + 1]]);
        match head[1] {
            // the same number means something else for three of them
            0xc0..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&head[1]) => return Some((word(7), word(5))),
            0xff => at += 1,
            _ => at += 2 + usize::from(word(2)),
        }
    }
}

/// A tenth into the recording, but not in the first minute, where the programme before may still run. A shorter
/// one gets a frame from its start.
fn frame(movie: &Path, minutes: u32, into: &Path) -> bool {
    let at = (minutes * 6).max(60).to_string();
    [at.as_str(), "5"].iter().any(|at| ffmpeg(&["-ss", at], movie, &["-frames:v", "1", "-vf", "scale=480:-2"], into))
}

#[cfg(test)]
mod tests;
