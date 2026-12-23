//! The time zone of the box.

use std::error::Error;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

/// Names as they are shown and kept, with those of the system.
const LIST: &str = "/etc/timezone.xml";
const LOCAL: &str = "/etc/localtime";
const DATA: &str = "/usr/share/zoneinfo";

fn read(text: &str, has: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let Ok(document) = roxmltree::Document::parse(text) else { return Vec::new() };
    let zone = |node: roxmltree::Node| Some((node.attribute("name")?.to_owned(), node.attribute("zone")?.to_owned()));
    let nodes = document.descendants().filter(|node| node.has_tag_name("zone"));
    nodes.filter_map(zone).filter(|(_, zone)| has(zone)).collect()
}

/// Those the box knows. Empty where it is not ours to set.
pub fn all() -> Vec<(String, String)> {
    if !nn_hal::is_root() {
        return Vec::new();
    }
    // some are written in the encoding of old systems, but only in their names
    let text = std::fs::read(LIST).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    read(&text, |zone| Path::new(DATA).join(zone).is_file())
}

/// The one of the system.
pub fn of_system() -> String {
    let link = std::fs::read_link(LOCAL).unwrap_or_default();
    let link = link.to_string_lossy();
    link.split_once("zoneinfo/").map_or("UTC", |(_, zone)| zone).to_owned()
}

pub fn set(name: &str) -> Result<(), Box<dyn Error>> {
    let Some((_, zone)) = all().into_iter().find(|(known, _)| known == name) else { return Ok(()) };
    if of_system() == zone {
        return Ok(());
    }
    let part = PathBuf::from(format!("{LOCAL}.new"));
    let _ = std::fs::remove_file(&part);
    symlink(Path::new(DATA).join(&zone), &part)?;
    std::fs::rename(part, LOCAL)?;
    std::fs::write("/etc/timezone", format!("{zone}\n"))?;
    nn_hal::read_time_zone();
    println!("[time] zone {zone}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_zones_the_box_has() {
        let text = r#"<?xml version="1.0" encoding="iso-8859-1" ?>
            <timezone><zone name="(GMT) A &amp; B" zone="GMT" /><zone name="C" zone="Gone" /><zone name="D" /></timezone>"#;
        assert_eq!(read(text, |zone| zone != "Gone"), [("(GMT) A & B".to_owned(), "GMT".to_owned())]);
        assert!(read("<timezone", |_| true).is_empty());
    }
}
