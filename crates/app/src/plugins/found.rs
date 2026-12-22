//! The plugins there are: which folders have them, and what their descriptions say.

use nn_config::{Settings, table};
use nn_script::{Description, Integration, Kind};
use std::path::{Path, PathBuf};

/// The first with a name wins, so that a file of the viewer can stand for one of the system.
const BEFORE: &str = "/etc/neutrino/plugins";
const AFTER: [&str; 2] = ["/mnt/plugins", "/usr/share/tuxbox/neutrino/plugins"];
/// Where plugins without a place of their own begin.
const FIRST_INDEX: i32 = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The name of its files, which stays the same in every language.
    pub stem: String,
    pub script: PathBuf,
    pub about: Description,
}

/// What it takes to run a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Lua,
    /// What it says is shown afterwards.
    Script,
    /// In the terminal; what a shell window says stays until it was read.
    Terminal {
        reads: bool,
    },
    Fullscreen,
}

/// None for the shared objects of the old program.
fn how(about: &Description) -> Option<How> {
    Some(match about.kind {
        Kind::Disabled => return None,
        _ if about.terminal => How::Terminal { reads: true },
        _ if about.fullscreen => How::Fullscreen,
        Kind::Script if about.shell_window => How::Terminal { reads: false },
        Kind::Script => How::Script,
        Kind::Lua => How::Lua,
        Kind::Game | Kind::Tool => return None,
    })
}

impl Found {
    /// A script without a place in the lists, described by the file beside it if there is one.
    pub fn alone(script: &Path, language: &str) -> Self {
        let cfg = script.with_extension("cfg");
        let mut about = Description::load(&cfg, language).unwrap_or_else(|_| Description::parse("", language));
        let stem = script.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if about.kind == Kind::Disabled {
            about.kind = if script.extension().is_some_and(|e| e == "lua") { Kind::Lua } else { Kind::Script };
        }
        if about.name.is_empty() {
            about.name = stem.clone();
        }
        Self { stem, script: script.to_owned(), about }
    }

    pub fn how(&self) -> How {
        how(&self.about).unwrap_or(How::Script)
    }

    /// In the list of its kind. So is what wants to be in a menu there is not.
    pub fn is_listed(&self) -> bool {
        !matches!(
            self.about.integration,
            Integration::Main
                | Integration::Multimedia
                | Integration::Settings
                | Integration::Service
                | Integration::Information
                | Integration::Power
        )
    }

    /// The files of a game are there, or it needs none.
    pub fn has_data(&self) -> bool {
        self.about.data.is_empty() || spelt_out(&self.about.data).iter().any(|path| exists_in_any_case(path))
    }

    /// The icon of its own, beside it or among those of the system.
    pub fn icon(&self, system: &Path) -> Option<PathBuf> {
        let name = &self.about.icon;
        let own = format!("{}_hint", self.stem);
        let beside = |name: &str, ending: &str| self.script.with_file_name(format!("{name}.{ending}"));
        let named = (!name.is_empty()).then_some(name);
        let endings = ["svg", "png"].into_iter();
        let places = endings.flat_map(|ending| {
            let named = named.map(|name| [beside(name, ending), system.join(format!("{name}.{ending}"))]);
            [beside(&own, ending)].into_iter().chain(named.into_iter().flatten())
        });
        places.chain(named.map(PathBuf::from)).find(|path| path.is_absolute() && path.is_file())
    }
}

/// The folders of the plugins in the order of their weight.
pub fn folders(settings: &Settings) -> Vec<PathBuf> {
    let own = settings.get(table::PLUGIN_HDD_DIR);
    let all = [BEFORE, &own].into_iter().chain(AFTER);
    all.filter(|dir| !dir.is_empty()).map(PathBuf::from).collect()
}

/// All that can be started, in the order of the lists. What cannot be read is left out.
pub fn find(folders: &[PathBuf], language: &str, settings: &Settings) -> Vec<Found> {
    let wanted = [
        (Kind::Disabled, table::PLUGINS_DISABLED),
        (Kind::Game, table::PLUGINS_GAME),
        (Kind::Tool, table::PLUGINS_TOOL),
        (Kind::Script, table::PLUGINS_SCRIPT),
        (Kind::Lua, table::PLUGINS_LUA),
    ]
    .map(|(kind, setting)| (kind, settings.get(setting)));
    let mut found: Vec<Found> = Vec::new();
    for folder in folders {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
        let mut cfgs: Vec<_> = files.filter(|path| path.extension().is_some_and(|e| e == "cfg")).collect();
        cfgs.sort();
        for cfg in cfgs {
            let stem = cfg.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if found.iter().any(|f| f.stem == stem) {
                continue;
            }
            let mut about = match Description::load(&cfg, language) {
                Ok(about) => about,
                Err(e) => {
                    eprintln!("[plugins] left out: {}: {e}", cfg.display());
                    continue;
                }
            };
            if about.foreign {
                continue;
            }
            if let Some((kind, _)) = wanted.iter().find(|(_, names)| names.split(',').any(|name| name == stem)) {
                about.kind = *kind;
            }
            let ending = if how(&about) == Some(How::Lua) { "lua" } else { "sh" };
            found.push(Found { stem, script: cfg.with_extension(ending), about });
        }
    }
    let place = |(at, f): &(usize, Found)| f.about.index.unwrap_or(FIRST_INDEX.saturating_add(*at as i32));
    let mut placed: Vec<_> = found.into_iter().enumerate().collect();
    placed.sort_by_key(place);
    // only now, as one that is switched off hides others of its name
    placed.into_iter().map(|(_, f)| f).filter(|f| how(&f.about).is_some()).collect()
}

