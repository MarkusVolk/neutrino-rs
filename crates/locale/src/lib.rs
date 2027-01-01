//! The texts of the program in every language it speaks (docs/config.md).
#![deny(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

const FALLBACK: &str = "english";

const BUILT_IN: &[(&str, &str)] = &[
    ("deutsch", include_str!("../texts/deutsch.locale")),
    ("english", include_str!("../texts/english.locale")),
    ("nederlands", include_str!("../texts/nederlands.locale")),
    ("slovak", include_str!("../texts/slovak.locale")),
];

/// The texts in one language; what it lacks is English.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    language: String,
    texts: HashMap<String, String>,
    /// For tests: the keys there are, which are shown instead of their texts.
    keys: HashSet<&'static str>,
}

impl Texts {
    /// The viewer's own files in `own` go before the texts built in. Without the language it is English.
    pub fn load(own: &Path, language: &str) -> io::Result<Self> {
        let mut texts = HashMap::new();
        let found = add(own, language, &mut texts)?;
        if !found || language != FALLBACK {
            add(own, FALLBACK, &mut texts)?;
        }
        Ok(Self { language: if found { language } else { FALLBACK }.to_owned(), texts, keys: HashSet::new() })
    }

    /// Only what is built in.
    pub fn built_in(language: &str) -> Self {
        Self::load(Path::new(""), language).unwrap_or_default()
    }

    /// For tests: every text is its key, and one that has none is a panic.
    pub fn keys(language: &str) -> Self {
        let (_, file) = BUILT_IN[1];
        let keys = file.lines().filter_map(|line| Some(line.split_once(' ')?.0)).collect();
        Self { language: language.to_owned(), texts: HashMap::new(), keys }
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    /// A key nobody knows is shown as it is, like a text that needs no translation.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        let is_key = || key.contains('.') && !key.contains([' ', '/']) && !key.ends_with('.');
        assert!(self.keys.is_empty() || self.keys.contains(key) || !is_key(), "no text for {key}");
        self.texts.get(key).map_or(key, String::as_str)
    }

    /// The texts whose key begins so, with the rest of the key.
    pub fn starting<'a>(&'a self, start: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.texts.iter().filter_map(move |(key, text)| Some((key.strip_prefix(start)?, text.as_str())))
    }
}

/// The languages there are, sorted.
pub fn languages(own: &Path) -> Vec<String> {
    let files = own.read_dir().into_iter().flatten().flatten();
    let mut names: Vec<_> =
        files.filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".locale")?.to_owned())).collect();
    names.extend(BUILT_IN.iter().map(|(name, _)| (*name).to_owned()));
    names.sort();
    names.dedup();
    names
}

/// The name comes from a settings file and becomes part of a path.
fn valid(language: &str) -> bool {
    !language.is_empty() && !language.contains(['/', '\0'])
}

/// Is there such a language?
fn add(own: &Path, language: &str, texts: &mut HashMap<String, String>) -> io::Result<bool> {
    if !valid(language) {
        return Ok(false);
    }
    let file = match std::fs::read(own.join(format!("{language}.locale"))) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        file => Some(file?),
    };
    let built_in = BUILT_IN.iter().find(|(name, _)| *name == language);
    if let Some(file) = &file {
        read(&String::from_utf8_lossy(file), texts);
    }
    if let Some((_, file)) = built_in {
        read(file, texts);
    }
    Ok(file.is_some() || built_in.is_some())
}

/// The first text of a key stays.
fn read(file: &str, texts: &mut HashMap<String, String>) {
    for line in file.split(['\n', '\r']) {
        if let Some((key, text)) = line.split_once(' ') {
            texts.entry(key.to_owned()).or_insert_with(|| text.replace("\\n", "\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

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
        let dir = Dir::new("missing", &[("english", "a one\nb two\n"), ("magyar", "a egy\n")]);
        let t = Texts::load(&dir.0, "magyar").unwrap();
        assert_eq!((t.get("a"), t.get("b"), t.get("c.d")), ("egy", "two", "c.d"));
        assert_eq!((t.get("action.watch"), t.language()), ("Watch", "magyar"));
    }

    #[test]
    fn lines() {
        let dir = Dir::new("lines", &[("english", "a one\\ntwo  x\r\nnothing\na again\nempty \nlast end")]);
        let t = Texts::load(&dir.0, "english").unwrap();
        assert_eq!(
            (t.get("a"), t.get("nothing"), t.get("empty"), t.get("last")),
            ("one\ntwo  x", "nothing", "", "end")
        );
    }

    #[test]
    fn own_files_first() {
        let own = Dir::new("own", &[("deutsch", "action.watch Gucken"), ("bairisch", "")]);
        let t = Texts::load(&own.0, "deutsch").unwrap();
        assert_eq!((t.get("action.watch"), t.get("messagebox.yes")), ("Gucken", "Ja"));
        assert_eq!(languages(&own.0), ["bairisch", "deutsch", "english", "nederlands", "slovak"]);
    }

    #[test]
    fn unknown_language_is_english() {
        for language in ["", "klingon", "../english"] {
            let t = Texts::built_in(language);
            assert_eq!((t.language(), t.get("action.watch")), ("english", "Watch"));
        }
    }

    fn keys(file: &str) -> Vec<&str> {
        file.lines().map(|l| l.split_once(' ').unwrap().0).collect()
    }

    #[test]
    fn every_language_has_every_text() {
        for (language, file) in BUILT_IN {
            assert_eq!(keys(file), keys(BUILT_IN[1].1), "{language}");
        }
    }

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in dir.read_dir().unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs" || e == "js") {
                found.push(path);
            }
        }
    }

    /// The names that stand in quotes behind `call`.
    fn named<'a>(source: &'a str, call: &str) -> Vec<&'a str> {
        let rests = source.match_indices(call).map(|(at, _)| &source[at + call.len()..]);
        let names = rests.filter_map(|rest| rest.split_once('"'));
        // what ends in a dot is put together
        names.map(|(name, _)| name).filter(|name| name.contains('.') && !name.ends_with('.')).collect()
    }

    #[test]
    fn what_the_program_names_has_a_text() {
        let known: BTreeSet<_> = keys(BUILT_IN[1].1).into_iter().collect();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        sources(&root.join("crates"), &mut files);
        // settings of the old web server, no texts
        files.retain(|file| !file.ends_with("web/src/config.rs"));
        sources(&root.join("data/usr/share/tuxbox/neutrino/httpd/js"), &mut files);
        let (mut asked, mut unknown) = (0, Vec::new());
        for file in files.iter().filter(|file| !file.starts_with(root.join("crates/locale"))) {
            let source = std::fs::read_to_string(file).unwrap();
            let is_web = file.extension().is_some_and(|e| e == "js");
            let calls: &[(&str, &str, &str)] = if is_web {
                &[(" tr(\"", "web.", ""), ("(tr(\"", "web.", ""), ("trn(\"", "web.", ".other"), ("trx(\"", "web.", "")]
            } else {
                &[("text(\"", "", ""), ("named(\"", "", ""), ("texts.get(\"", "", "")]
            };
            for (call, start, end) in calls {
                for name in named(&source, call) {
                    asked += 1;
                    let key = format!("{start}{name}{end}");
                    if !known.contains(key.as_str()) {
                        unknown.push(format!("{}: {key}", file.display()));
                    }
                }
            }
        }
        assert!(asked > 500, "{asked}");
        assert!(unknown.is_empty(), "{unknown:#?}");
    }
}
