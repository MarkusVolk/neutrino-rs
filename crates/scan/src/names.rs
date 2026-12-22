//! Names of channels, providers and bouquets.

use nn_dvb::sources::Kind;
use nn_dvb::{Error, Result};
use roxmltree::Document;
use std::io::ErrorKind;
use std::path::Path;

/// providermap.xml: other names for providers. Format: docs/contracts/files.md, section 2.6.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderNames(Vec<Entry>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    /// Stream and network it is for.
    transponder: Option<(u16, u16)>,
    name: String,
    /// Only then `name` is the old one.
    new: Option<String>,
}

impl ProviderNames {
    /// Empty without the file.
    pub fn load(path: &Path) -> Result<Self> {
        let text = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(Error::Io { path: path.to_owned(), source }),
        };
        let document = Document::parse(&text).map_err(|source| Error::Xml { path: path.to_owned(), source })?;
        let entries = document.root_element().children().filter(|node| node.is_element()).map(|node| {
            let id = |name| {
                let text = node.attribute(name).unwrap_or("").trim();
                u16::from_str_radix(text.trim_start_matches("0x"), 16).ok().filter(|&id| id != 0)
            };
            let text = |name| node.attribute(name).filter(|text| !text.is_empty()).map(str::to_owned);
            Entry { transponder: id("id").zip(id("on")), name: text("name").unwrap_or_default(), new: text("newname") }
        });
        Ok(Self(entries.collect()))
    }

    /// The first entry that fits counts.
    pub fn replace(&self, name: String, stream: u16, network: u16) -> String {
        let found = self.0.iter().find_map(|entry| {
            let here = entry.transponder == Some((stream, network));
            match (&entry.new, entry.transponder) {
                (_, Some(_)) if !here => None,
                (Some(new), _) => (entry.name == name).then_some(new),
                (None, Some(_)) => Some(&entry.name),
                (None, None) => entry.name.eq_ignore_ascii_case(&name).then_some(&entry.name),
            }
        });
        found.filter(|new| !new.is_empty()).cloned().unwrap_or(name)
    }
}

/// Without the blanks some senders fill their names with.
pub fn tidy(name: &str) -> String {
    let mut name = name.trim().to_owned();
    while name.contains("  ") {
        name = name.replace("  ", " ");
    }
    name
}

/// The bouquet of a provider begins with where it is.
pub fn bouquet(kind: Kind, position: i16, provider: &str) -> String {
    let letter = match kind {
        Kind::Satellite if position > 0 => 'E',
        Kind::Satellite => 'W',
        Kind::Cable => 'C',
        Kind::Terrestrial => 'T',
    };
    let tenths = position.unsigned_abs();
    format!("[{letter}{:03}.{}] {provider}", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_are_renamed() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/files/providermap.xml");
        let names = ProviderNames::load(&file).unwrap();
        let named = |name: &str, stream| names.replace(name.into(), stream, 1);
        assert_eq!([named("Any", 0x3f0), named("OLD", 0x404), named("Old", 0x404)], ["First Provider", "New", "Old"]);
        assert_eq!([named("ARD", 9), named("ZDFvision", 9), named("zdfvision", 9)], ["ard", "ZDF", "zdfvision"]);
        assert_eq!(names.replace("Any".into(), 0x3f0, 2), "Any");
        assert_eq!(ProviderNames::load(Path::new("/nowhere/providermap.xml")).unwrap(), ProviderNames::default());
    }

    /// SCN-11
    #[test]
    fn bouquets_are_named_by_place() {
        let names = [
            bouquet(Kind::Satellite, 192, "One"),
            bouquet(Kind::Satellite, -8, "Two"),
            bouquet(Kind::Cable, 0xf01, "Three"),
            bouquet(Kind::Terrestrial, 0xe11, "Four"),
        ];
        assert_eq!(names, ["[E019.2] One", "[W000.8] Two", "[C384.1] Three", "[T360.1] Four"]);
    }

    #[test]
    fn blanks() {
        assert_eq!([tidy("  A   B "), tidy(" "), tidy("A")], ["A B", "", "A"]);
    }
}