/// `a{b,c}d` as `abd` and `acd`.
fn spelt_out(pattern: &str) -> Vec<String> {
    let parts = pattern.split_once('{').and_then(|(before, rest)| Some((before, rest.split_once('}')?)));
    let Some((before, (choices, after))) = parts else { return vec![pattern.to_owned()] };
    let ends = spelt_out(after);
    choices.split(',').flat_map(|choice| ends.iter().map(move |end| format!("{before}{choice}{end}"))).collect()
}

/// The files of old games are in upper or lower case, as their source had them.
fn exists_in_any_case(path: &str) -> bool {
    fn look(dir: &Path, parts: &[&str]) -> bool {
        let Some((part, rest)) = parts.split_first() else { return true };
        // the usual case, without reading the folder
        let as_it_is = dir.join(part);
        if as_it_is.exists() && look(&as_it_is, rest) {
            return true;
        }
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut alike = entries.filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part));
        alike.any(|entry| look(&entry.path(), rest))
    }
    let parts: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    look(Path::new("/"), &parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folders(PathBuf);

    impl Folders {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!("nn-found-{}-{name}", std::process::id()));
            for (file, text) in files {
                let path = dir.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            Self(dir)
        }

        fn settings(&self) -> Settings {
            Settings::load(self.0.join("neutrino.conf")).unwrap()
        }

        fn stems(&self, settings: &Settings) -> Vec<String> {
            let found = find(&[self.0.join("a"), self.0.join("b")], "english", settings);
            found.into_iter().map(|f| f.stem).collect()
        }
    }

    impl Drop for Folders {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn first_folder_wins_and_can_switch_off() {
        let dir = Folders::new(
            "first",
            &[
                ("a/off.cfg", "type=0"),
                ("a/same.cfg", "type=4\nname=mine"),
                ("a/box.cfg", "type=4\nneedenigma=1"),
                ("b/off.cfg", "type=4"),
                ("b/same.cfg", "type=4\nname=theirs"),
                ("b/box.cfg", "type=3"),
                ("b/copy.cfg.bak", "type=4"),
                ("b/object.cfg", "type=2"),
                ("b/early.cfg", "type=1\nfullscreen=1\nindex=5"),
            ],
        );
        let settings = dir.settings();
        assert_eq!(dir.stems(&settings), ["early", "same", "box"]);
        let found = find(&[dir.0.join("a"), dir.0.join("b")], "english", &settings);
        assert_eq!((found[1].about.name.as_str(), found[1].how()), ("mine", How::Lua));
        assert_eq!((found[0].how(), found[2].how()), (How::Fullscreen, How::Script));
        assert!(found[2].script.ends_with("b/box.sh"));
    }

    #[test]
    fn settings_say_what_a_plugin_is() {
        let dir = Folders::new("kinds", &[("a/one.cfg", "type=4"), ("a/two.cfg", "type=4")]);
        let mut settings = dir.settings();
        settings.set(table::PLUGINS_DISABLED, "other,one".into());
        settings.set(table::PLUGINS_SCRIPT, "two".into());
        let found = find(&[dir.0.join("a")], "english", &settings);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].stem.as_str(), found[0].how()), ("two", How::Script));
    }

    #[test]
    fn data_in_any_case_and_place() {
        let dir = Folders::new("data", &[("a/Games/DOOM.WAD", "")]);
        let has = |path: &str| {
            let mut found = Found::alone(&dir.0.join("a/x.sh"), "english");
            found.about.data = format!("{}/{path}", dir.0.display());
            found.has_data()
        };
        assert!(has("a/Games/DOOM.WAD") && has("a/games/doom.wad") && has("{b/none,a/games}/doom.wad"));
        assert!(!has("a/games/doom2.wad") && !has("{b,c}/games/doom.wad"));
        assert!(Found::alone(&dir.0.join("a/x.sh"), "english").has_data());
    }

    #[test]
    fn icon_beside_it_or_of_the_system() {
        let dir = Folders::new("icon", &[("a/x_hint.png", ""), ("a/own.svg", ""), ("b/theirs.svg", "")]);
        let icon = |name: &str| {
            let mut found = Found::alone(&dir.0.join("a/x.sh"), "english");
            found.about.icon = name.into();
            found.icon(&dir.0.join("b")).map(|path| path.strip_prefix(&dir.0).unwrap().to_owned())
        };
        assert_eq!(icon("own"), Some("a/own.svg".into()));
        assert_eq!(icon("theirs"), Some("b/theirs.svg".into()));
        assert_eq!(icon(&dir.0.join("b/theirs.svg").display().to_string()), Some("a/x_hint.png".into()));
        assert_eq!(icon(""), Some("a/x_hint.png".into()));
    }
}
