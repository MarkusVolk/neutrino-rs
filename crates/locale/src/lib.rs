//! The texts of the program in every language it speaks (docs/config.md).
#![deny(unsafe_code)]

mod languages;

pub use languages::{LANGUAGES, Language};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Display;
use std::io;
use std::path::Path;

const FALLBACK: &str = "english";

/// Of each of the `LANGUAGES`, made by build.rs: a `key text` per line.
const BUILT_IN: [&str; LANGUAGES.len()] = include!(concat!(env!("OUT_DIR"), "/texts.rs"));

/// What is built in of a language.
fn built_in(name: &str) -> Option<&'static str> {
    LANGUAGES.iter().zip(BUILT_IN).find(|(language, _)| language.name == name).map(|(_, texts)| texts)
}

/// The language whose name is this, or has more behind a hyphen.
pub fn language(name: &str) -> Option<&'static Language> {
    let name = name.split('-').next().unwrap_or(name);
    LANGUAGES.iter().find(|language| language.name == name)
}

/// The texts in one language; what it lacks is English.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    language: String,
    texts: HashMap<String, String>,
    /// For tests: the English texts, whose keys are shown instead.
    keys: HashMap<&'static str, &'static str>,
}

impl Texts {
    /// The viewer's own files in `own` go before the texts built in. Without the language it is English.
    pub fn load(own: &Path, language: &str) -> io::Result<Self> {
        let mut texts = HashMap::new();
        let found = add(own, language, &mut texts)?;
        if !found || language != FALLBACK {
            add(own, FALLBACK, &mut texts)?;
        }
        Ok(Self { language: if found { language } else { FALLBACK }.to_owned(), texts, keys: HashMap::new() })
    }

    /// Only what is built in.
    pub fn built_in(language: &str) -> Self {
        Self::load(Path::new(""), language).unwrap_or_default()
    }

    /// For tests: every text is its key, and one that has none is a panic.
    pub fn keys(language: &str) -> Self {
        let file = built_in(FALLBACK).unwrap_or_default();
        let keys = file.lines().filter_map(|line| line.split_once(' ')).collect();
        Self { language: language.to_owned(), texts: HashMap::new(), keys }
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    /// A key nobody knows is shown as it is, like a text that needs no translation.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        let is_key = || key.contains('.') && !key.contains([' ', '/']) && !key.ends_with('.');
        assert!(self.keys.is_empty() || self.keys.contains_key(key) || !is_key(), "no text for {key}");
        self.texts.get(key).map_or(key, String::as_str)
    }

    /// The text with its values, which stand in it as `{name}`.
    pub fn with(&self, key: &str, values: &[(&str, &dyn Display)]) -> String {
        if let Some(text) = self.keys.get(key) {
            let named: BTreeSet<_> = values.iter().map(|(name, _)| *name).collect();
            assert_eq!(names(text), named, "{key}");
        }
        filled(self.get(key), values)
    }

    /// The text for so many, which stand in it as `{n}`: `key.one`, `key.few` and so on.
    pub fn count(&self, key: &str, n: usize, values: &[(&str, &dyn Display)]) -> String {
        let values: Vec<_> = values.iter().copied().chain([("n", &n as &dyn Display)]).collect();
        let other = format!("{key}.other");
        if !self.keys.is_empty() {
            self.with(&other, &values);
            return key.to_owned();
        }
        let text = self.texts.get(&format!("{key}.{}", form(&self.language, n)));
        filled(text.map_or_else(|| self.get(&other), String::as_str), &values)
    }

    /// The texts whose key begins so, with the rest of the key.
    pub fn starting<'a>(&'a self, start: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.texts.iter().filter_map(move |(key, text)| Some((key.strip_prefix(start)?, text.as_str())))
    }
}

/// Which form of a word goes with the number.
fn form(name: &str, n: usize) -> &'static str {
    let Some(language) = language(name) else { return if n == 1 { "one" } else { "other" } };
    language.forms[(language.form)(n)]
}

/// What stands in braces.
fn names(text: &str) -> BTreeSet<&str> {
    text.split('{').skip(1).filter_map(|rest| Some(rest.split_once('}')?.0)).collect()
}

/// A value is never looked through for names.
fn filled(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut parts = text.split('{');
    let mut result = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let value = part.split_once('}').and_then(|(name, rest)| {
            let (_, value) = values.iter().find(|(known, _)| *known == name)?;
            Some(format!("{value}{rest}"))
        });
        result.push_str(&value.unwrap_or_else(|| format!("{{{part}")));
    }
    result
}

