//! Makes one list of `key text` per language from the files in `po`.

#[allow(dead_code)]
#[path = "src/languages.rs"]
mod languages;

use languages::{LANGUAGES, Language};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{env, fs};

/// The fields of an entry, such as msgctxt. A fuzzy one has none.
type Entry = BTreeMap<String, String>;

fn unquoted(text: &str) -> String {
    let mut out = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => match letters.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                other => out.extend(other),
            },
            _ => out.push(letter),
        }
    }
    out
}

fn entries(file: &Path) -> Vec<Entry> {
    let text = fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut all = Vec::new();
    let (mut entry, mut field, mut fuzzy) = (Entry::new(), String::new(), false);
    for (at, line) in text.lines().chain([""]).enumerate().map(|(at, line)| (at + 1, line.trim())) {
        let begins = line.is_empty() || line.starts_with('#') || line.starts_with("msgctxt");
        if begins && entry.keys().any(|name| name.starts_with("msgstr")) {
            let done = std::mem::take(&mut entry);
            if !std::mem::take(&mut fuzzy) {
                all.push(done);
            }
        }
        if let Some(flags) = line.strip_prefix("#,") {
            fuzzy |= flags.split(',').any(|flag| flag.trim() == "fuzzy");
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, text)) = line.strip_suffix('"').and_then(|line| line.split_once('"')) else {
            panic!("{}:{at}: {line}", file.display());
        };
        if !name.is_empty() {
            field = name.trim().to_owned();
        }
        entry.entry(field.clone()).or_default().push_str(&unquoted(text));
    }
    all
}

/// The keys of an entry with their texts. Without a translation there are none.
fn texts(entry: &Entry, language: &Language, is_template: bool) -> Vec<(String, String)> {
    let Some(key) = entry.get("msgctxt") else { return Vec::new() };
    let fields: Vec<(String, String)> = if entry.contains_key("msgid_plural") {
        let field = |(at, form): (usize, &&str)| {
            let name = if is_template { ["msgid", "msgid_plural"][at].into() } else { format!("msgstr[{at}]") };
            (format!("{key}.{form}"), name)
        };
        language.forms.iter().enumerate().map(field).collect()
    } else {
        vec![(key.clone(), if is_template { "msgid" } else { "msgstr" }.into())]
    };
    let text = |(key, field): (String, String)| Some((key, entry.get(&field).filter(|text| !text.is_empty())?.clone()));
    fields.into_iter().map(text).collect::<Option<_>>().unwrap_or_default()
}

fn main() {
    let po = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../po");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo::rerun-if-changed={}", po.display());
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/languages.rs");
    let mut list = String::new();
    for language in LANGUAGES {
        let is_template = language.code == "en";
        let name = if is_template { "neutrino-rs.pot".into() } else { format!("{}.po", language.code) };
        let mut lines = String::new();
        for (key, text) in entries(&po.join(name)).iter().flat_map(|entry| texts(entry, language, is_template)) {
            lines.push_str(&format!("{key} {}\n", text.replace('\n', "\\n")));
        }
        let file = out.join(format!("{}.locale", language.name));
        fs::write(&file, lines).unwrap();
        list.push_str(&format!("include_str!({:?}),\n", file.display().to_string()));
    }
    fs::write(out.join("texts.rs"), format!("[\n{list}]\n")).unwrap();
}
