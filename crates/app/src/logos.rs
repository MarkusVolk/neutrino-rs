//! The files of the logos (docs/contracts/files.md, 5.3).

use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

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
}

impl Logos {
    pub fn new(dirs: Vec<PathBuf>) -> Self {
        Self { dirs, ..Self::default() }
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
    fn special_names() {
        assert_eq!(special("Tür & Tor+ HD"), "tuer---tor--hd");
        assert_eq!(special("../a"), "..-a");
    }
}
