use crate::host::Key;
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

/// The menu a plugin wants to be in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Integration {
    /// The list of its kind.
    #[default]
    List,
    Main,
    Multimedia,
    Settings,
    Service,
    Information,
    Software,
    Power,
    Network,
}

/// What becomes of the menus a plugin was started from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum After {
    #[default]
    Menu,
    /// The menu it was in is closed.
    Above,
    Live,
}

/// The `.cfg` beside a plugin (docs/contracts/files.md, 6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub name: String,
    pub description: String,
    pub kind: Kind,
    pub integration: Integration,
    /// Its place in a list; the others follow from 100 on.
    pub index: Option<i32>,
    /// A colour.
    pub key: Option<Key>,
    /// The file it does not run without, in any case; `{a,b}` stands for either.
    pub data: String,
    /// A name or a file.
    pub icon: String,
    /// Where its cover comes from, and the title it has there if that is another one.
    pub covers: String,
    pub cover: String,
    /// Its output is shown line by line.
    pub shell_window: bool,
    pub terminal: bool,
    /// It draws on the display itself.
    pub fullscreen: bool,
    pub hide: bool,
    pub after: After,
    /// It is for another program than this one.
    pub foreign: bool,
}

/// Nobody reads further.
const LINES: usize = 20;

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
            let mut pairs = text.lines().take(LINES).filter_map(|l| l.split_once('='));
            pairs.find(|(k, _)| *k == key).map(|(_, v)| v.trim_end())
        };
        let translated = |key: &str| {
            let own = find(&format!("{key}.{language}")).filter(|v| !v.is_empty());
            own.or_else(|| find(key)).unwrap_or_default().to_owned()
        };
        let number = |key: &str| find(key).and_then(|v| v.trim().parse::<i32>().ok());
        let is_set = |key: &str| number(key).unwrap_or(0) != 0;
        Self {
            name: translated("name"),
            description: translated("desc"),
            kind: match number("type") {
                Some(1) => Kind::Game,
                Some(2) => Kind::Tool,
                Some(3) => Kind::Script,
                Some(4) => Kind::Lua,
                _ => Kind::Disabled,
            },
            integration: match number("integration") {
                Some(1) => Integration::Main,
                Some(2) => Integration::Multimedia,
                Some(3) => Integration::Settings,
                Some(4) => Integration::Service,
                Some(5) => Integration::Information,
                Some(6) => Integration::Software,
                Some(7) => Integration::Power,
                Some(8) => Integration::Network,
                _ => Integration::List,
            },
            index: number("index"),
            key: match find("key") {
                Some("red") => Some(Key::Red),
                Some("green") => Some(Key::Green),
                Some("yellow") => Some(Key::Yellow),
                Some("blue") => Some(Key::Blue),
                _ => None,
            },
            data: find("data").unwrap_or_default().to_owned(),
            icon: find("hinticon").unwrap_or_default().to_owned(),
            covers: find("covers").unwrap_or_default().to_owned(),
            cover: find("cover").unwrap_or_default().to_owned(),
            shell_window: is_set("shellwindow"),
            terminal: is_set("terminal"),
            fullscreen: is_set("fullscreen"),
            hide: is_set("hide"),
            after: match find("menu_return") {
                Some("exit") => After::Above,
                Some("exit_all") => After::Live,
                _ => After::Menu,
            },
            foreign: is_set("needenigma"),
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
        assert_eq!((d.kind, d.integration, d.hide), (Kind::Lua, Integration::Settings, true));
        assert_eq!(Description::parse(CFG, "slovak").name, "Tool");
    }

    #[test]
    fn empty_file_is_disabled() {
        let d = Description::parse("", "english");
        assert_eq!((d.kind, d.integration, d.hide), (Kind::Disabled, Integration::List, false));
    }

    #[test]
    fn unknown_menu_is_the_list_and_only_twenty_lines_count() {
        let d = Description::parse("integration=9\nkey=pink\nindex=-3\nmenu_return=exit_all\nfullscreen=1", "english");
        assert_eq!((d.integration, d.key, d.index), (Integration::List, None, Some(-3)));
        assert_eq!((d.after, d.fullscreen), (After::Live, true));
        assert!(!Description::parse(&("\n".repeat(20) + "hide=1"), "english").hide);
    }
}
