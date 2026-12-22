//! `epgmap.xml` and `*.epgmap*`: channels that take their guide from another channel or from an XMLTV guide.

use crate::xml::{self, Item};
use nn_dvb::ChannelId;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Maps {
    /// The channel whose guide is shown.
    pub channels: HashMap<ChannelId, ChannelId>,
    /// The name of the channel in an XMLTV guide.
    pub names: HashMap<ChannelId, String>,
}

impl Maps {
    /// Reads the maps of these directories; a later one goes before an earlier one.
    pub fn load(dirs: &[&Path]) -> Self {
        let mut maps = Self::default();
        for dir in dirs {
            let is_map = |path: &PathBuf| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                name == "epgmap.xml" || name.contains(".epgmap")
            };
            let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
            let mut files: Vec<PathBuf> = entries.map(|entry| entry.path()).filter(is_map).collect();
            files.sort();
            for file in files {
                if let Err(e) = maps.read(&file) {
                    eprintln!("{}: {e}", file.display());
                }
            }
        }
        maps
    }

    fn read(&mut self, path: &Path) -> std::io::Result<()> {
        let (mut channel, mut name) = (None, String::new());
        let mut depth = 0;
        xml::read(File::open(path)?, |item| {
            match item {
                Item::Open(element) => {
                    depth = element.depth;
                    if depth == 2 {
                        channel = Some(ChannelId(element.hex("channel_id"))).filter(|id| id.0 != 0);
                        name.clear();
                        let guide = element.hex("new_epg_id");
                        if let (Some(channel), 1..) = (channel, guide) {
                            self.channels.insert(channel, ChannelId(guide));
                        }
                    }
                }
                Item::Text(text) if depth == 2 => name.push_str(text),
                Item::Text(_) => {}
                Item::Close => {
                    if let (2, Some(channel), false) = (depth, channel, name.trim().is_empty()) {
                        self.names.insert(channel, name.clone());
                    }
                    depth -= 1;
                }
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        let dir = crate::saved::tests::dir("map");
        let (first, second) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::copy("../../tests/data/files/epgmap.xml", first.join("epgmap.xml")).unwrap();
        std::fs::write(second.join("x.epgmap.xml"), "<m><c channel_id='ffffffff01234568'>new.example</c></m>").unwrap();
        std::fs::write(second.join("epgmap.xml.bak"), "<m><c channel_id='1' new_epg_id='1'/></m>").unwrap();
        let maps = Maps::load(&[&first, &dir.join("none"), &second]);
        let id = |low: u64| ChannelId(0xffff_ffff_0123_4500 + low);
        assert_eq!(maps.channels, [(id(0x67), ChannelId(0xc0040003f0283d)), (id(0x69), ChannelId(2))].into());
        assert_eq!(maps.names, [(id(0x68), "new.example".into()), (id(0x69), "two.example".into())].into());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
