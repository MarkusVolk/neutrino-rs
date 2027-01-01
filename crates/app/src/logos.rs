//! The files of the logos (docs/contracts/files.md, 5.3).

use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const TYPES: [&str; 4] = ["svg", "png", "jpg", "gif"];

/// The name as those who make logos write it.
fn special(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            ' ' | '+' | '&' | '!' | ',' | ';' | ':' | '*' | '\'' | '?' | '|' | '/' | '\\' => out.push('-'),
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            'ø' => out.push('o'),
            c => out.push(c.to_ascii_lowercase()),
        }
    }
    out
}

/// The files are looked for once.
#[derive(Default)]
pub struct Logos {
    dirs: Vec<PathBuf>,
    known: RefCell<HashMap<ChannelId, Option<PathBuf>>>,
    /// Those of the programmes in each folder: the names and the endings.
    programmes: OnceCell<Vec<Vec<(String, String)>>>,
    /// All others by the letters and digits of their names, that of the viewer before ours.
    stations: OnceCell<HashMap<String, PathBuf>>,
}

/// The words of a name in letters and digits only.
fn words(name: &str) -> Vec<String> {
    let name = special(&name.to_lowercase());
    name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn names_in(dir: &Path) -> Vec<(String, String)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let name = |file: std::fs::DirEntry| {
        let name = file.file_name().into_string().ok()?;
        name.rsplit_once('.').map(|(name, kind)| (name.to_owned(), kind.to_owned()))
    };
    files.filter_map(name).collect()
}

impl Logos {
    pub fn new(dirs: Vec<PathBuf>) -> Self {
        Self { dirs, ..Self::default() }
    }

    /// A programme may have one of its own, under the beginning of its title.
    pub fn of_programme(&self, title: &str) -> Option<PathBuf> {
        let title = special(title);
        let listed =
            self.programmes.get_or_init(|| self.dirs.iter().map(|dir| names_in(&dir.join("events"))).collect());
        let begins = |name: &str| !name.is_empty() && title.starts_with(name);
        TYPES.iter().find_map(|kind| {
            self.dirs.iter().zip(listed).find_map(|(dir, names)| {
                let fits = names.iter().filter(|(name, of)| of == kind && begins(name));
                let (name, _) = fits.max_by_key(|(name, _)| name.len())?;
                Some(dir.join("events").join(format!("{name}.{kind}")))
            })
        })
    }

    /// Stations of the internet are called after their brand, with more behind it or without.
    pub fn of_station(&self, name: &str) -> Option<PathBuf> {
        let listed = self.stations.get_or_init(|| {
            let mut all = HashMap::new();
            for kind in TYPES {
                for dir in &self.dirs {
                    for (name, _) in names_in(dir).into_iter().filter(|(_, of)| of == kind) {
                        let path = dir.join(format!("{name}.{kind}"));
                        all.entry(words(&name).concat()).or_insert(path);
                    }
                }
            }
            all
        });
        let words = words(name);
        (1..=words.len()).rev().find_map(|count| listed.get(&words[..count].concat()).cloned())
    }

    pub fn of(&self, channel: &Channel) -> Option<PathBuf> {
        self.known.borrow_mut().entry(channel.id).or_insert_with(|| find(&self.dirs, channel)).clone()
    }
}

/// The folder of the viewer goes first.
pub fn folders(settings: &nn_config::Settings) -> Vec<PathBuf> {
    [
        settings.get(nn_config::table::LOGO_HDD_DIR).as_str(),
        "/var/tuxbox/icons/logo",
        "/usr/share/tuxbox/neutrino/icons/logo",
    ]
    .into_iter()
    .filter(|dir| !dir.is_empty())
    .map(PathBuf::from)
    .collect()
}

pub fn find(dirs: &[PathBuf], channel: &Channel) -> Option<PathBuf> {
    find_named(dirs, &channel.name, Some(channel.id))
}

pub fn find_named(dirs: &[PathBuf], name: &str, id: Option<ChannelId>) -> Option<PathBuf> {
    let mut names = Vec::new();
    // it comes from the air and becomes part of a path
    if !name.contains(['/', '\0']) {
        names.push(name.to_owned());
    }
    names.push(special(name));
    names.extend(id.map(|id| format!("{:x}", id.0 & 0xffff_ffff_ffff)));
    let files = TYPES.iter().flat_map(|kind| names.iter().map(move |name| format!("{name}.{kind}")));
    files.flat_map(|file| dirs.iter().map(move |dir| dir.join(&file))).find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logos_of_programmes() {
        let dir = std::env::temp_dir().join(format!("nn-logos-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("events")).unwrap();
        std::fs::write(dir.join("events/die-sendung.png"), "").unwrap();
        let logos = Logos::new(vec!["/nowhere".into(), dir.clone()]);
        let found = |title| logos.of_programme(title);
        assert_eq!(found("Die Sendung mit der Maus"), Some(dir.join("events/die-sendung.png")));
        assert_eq!((found("Die"), found(""), found("../events/die")), (None, None, None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn logos_of_stations() {
        let dir = std::env::temp_dir().join(format!("nn-stations-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for file in ["bayern1.svg", "ndr.svg", "ndr-info.png", "rbb88.8.svg", "oe1.svg"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        let logos = Logos::new(vec!["/nowhere".into(), dir.clone()]);
        let found = |name| logos.of_station(name).map(|path| path.file_name().unwrap().to_owned());
        assert_eq!(found("Bayern 1").unwrap(), "bayern1.svg");
        assert_eq!(found("BAYERN 1 - Franken").unwrap(), "bayern1.svg");
        assert_eq!(found("NDR Info (Hamburg)").unwrap(), "ndr-info.png");
        assert_eq!(found("NDR 2").unwrap(), "ndr.svg");
        assert_eq!(found("rbb 88.8").unwrap(), "rbb88.8.svg");
        assert_eq!(found("Ö1 | ORF").unwrap(), "oe1.svg");
        assert_eq!((found("Bayern"), found("Radio NDR"), found("")), (None, None, None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn special_names() {
        assert_eq!(special("Tür & Tor+ HD"), "tuer---tor--hd");
        assert_eq!(special("../a"), "..-a");
    }
}
