/// A language there are texts in.
#[derive(Debug)]
pub struct Language {
    /// As the people who speak it call it; the settings and the files of a viewer have this name.
    pub name: &'static str,
    /// ISO 639-1, the name of the file in `po`.
    pub code: &'static str,
    /// As the directory of the radio stations calls it.
    pub english: &'static str,
    /// The forms of a word beside a number, in the order of the file, by the names of Unicode, which a browser uses, too.
    pub forms: &'static [&'static str],
    /// Which of them goes with the number.
    pub form: fn(usize) -> usize,
}

const ONE_OTHER: &[&str] = &["one", "other"];

fn one_other(n: usize) -> usize {
    usize::from(n != 1)
}

const ONE_FEW_OTHER: &[&str] = &["one", "few", "other"];

fn one_few_other(n: usize) -> usize {
    match n {
        1 => 0,
        2..=4 => 1,
        _ => 2,
    }
}

/// Sorted by name.
pub const LANGUAGES: &[Language] = &[
    Language { name: "dansk", code: "da", english: "danish", forms: ONE_OTHER, form: one_other },
    Language { name: "deutsch", code: "de", english: "german", forms: ONE_OTHER, form: one_other },
    Language { name: "english", code: "en", english: "english", forms: ONE_OTHER, form: one_other },
    Language { name: "français", code: "fr", english: "french", forms: ONE_OTHER, form: |n| usize::from(n > 1) },
    Language { name: "italiano", code: "it", english: "italian", forms: ONE_OTHER, form: one_other },
    Language { name: "nederlands", code: "nl", english: "dutch", forms: ONE_OTHER, form: one_other },
    Language {
        name: "polski",
        code: "pl",
        english: "polish",
        forms: &["one", "few", "many"],
        form: |n| match (n, n % 10, n % 100) {
            (1, ..) => 0,
            (_, _, 12..=14) => 2,
            (_, 2..=4, _) => 1,
            _ => 2,
        },
    },
    Language { name: "slovak", code: "sk", english: "slovak", forms: ONE_FEW_OTHER, form: one_few_other },
    Language { name: "čeština", code: "cs", english: "czech", forms: ONE_FEW_OTHER, form: one_few_other },
];
