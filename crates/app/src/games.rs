//! The search for games and for their covers, each in a thread, as the drive may sleep and the network is slow.

use crate::plugins::Found;
use nn_games::covers::{Fetcher, Job};
use nn_games::{Game, System};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Where the programs of the system have their icons.
const ICONS: &str = "/usr/share/icons/hicolor";

/// Where to look, and for what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub recordings: PathBuf,
    pub systems: Vec<System>,
    /// The games that are plugins.
    pub programs: Vec<Found>,
}

/// A plugin that has its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub found: Found,
    pub cover: Option<PathBuf>,
    /// As long as there is no cover.
    pub icon: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    /// The directory of the games.
    pub base: Option<PathBuf>,
    /// By title.
    pub games: Vec<Game>,
    pub programs: Vec<Program>,
}

/// What the cover of a plugin is named after.
pub fn cover_file(base: &Path, found: &Found) -> PathBuf {
    base.join("programs").join(format!("{}.game", found.stem))
}

fn icon(found: &Found, icons: &Path) -> Option<PathBuf> {
    let of_program = [("scalable", "svg"), ("256x256", "png")]
        .map(|(size, ending)| Path::new(ICONS).join(format!("{size}/apps/{}.{ending}", found.stem)));
    of_program.into_iter().find(|path| path.is_file()).or_else(|| found.icon(icons))
}

/// `icons` are those of the menus.
pub fn find(search: Search, icons: PathBuf, tell: impl FnOnce(Library) + Send + 'static) -> io::Result<()> {
    let find = move || {
        let base = nn_games::directory(&search.recordings);
        let games = base.as_ref().map(|base| nn_games::find(base, &search.systems)).unwrap_or_default();
        let program = |found: Found| {
            let cover = base.as_ref().and_then(|base| nn_games::picture(&cover_file(base, &found)));
            Program { icon: icon(&found, &icons), cover, found }
        };
        let programs = search.programs.into_iter().filter(Found::has_data).map(program).collect();
        tell(Library { base, games, programs });
    };
    std::thread::Builder::new().name("find games".into()).spawn(find).map(drop)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Into this directory of the games.
    Fetch(PathBuf, Vec<Job>),
    /// After the one that is being fetched.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// One more is done; with its picture, if there was one for this file.
    Done(Option<(PathBuf, PathBuf)>),
    Over,
}

#[derive(Default)]
pub struct Covers {
    stop: Arc<AtomicBool>,
}

impl Covers {
    pub fn order(&mut self, order: Order, tell: impl Fn(News) + Send + 'static) -> io::Result<()> {
        self.stop.store(true, Relaxed);
        let Order::Fetch(base, jobs) = order else { return Ok(()) };
        self.stop = Arc::default();
        let stop = self.stop.clone();
        let fetch = move || {
            let mut fetcher = Fetcher::new(base);
            for job in jobs {
                if stop.load(Relaxed) {
                    break;
                }
                let picture = fetcher.fetch(&job);
                if picture.is_none() {
                    println!("[covers] none for {}", job.title);
                }
                tell(News::Done(picture.map(|picture| (job.file, picture))));
            }
            tell(News::Over);
        };
        std::thread::Builder::new().name("covers".into()).spawn(fetch).map(drop)
    }
}