/// The languages there are, sorted.
pub fn languages(own: &Path) -> Vec<String> {
    let files = own.read_dir().into_iter().flatten().flatten();
    let mut names: Vec<_> =
        files.filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".locale")?.to_owned())).collect();
    names.extend(LANGUAGES.iter().map(|language| language.name.to_owned()));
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
    let built_in = built_in(language);
    if let Some(file) = &file {
        read(&String::from_utf8_lossy(file), texts);
    }
    if let Some(file) = built_in {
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
    use std::collections::BTreeMap;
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
        assert_eq!(
            languages(&own.0),
            [
                "bairisch",
                "dansk",
                "deutsch",
                "english",
                "français",
                "italiano",
                "nederlands",
                "polski",
                "slovak",
                "čeština"
            ]
        );
    }

    #[test]
    fn unknown_language_is_english() {
        for language in ["", "klingon", "../english"] {
            let t = Texts::built_in(language);
            assert_eq!((t.language(), t.get("action.watch")), ("english", "Watch"));
        }
    }

    #[test]
    fn values() {
        let dir = Dir::new(
            "values",
            &[("english", "a {b} of {c}, {b}\nd {n} day, {c}\nx.one {n} day\nx.other {n} days {c}")],
        );
        let t = Texts::load(&dir.0, "english").unwrap();
        assert_eq!(t.with("a", &[("c", &2), ("b", &"{c}")]), "{c} of 2, {c}");
        assert_eq!(t.with("d", &[("c", &"100% full")]), "{n} day, 100% full");
        assert_eq!([0, 1, 2].map(|n| t.count("x", n, &[("c", &"on")])), ["0 days on", "1 day", "2 days on"]);
        let t = Texts::load(&dir.0, "slovak").unwrap();
        // English, as nobody translated it
        assert_eq!(t.count("x", 3, &[("c", &"on")]), "3 days on");
        let words = [1, 2, 5].map(|n| t.count("moviebrowser.wall_episodes", n, &[]));
        assert_eq!(words, ["1 epizóda", "2 epizódy", "5 epizód"]);
    }

    fn texts(file: &str) -> HashMap<&str, &str> {
        file.lines().map(|l| l.split_once(' ').unwrap()).collect()
    }

    /// The form at the end of a key, when it counts something.
    fn counted<'a>(all: &HashMap<&str, &str>, key: &'a str) -> Option<(&'a str, &'a str)> {
        let (base, form) = key.rsplit_once('.')?;
        let is = ["one", "few", "many", "other"].contains(&form) && all.contains_key(format!("{base}.one").as_str());
        is.then_some((base, form))
    }

    /// The forms of each key that counts something, the other keys without any.
    fn keys<'a>(all: &HashMap<&'a str, &str>) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
        let mut keys = BTreeMap::<_, BTreeSet<_>>::new();
        for key in all.keys() {
            match counted(all, key) {
                Some((base, form)) => drop(keys.entry(base).or_default().insert(form)),
                None => drop(keys.entry(*key).or_default()),
            }
        }
        keys
    }

    #[test]
    fn languages_are_right() {
        // The others may wait for a new text until the next version.
        let complete = ["deutsch", "english", "nederlands", "slovak"];
        let english = texts(built_in(FALLBACK).unwrap());
        let known = keys(&english);
        for (Language { name: language, forms, .. }, file) in LANGUAGES.iter().zip(BUILT_IN) {
            let all = texts(file);
            let own = keys(&all);
            let unknown: Vec<_> = own.keys().filter(|key| !known.contains_key(*key)).collect();
            assert!(unknown.is_empty(), "{language}: {unknown:?}");
            assert!(own.len() == known.len() || !complete.contains(language), "{language}");
            let forms: BTreeSet<_> = forms.iter().copied().collect();
            assert_eq!((0..200).map(|n| form(language, n)).collect::<BTreeSet<_>>(), forms, "{language}");
            for (key, has) in own.iter().filter(|(_, has)| !has.is_empty()) {
                assert_eq!(*has, forms, "{language}: {key}");
            }
            for (key, text) in &all {
                let original = counted(&all, key).map_or((*key).to_owned(), |(base, _)| format!("{base}.other"));
                assert_eq!(names(text), names(english[original.as_str()]), "{language}: {key}");
            }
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
        let known = texts(built_in(FALLBACK).unwrap());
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
                &[
                    ("text(\"", "", ""),
                    ("named(\"", "", ""),
                    ("texts.get(\"", "", ""),
                    (".with(\"", "", ""),
                    (".count(\"", "", ".other"),
                ]
            };
            for (call, start, end) in calls {
                for name in named(&source, call) {
                    asked += 1;
                    let key = format!("{start}{name}{end}");
                    if !known.contains_key(key.as_str()) {
                        unknown.push(format!("{}: {key}", file.display()));
                    }
                }
            }
        }
        assert!(asked > 500, "{asked}");
        assert!(unknown.is_empty(), "{unknown:#?}");
    }
}
