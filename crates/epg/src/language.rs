//! Which language of a programme's texts is shown (`epglanguages.conf`).

use crate::Code;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The first text, whatever its language.
    Off,
    /// All texts, whatever is wanted.
    All,
    /// The first wanted language, else the first one there is.
    FirstFirst,
    /// The first wanted language, else all.
    #[default]
    FirstAll,
    /// All wanted languages, else the first one there is.
    AllFirst,
    AllAll,
}

const NAMES: [(Mode, &str); 6] = [
    (Mode::Off, "OFF"),
    (Mode::All, "ALL"),
    (Mode::FirstFirst, "FIRST_FIRST"),
    (Mode::FirstAll, "FIRST_ALL"),
    (Mode::AllFirst, "ALL_FIRST"),
    (Mode::AllAll, "ALL_ALL"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Languages {
    pub mode: Mode,
    /// ISO 639, the most wanted first.
    pub wanted: Vec<String>,
}

impl Languages {
    pub fn parse(file: &str) -> Self {
        let mut words = file.split_whitespace();
        let mode = words.next().and_then(|word| NAMES.iter().find(|(_, name)| *name == word));
        Self { mode: mode.map(|(mode, _)| *mode).unwrap_or_default(), wanted: words.map(str::to_owned).collect() }
    }

    /// Without a file nothing is wanted, and all texts are shown.
    pub fn load(path: &Path) -> Self {
        Self::parse(&String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()))
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mode = NAMES.iter().find(|(mode, _)| *mode == self.mode).map_or("", |(_, name)| name);
        let lines: String = std::iter::once(mode).chain(self.words()).flat_map(|word| [word, "\n"]).collect();
        nn_config::write(path, lines.as_bytes(), 0o644)
    }

    /// A list without a language is written as the old program does it.
    fn words(&self) -> impl Iterator<Item = &str> {
        let none = self.wanted.is_empty().then_some("OFF");
        self.wanted.iter().map(String::as_str).chain(none)
    }

    /// One title only, also where all languages are wanted.
    pub(crate) fn title<'a>(&self, texts: impl Iterator<Item = (Code, &'a str)> + Clone) -> String {
        self.pick(texts, true)
    }

    pub(crate) fn text<'a>(&self, texts: impl Iterator<Item = (Code, &'a str)> + Clone) -> String {
        self.pick(texts, false)
    }

    fn pick<'a>(&self, texts: impl Iterator<Item = (Code, &'a str)> + Clone, one: bool) -> String {
        if self.mode == Mode::Off {
            return texts.clone().next().map(|(_, text)| text.to_owned()).unwrap_or_default();
        }
        let filled = texts.filter(|(_, text)| !text.is_empty());
        let mut found: Vec<&str> = Vec::new();
        if self.mode != Mode::All {
            let wanted = self.wanted.iter().map(|name| Code::from(name.as_str()));
            found
                .extend(wanted.filter_map(|want| filled.clone().find(|(code, _)| *code == want)).map(|(_, text)| text));
            if one || matches!(self.mode, Mode::FirstFirst | Mode::FirstAll) {
                found.truncate(1);
            }
        }
        if found.is_empty() {
            found.extend(filled.map(|(_, text)| text));
            if one || matches!(self.mode, Mode::FirstFirst | Mode::AllFirst) {
                found.truncate(1);
            }
        }
        found.join(" \n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        let texts = [("fra", "un"), ("eng", "one"), ("deu", "eins"), ("ita", "")].map(|(l, t)| (Code::from(l), t));
        let pick = |mode, wanted: &[&str]| {
            let languages = Languages { mode, wanted: wanted.iter().map(|s| s.to_string()).collect() };
            languages.text(texts.iter().copied())
        };
        assert_eq!(pick(Mode::FirstAll, &["ita", "deu", "eng"]), "eins");
        assert_eq!(pick(Mode::FirstAll, &["spa"]), "un \none \neins");
        assert_eq!(pick(Mode::FirstFirst, &["spa"]), "un");
        assert_eq!(pick(Mode::AllFirst, &["deu", "eng"]), "eins \none");
        assert_eq!(pick(Mode::AllFirst, &["spa"]), "un");
        assert_eq!(pick(Mode::AllAll, &["spa"]), "un \none \neins");
        assert_eq!(pick(Mode::All, &["deu"]), "un \none \neins");
        assert_eq!(pick(Mode::Off, &["deu"]), "un");
        let all = Languages { mode: Mode::All, wanted: Vec::new() };
        assert_eq!(all.title(texts.iter().copied()), "un");
    }

    #[test]
    fn file() {
        let path = "../../tests/data/files/epglanguages.conf";
        let languages = Languages::load(Path::new(path));
        assert_eq!(languages, Languages { mode: Mode::All, wanted: vec!["deu".into(), "ger".into(), "eng".into()] });
        assert_eq!(Languages::parse("other deu"), Languages { mode: Mode::FirstAll, wanted: vec!["deu".into()] });
        let dir = crate::saved::tests::dir("languages");
        let path = dir.join("epglanguages.conf");
        assert_eq!(Languages::load(&path), Languages::default());
        languages.save(&path).unwrap();
        assert_eq!(Languages::load(&path), languages);
        Languages::default().save(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"FIRST_ALL\nOFF\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
