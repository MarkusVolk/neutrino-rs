//! The files of the logos (docs/contracts/files.md, 5.3).

use nn_dvb::lists::Channel;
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

pub fn find(dirs: &[PathBuf], channel: &Channel) -> Option<PathBuf> {
    let mut names = Vec::new();
    // it comes from the air and becomes part of a path
    if !channel.name.contains(['/', '\0']) {
        names.push(channel.name.clone());
    }
    names.push(special(&channel.name));
    names.push(format!("{:x}", channel.id.0 & 0xffff_ffff_ffff));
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
