//! What the viewer wants, whatever key it came from.

use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    /// The options of what is selected.
    Context,
    MainMenu,
    Info,
    PageUp,
    PageDown,
    ChannelUp,
    ChannelDown,
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    Stop,
    /// Into standby and out of it.
    Standby,
    /// The ways to switch off.
    PowerMenu,
    SeekForward,
    SeekBack,
    Text(char),
    Digit(u8),
    /// A command by its name, or by its colour (`red`) for the coloured keys.
    Command(String),
}

/// The coloured keys of a remote control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Colour {
    Red,
    Green,
    Yellow,
    Blue,
}

impl Colour {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Green => "green",
            Self::Yellow => "yellow",
            Self::Blue => "blue",
        }
    }
}

const NAMES: &[(&str, Action)] = &[
    ("up", Action::Up),
    ("down", Action::Down),
    ("left", Action::Left),
    ("right", Action::Right),
    ("confirm", Action::Confirm),
    ("back", Action::Back),
    ("context", Action::Context),
    ("main-menu", Action::MainMenu),
    ("info", Action::Info),
    ("page-up", Action::PageUp),
    ("page-down", Action::PageDown),
    ("channel-up", Action::ChannelUp),
    ("channel-down", Action::ChannelDown),
    ("volume-up", Action::VolumeUp),
    ("volume-down", Action::VolumeDown),
    ("mute", Action::Mute),
    ("play-pause", Action::PlayPause),
    ("stop", Action::Stop),
    ("standby", Action::Standby),
    ("power-menu", Action::PowerMenu),
    ("seek-forward", Action::SeekForward),
    ("seek-back", Action::SeekBack),
];

impl FromStr for Action {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if let Some((_, a)) = NAMES.iter().find(|(n, _)| *n == s) {
            return Ok(a.clone());
        }
        let (kind, value) = s.split_once(' ').unwrap_or((s, ""));
        let value = value.trim();
        let mut chars = value.chars();
        match (kind, chars.next(), chars.next()) {
            ("digit", Some(d @ '0'..='9'), None) => Ok(Self::Digit(d as u8 - b'0')),
            ("text", Some(c), None) => Ok(Self::Text(c)),
            ("text", ..) if value == "space" => Ok(Self::Text(' ')),
            ("command", Some(_), _) if !value.contains(' ') => Ok(Self::Command(value.into())),
            _ => Err(format!("unknown action `{s}`")),
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Digit(d) => write!(f, "digit {d}"),
            Self::Text(' ') => f.write_str("text space"),
            Self::Text(c) => write!(f, "text {c}"),
            Self::Command(n) => write!(f, "command {n}"),
            plain => {
                let name = NAMES.iter().find(|(_, a)| a == plain);
                f.write_str(name.map_or("", |(n, _)| n))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_there_and_back() {
        let mut all: Vec<Action> = NAMES.iter().map(|(_, a)| a.clone()).collect();
        all.extend([Action::Digit(7), Action::Text('ä'), Action::Text(' '), Action::Command("epg".into())]);
        for a in all {
            assert_eq!(a.to_string().parse(), Ok(a));
        }
    }

    #[test]
    fn rejects() {
        for s in ["", "jump", "digit", "digit 12", "digit x", "text ab", "command", "up up"] {
            assert!(s.parse::<Action>().is_err(), "{s}");
        }
    }
}
