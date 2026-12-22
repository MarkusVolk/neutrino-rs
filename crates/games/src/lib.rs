//! Games: the systems the box has an emulator for, the games there are for them, and the covers of both
//! (docs/contracts/files.md, 6.4).

pub mod covers;
mod table;

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Where systems without a place of their own are.
const INDEX: i32 = 100;
const RECENT: usize = 24;

/// The description of an emulator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct System {
    pub id: String,
    pub name: String,
    /// Below the directory of the games.
    pub dir: String,
    /// The endings of its files.
    pub endings: Vec<String>,
    /// The table with the titles.
    pub names: PathBuf,
    /// What the ids in the table begin with.
    pub prefix: String,
    /// Where its covers come from, in turn.
    pub covers: String,
    /// Games the table does not know are shown, too.
    pub unlisted: bool,
    /// Gets the id and the file of a game.
    pub run: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    /// The id of its system.
    pub system: String,
    pub id: String,
    pub file: PathBuf,
    pub title: String,
    pub year: String,
    pub maker: String,
    pub hardware: String,
    pub picture: Option<PathBuf>,
}

impl Game {
    /// The name among those played last.
    pub fn key(&self) -> String {
        format!("{}/{}", self.system, self.id)
    }

    /// The title without what the table says about the version.
    pub fn short_title(&self) -> &str {
        self.title.split_once(" (").map(|(short, _)| short).filter(|short| !short.is_empty()).unwrap_or(&self.title)
    }

    /// The first of what it ran on.
    pub fn main_hardware(&self) -> &str {
        self.hardware.split(" / ").next().unwrap_or_default()
    }
}

