/// What is known about a setting; menu, web interface and MCP are made from it.
#[derive(Debug, PartialEq, Eq)]
pub struct Setting {
    pub key: &'static str,
    /// Key of its text in the locale files. None: remembered or only for the file, on no page.
    pub label: Option<&'static str>,
    pub kind: Kind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    Bool {
        default: bool,
    },
    Int {
        default: i64,
        min: i64,
        max: i64,
    },
    /// Values with their texts: keys of the locale files, or the text itself.
    Choice {
        default: i64,
        values: &'static [(i64, &'static str)],
    },
    Text {
        default: &'static str,
    },
}

impl Setting {
    pub fn default_text(&self) -> String {
        match self.kind {
            Kind::Bool { default } => default.to_string(),
            Kind::Int { default, .. } | Kind::Choice { default, .. } => default.to_string(),
            Kind::Text { default } => default.to_owned(),
        }
    }
}

/// A setting with a type, so that a caller gets a bool out of a switch and nothing else.
pub trait Typed {
    type Value;
    fn setting(&self) -> &'static Setting;
    /// From the text of the file, or the default without one.
    fn read(&self, text: Option<&str>) -> Self::Value;
    fn write(&self, value: Self::Value) -> String;
}

macro_rules! typed {
    ($($(#[$doc:meta])* $name:ident)*) => { $(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name(pub(crate) &'static Setting);

        impl $name {
            pub const fn info(self) -> &'static Setting {
                self.0
            }
        }
    )* };
}

typed! {
    Bool
    Int
    Choice
    /// Paths are texts, too.
    Text
}

impl Typed for Bool {
    type Value = bool;

    fn setting(&self) -> &'static Setting {
        self.0
    }

    fn read(&self, text: Option<&str>) -> bool {
        match (text, &self.0.kind) {
            (Some(text), _) => !matches!(text, "false" | "0"),
            (None, Kind::Bool { default }) => *default,
            _ => unreachable!("{} is no switch", self.0.key),
        }
    }

    fn write(&self, value: bool) -> String {
        value.to_string()
    }
}

impl Typed for Int {
    type Value = i64;

    fn setting(&self) -> &'static Setting {
        self.0
    }

    fn read(&self, text: Option<&str>) -> i64 {
        let Kind::Int { default, min, max } = self.0.kind else { unreachable!("{} is no number", self.0.key) };
        text.map_or(default, number).clamp(min, max)
    }

    fn write(&self, value: i64) -> String {
        self.read(Some(&value.to_string())).to_string()
    }
}

impl Typed for Choice {
    type Value = i64;

    fn setting(&self) -> &'static Setting {
        self.0
    }

    /// The default for a value that is not offered.
    fn read(&self, text: Option<&str>) -> i64 {
        let Kind::Choice { default, values } = self.0.kind else { unreachable!("{} is no choice", self.0.key) };
        text.map(number).filter(|n| values.iter().any(|(value, _)| value == n)).unwrap_or(default)
    }

    fn write(&self, value: i64) -> String {
        self.read(Some(&value.to_string())).to_string()
    }
}

impl Typed for Text {
    type Value = String;

    fn setting(&self) -> &'static Setting {
        self.0
    }

    fn read(&self, text: Option<&str>) -> String {
        let Kind::Text { default } = self.0.kind else { unreachable!("{} is no text", self.0.key) };
        text.unwrap_or(default).to_owned()
    }

    fn write(&self, value: String) -> String {
        value
    }
}

/// As the old program reads one: `true` and `false`, else atoll().
fn number(text: &str) -> i64 {
    match text {
        "true" => return 1,
        "false" => return 0,
        _ => {}
    }
    let text = text.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let digits = &digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())];
    if digits.is_empty() {
        return 0;
    }
    let negative = text.starts_with('-');
    digits.parse::<i128>().map_or(if negative { i64::MIN } else { i64::MAX }, |n| {
        (if negative { -n } else { n }).clamp(i64::MIN.into(), i64::MAX.into()) as i64
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_atoll() {
        let cases = [("13x", 13), (" -7", -7), ("+5", 5), ("x", 0), ("", 0), ("-", 0), ("true", 1), ("false", 0)];
        for (text, value) in cases {
            assert_eq!(number(text), value, "{text:?}");
        }
        assert_eq!(number("-3999999999999999"), -3999999999999999);
        assert_eq!((number("9223372036854775808"), number(&format!("-{}", "9".repeat(60)))), (i64::MAX, i64::MIN));
    }

    #[test]
    fn values_of_each_kind() {
        static SWITCH: Setting = Setting { key: "s", label: None, kind: Kind::Bool { default: true } };
        let switch = Bool(&SWITCH);
        assert_eq!(["0", "false", "", "false\r", "2"].map(|t| switch.read(Some(t))), [false, false, true, true, true]);
        assert!(switch.read(None));

        static NUMBER: Setting = Setting { key: "n", label: None, kind: Kind::Int { default: 5, min: 1, max: 9 } };
        let int = Int(&NUMBER);
        assert_eq!([None, Some("99"), Some("junk"), Some("7")].map(|t| int.read(t)), [5, 9, 1, 7]);
        assert_eq!(int.write(100), "9");

        static CHOICE: Setting =
            Setting { key: "c", label: None, kind: Kind::Choice { default: 2, values: &[(0, "a"), (2, "b")] } };
        let choice = Choice(&CHOICE);
        assert_eq!([None, Some("1"), Some("0"), Some("false")].map(|t| choice.read(t)), [2, 2, 0, 0]);
        assert_eq!(choice.write(7), "2");
    }
}
