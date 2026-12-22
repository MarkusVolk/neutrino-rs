use std::io;
use std::path::Path;

/// The `type` of a plugin, numbered as in the old src/include/plugin.h.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Disabled,
    Game,
    Tool,
    Script,
    Lua,
}

/// The `.cfg` beside a plugin, as far as a Lua plugin uses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub name: String,
    pub description: String,
    pub kind: Kind,
    /// The menu that lists the plugin; 0 is the plugin list.
    pub integration: u32,
    pub hide: bool,
}

impl Description {
    pub fn load(cfg: &Path, language: &str) -> io::Result<Self> {
        let text = String::from_utf8_lossy(&std::fs::read(cfg)?).into_owned();
        let mut parsed = Self::parse(&text, language);
        if parsed.name.is_empty() {
            parsed.name = cfg.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        }
        Ok(parsed)
    }

    /// Texts are in `language` where the file has them, else in English.
    pub fn parse(text: &str, language: &str) -> Self {
        let find = |key: &str| {
            text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| v.trim_end())
        };
        let translated = |key: &str| {
            let own = find(&format!("{key}.{language}")).filter(|v| !v.is_empty());
            own.or_else(|| find(key)).unwrap_or_default().to_owned()
        };
        let number = |key: &str| find(key).and_then(|v| v.trim().parse().ok()).unwrap_or(0u32);
        Self {
            name: translated("name"),
            description: translated("desc"),
            kind: match number("type") {
                1 => Kind::Game,
                2 => Kind::Tool,
                3 => Kind::Script,
                4 => Kind::Lua,
                _ => Kind::Disabled,
            },
            integration: number("integration"),
            hide: number("hide") != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: &str = "type=4\r\nintegration=3\nname=Tool\nname.deutsch=Werkzeug\ndesc=a=b\nhide=1\njunk\n";

    #[test]
    fn language_and_fallback() {
        let d = Description::parse(CFG, "deutsch");
        assert_eq!((d.name.as_str(), d.description.as_str()), ("Werkzeug", "a=b"));
        assert_eq!((d.kind, d.integration, d.hide), (Kind::Lua, 3, true));
        assert_eq!(Description::parse(CFG, "slovak").name, "Tool");
    }

    #[test]
    fn empty_file_is_disabled() {
        let d = Description::parse("", "english");
        assert_eq!((d.kind, d.integration, d.hide), (Kind::Disabled, 0, false));
    }
}
