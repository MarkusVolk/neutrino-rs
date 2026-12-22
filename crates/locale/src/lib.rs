//! The texts of the program, from the locale files of the old one (docs/contracts/files.md, 5.1).
#![deny(unsafe_code)]

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

const FALLBACK: &str = "english";

/// Texts the old program does not have.
const NEW: &[(&str, &str)] = &[
    ("english", include_str!("../texts/english.locale")),
    ("deutsch", include_str!("../texts/deutsch.locale")),
    ("nederlands", include_str!("../texts/nederlands.locale")),
    ("slovak", include_str!("../texts/slovak.locale")),
];

/// The texts in one language; what it lacks is English.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    language: String,
    texts: HashMap<String, String>,
}

impl Texts {
    /// `dirs` in the order they are searched, the viewer's own first. Without the language it is English.
    pub fn load(dirs: &[PathBuf], language: &str) -> io::Result<Self> {
        let mut texts = HashMap::new();
        let own = if valid(language) { find(dirs, language)? } else { None };
        let found = own.is_some();
        if let Some(file) = own {
            read(&file, &mut texts);
            read_new(language, &mut texts);
        }
        if !found || language != FALLBACK {
            let file =
                find(dirs, FALLBACK)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no locale file"))?;
            read(&file, &mut texts);
            read_new(FALLBACK, &mut texts);
        }
        Ok(Self { language: if found { language } else { FALLBACK }.to_owned(), texts })
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    /// A key nobody knows is shown as it is, like a text that needs no translation.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key).map_or(key, String::as_str)
    }

    /// The texts whose key begins so, with the rest of the key.
    pub fn starting<'a>(&'a self, start: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.texts.iter().filter_map(move |(key, text)| Some((key.strip_prefix(start)?, text.as_str())))
    }
}

/// The languages there are, sorted.
pub fn languages(dirs: &[PathBuf]) -> Vec<String> {
    let files = dirs.iter().filter_map(|d| d.read_dir().ok()).flatten().flatten();
    let mut names: Vec<_> =
        files.filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".locale")?.to_owned())).collect();
    names.sort();
    names.dedup();
    names
}

/// It comes from a settings file and becomes part of a path.
fn valid(language: &str) -> bool {
    !language.is_empty() && !language.contains(['/', '\0'])
}

fn find(dirs: &[PathBuf], language: &str) -> io::Result<Option<Vec<u8>>> {
    for dir in dirs {
        match std::fs::read(Path::new(dir).join(format!("{language}.locale"))) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            file => return file.map(Some),
        }
    }
    Ok(None)
}

fn read_new(language: &str, texts: &mut HashMap<String, String>) {
    if let Some((_, file)) = NEW.iter().find(|(name, _)| *name == language) {
        read(file.as_bytes(), texts);
    }
}

/// The first text of a key stays.
fn read(file: &[u8], texts: &mut HashMap<String, String>) {
    for line in String::from_utf8_lossy(file).split(['\n', '\r']) {
        if let Some((key, text)) = line.split_once(' ') {
            texts.entry(key.to_owned()).or_insert_with(|| text.replace("\\n", "\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::slice::from_ref;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!("nn-locale-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            for (file, text) in files {
                std::fs::write(dir.join(format!("{file}.locale")), text).unwrap();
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
    fn missing_texts_are_english() {
        let dir = Dir::new("missing", &[("english", "a one\nb two\n"), ("deutsch", "a eins\n")]);
        let t = Texts::load(from_ref(&dir.0), "deutsch").unwrap();
        assert_eq!((t.get("a"), t.get("b"), t.get("c.d")), ("eins", "two", "c.d"));
        assert_eq!(t.language(), "deutsch");
    }

    #[test]
    fn lines() {
        let dir = Dir::new("lines", &[("english", "a one\\ntwo  x\r\nnothing\na again\nempty \nlast end")]);
        let t = Texts::load(from_ref(&dir.0), "english").unwrap();
        assert_eq!(
            (t.get("a"), t.get("nothing"), t.get("empty"), t.get("last")),
            ("one\ntwo  x", "nothing", "", "end")
        );
    }

    #[test]
    fn own_files_first() {
        let own = Dir::new("own", &[("english", "a mine")]);
        let all = Dir::new("all", &[("english", "a theirs"), ("deutsch", "")]);
        let dirs = [own.0.clone(), all.0.clone()];
        assert_eq!(Texts::load(&dirs, "english").unwrap().get("a"), "mine");
        assert_eq!(languages(&dirs), ["deutsch", "english"]);
    }

    #[test]
    fn new_texts_in_every_language() {
        let keys = |file: &str| file.lines().map(|l| l.split_once(' ').unwrap().0.to_owned()).collect::<Vec<_>>();
        for (language, file) in NEW {
            assert_eq!(keys(file), keys(NEW[0].1), "{language}");
        }
        let dir = Dir::new("new", &[("english", ""), ("deutsch", ""), ("magyar", "")]);
        let get = |l| Texts::load(from_ref(&dir.0), l).unwrap().get("action.watch").to_owned();
        assert_eq!((get("deutsch"), get("magyar")), ("Ansehen".to_owned(), "Watch".to_owned()));
    }

    #[test]
    fn unknown_language_is_english() {
        let dir = Dir::new("unknown", &[("english", "a one")]);
        for language in ["", "klingon", "../english"] {
            let t = Texts::load(from_ref(&dir.0), language).unwrap();
            assert_eq!((t.language(), t.get("a")), ("english", "one"));
        }
        assert!(Texts::load(&[], "english").is_err());
    }
}