/// The files with one of these endings, in any case.
fn files_with(dir: &Path, endings: &[String]) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|file| file.path());
    let fits = |path: &PathBuf| {
        let ending = path.extension().map(|ending| ending.to_string_lossy());
        ending.is_some_and(|ending| endings.iter().any(|known| known.eq_ignore_ascii_case(&ending)))
    };
    let mut files: Vec<_> = files.filter(fits).collect();
    files.sort();
    files
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Its place in the list, and what it is; None if it cannot be started.
fn parse(id: String, text: &str) -> Option<(i32, System)> {
    let mut system = System { id, ..System::default() };
    let mut index = INDEX;
    for (key, value) in text.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split_once('=')) {
        let value = value.trim_end();
        match key {
            "name" => system.name = value.into(),
            "dir" => system.dir = value.into(),
            "ext" => system.endings = value.split(',').filter(|e| !e.is_empty()).map(str::to_owned).collect(),
            "names" => system.names = value.into(),
            "prefix" => system.prefix = value.into(),
            "covers" => system.covers = value.into(),
            "unlisted" => system.unlisted = value.parse().is_ok_and(|number: i32| number != 0),
            "run" => system.run = value.into(),
            "index" => index = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    let whole = !(system.name.is_empty() || system.dir.is_empty() || system.endings.is_empty());
    (whole && !system.run.as_os_str().is_empty()).then_some((index, system))
}

/// The systems described in the directory, in their order.
pub fn systems(dir: &Path) -> Vec<System> {
    let read = |cfg: PathBuf| parse(stem(&cfg), &String::from_utf8_lossy(&std::fs::read(&cfg).ok()?));
    let mut systems: Vec<_> = files_with(dir, &["cfg".into()]).into_iter().filter_map(read).collect();
    systems.sort_by_key(|(index, _)| *index);
    systems.into_iter().map(|(_, system)| system).collect()
}

/// The directory with one directory for each system: in that of the recordings, or beside it.
pub fn directory(recordings: &Path) -> Option<PathBuf> {
    let places = [Some(recordings), recordings.parent()].into_iter().flatten();
    places.filter(|dir| dir.is_absolute()).map(|dir| dir.join("games")).find(|dir| dir.is_dir())
}

/// The picture that belongs to a file, which need not exist itself.
pub fn picture(file: &Path) -> Option<PathBuf> {
    // a title may have a dot in it, so what is replaced is only the ending the file has
    ["jpg", "png"].map(|ending| file.with_extension(ending)).into_iter().find(|path| path.is_file())
}

/// All games of these systems, by title.
pub fn find(base: &Path, systems: &[System]) -> Vec<Game> {
    let mut all = Vec::new();
    for system in systems {
        let game = |file: PathBuf| {
            let title = stem(&file);
            let id = format!("{}{title}", system.prefix);
            let game = Game { system: system.id.clone(), id: id.clone(), file, title, ..Game::default() };
            (id, game)
        };
        let mut found: BTreeMap<_, _> =
            files_with(&base.join(&system.dir), &system.endings).into_iter().map(game).collect();
        if !found.is_empty()
            && let Ok(names) = std::fs::read(&system.names)
        {
            table::name(&String::from_utf8_lossy(&names), system.unlisted, &mut found);
        }
        all.extend(found.into_values());
    }
    for game in &mut all {
        game.picture = picture(&game.file);
    }
    all.sort_by_cached_key(|game| game.title.to_lowercase());
    all
}

/// The games played last, by their keys, the last one first.
pub fn load_recent(file: &Path) -> Vec<String> {
    let text = std::fs::read(file).unwrap_or_default();
    String::from_utf8_lossy(&text).lines().filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

pub fn save_recent(file: &Path, recent: &[String]) -> io::Result<()> {
    let text: String = recent.iter().map(|key| format!("{key}\n")).collect();
    let new = file.with_extension("recent.tmp");
    std::fs::write(&new, text)?;
    std::fs::rename(new, file)
}

/// It was played just now.
pub fn note_played(recent: &mut Vec<String>, key: String) {
    recent.retain(|known| *known != key);
    recent.insert(0, key);
    recent.truncate(RECENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub struct Dir(pub PathBuf);

    impl Dir {
        pub fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!("nn-games-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in files {
                let path = dir.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn systems_in_their_order() {
        let dir = Dir::new(
            "systems",
            &[
                ("b.cfg", "name=B\r\ndir=b\r\next=zip,smc\r\nrun=/b.sh\r\nindex=5\r\n"),
                ("a.cfg", "# name=no\nname=A=1\ndir=a\next=zip\nrun=/a.sh\nunlisted=1\n"),
                ("c.cfg", "name=C\ndir=c\next=zip\nrun=/c.sh\n"),
                ("without.cfg", "name=D\ndir=d\next=zip\n"),
            ],
        );
        let found = systems(&dir.0);
        assert_eq!(found.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["B", "A=1", "C"]);
        assert_eq!((found[0].endings.len(), found[0].run.as_path()), (2, Path::new("/b.sh")));
        assert!(found[1].unlisted && !found[2].unlisted);
    }

    #[test]
    fn finds_games_with_their_titles_and_pictures() {
        let names = "| s_one | | Zelda (Europe) | | 1991 | Nintendo | SNES | |\n|s_bios||Bios|||||BIOS only|\n";
        let dir = Dir::new(
            "find",
            &[
                ("games/s/one.ZIP", ""),
                ("games/s/one.jpg", ""),
                ("games/s/bios.zip", ""),
                ("games/s/V1.1 own.zip", ""),
                ("games/s/V1.1 own.png", ""),
                ("games/s/read.txt", ""),
                ("names", names),
            ],
        );
        let system = System {
            id: "s".into(),
            dir: "s".into(),
            endings: vec!["zip".into()],
            names: dir.0.join("names"),
            prefix: "s_".into(),
            ..System::default()
        };
        let base = directory(&dir.0).unwrap();
        assert_eq!(directory(&dir.0.join("movies")), Some(base.clone()));
        assert_eq!(directory(&base.join("s/none")), None);
        let titles = |games: &[Game]| games.iter().map(|game| game.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&find(&base, std::slice::from_ref(&system))), ["Zelda (Europe)"]);
        let games = find(&base, &[System { unlisted: true, ..system }]);
        assert_eq!(titles(&games), ["V1.1 own", "Zelda (Europe)"]);
        assert_eq!((games[1].short_title(), games[1].key()), ("Zelda", "s/s_one".into()));
        assert_eq!(games[0].picture, Some(base.join("s/V1.1 own.png")));
        assert_eq!(games[1].picture, Some(base.join("s/one.jpg")));
    }

    #[test]
    fn remembers_what_was_played() {
        let dir = Dir::new("recent", &[]);
        let file = dir.0.join("games.recent");
        let mut recent = load_recent(&file);
        assert!(recent.is_empty());
        for i in 0..30 {
            note_played(&mut recent, format!("a/{i}"));
        }
        note_played(&mut recent, "a/20".into());
        save_recent(&file, &recent).unwrap();
        let read = load_recent(&file);
        assert_eq!((read.len(), read[0].as_str(), read[1].as_str(), read[23].as_str()), (24, "a/20", "a/29", "a/6"));
        assert_eq!(read, recent);
    }
}
