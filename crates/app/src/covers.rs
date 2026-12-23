//! What is done for the recordings beside them, one after the other: their covers, as the libraries take their time,
//! and the search for advertisements, which takes minutes.

use nn_covers::{Access, Covers, Job, Net};
use nn_record::{MovieInfo, logo};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};

pub struct Worker(Sender<(Job, Option<Access>)>);

impl Worker {
    /// `kept` is a file for what is long to load; `found` hears of each new cover.
    pub fn start(kept: PathBuf, found: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<(Job, Option<Access>)>();
        let work = move || {
            let mut covers = Covers::new(kept);
            let net = Net { load: &nn_covers::load };
            for (job, access) in inbox {
                match covers.fetch(&job, &net, access.as_ref()) {
                    Ok(Some(source)) => {
                        println!("[covers] {}: {source}", job.movie.display());
                        found();
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("[covers] {}: {e}", job.movie.display()),
                }
            }
        };
        // it is not waited for at the end, as a library may not answer for long
        std::thread::Builder::new().name("covers".into()).spawn(work)?;
        Ok(Self(jobs))
    }

    pub fn fetch(&self, job: Job, access: Option<Access>) {
        let _ = self.0.send((job, access));
    }
}

/// Looks for the logo of the channel in recordings, and marks where it is missing.
pub struct Marker(Sender<PathBuf>);

impl Marker {
    /// `logos` is where those of the channels are kept.
    pub fn start(logos: PathBuf) -> std::io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<PathBuf>();
        let work = move || {
            for movie in inbox {
                match mark(&movie, &logos) {
                    Ok(Some(count)) => println!("[marks] {}: {count} breaks", movie.display()),
                    Ok(None) => {}
                    Err(e) => eprintln!("[marks] {}: {e}", movie.display()),
                }
            }
        };
        std::thread::Builder::new().name("marks".into()).spawn(work)?;
        Ok(Self(jobs))
    }

    pub fn mark(&self, movie: PathBuf) {
        let _ = self.0.send(movie);
    }
}

/// How many breaks were marked; None if the channel has told them itself.
fn mark(movie: &Path, logos: &Path) -> std::io::Result<Option<usize>> {
    let Some(info) = MovieInfo::load(movie)? else { return Ok(None) };
    // radio has no picture
    if info.mode == 2 || info.bookmarks.iter().any(|mark| mark.jump > 0) {
        return Ok(None);
    }
    let breaks = logo::find_breaks(movie, &logos.join(format!("{:x}.pgm", info.channel)))?;
    let mut count = 0;
    if !breaks.is_empty() {
        MovieInfo::update(movie, MovieInfo::default, |info| {
            count = breaks.iter().filter(|found| info.add_break(found.start, found.length, "")).count();
        })?;
    }
    Ok(Some(count))
}
