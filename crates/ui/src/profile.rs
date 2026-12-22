//! Which key of an input device means what, from a text file:
//!
//! ```text
//! has_colours = yes
//! KEY_OK = confirm
//! hold KEY_OK = context
//! KEY_RED = command red
//! ```

use crate::{Action, keys};
use std::collections::HashMap;
use std::io;
use std::path::Path;

/// A key, pressed or held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Press {
    pub code: u16,
    pub held: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub has_colours: bool,
    pub has_digits: bool,
    /// The device tells how long a key is down.
    pub can_hold: bool,
    pub has_back: bool,
    actions: HashMap<Press, Action>,
}

impl Profile {
    pub const INFRARED: &str = include_str!("../profiles/infrared.profile");
    pub const DPAD: &str = include_str!("../profiles/dpad.profile");
    pub const KEYBOARD: &str = include_str!("../profiles/keyboard.profile");

    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::parse(&std::fs::read_to_string(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// The first mistake is reported with its line.
    pub fn parse(file: &str) -> Result<Self, String> {
        let mut p = Self::default();
        for (n, line) in file.lines().enumerate() {
            p.line(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        }
        Ok(p)
    }

    fn line(&mut self, line: &str) -> Result<(), String> {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return Ok(());
        }
        let (name, value) = line.split_once('=').ok_or("no `=`")?;
        let (name, value) = (name.trim(), value.trim());
        let flag = match name {
            "has_colours" => &mut self.has_colours,
            "has_digits" => &mut self.has_digits,
            "can_hold" => &mut self.can_hold,
            "has_back" => &mut self.has_back,
            _ => return self.key(name, value),
        };
        *flag = match value {
            "yes" => true,
            "no" => false,
            _ => return Err(format!("`{value}` is neither yes nor no")),
        };
        Ok(())
    }

    fn key(&mut self, name: &str, action: &str) -> Result<(), String> {
        let held = name.strip_prefix("hold ");
        let name = held.unwrap_or(name).trim();
        let code = keys::code(name).ok_or_else(|| format!("unknown key `{name}`"))?;
        let held = held.is_some();
        match self.actions.insert(Press { code, held }, action.parse()?) {
            Some(_) => Err(format!("`{name}` given twice")),
            None => Ok(()),
        }
    }

    /// What a key means, `None` for one the profile does not name.
    pub fn action(&self, code: u16, held: bool) -> Option<Action> {
        let press = Press { code, held };
        self.actions.get(&press).filter(|_| !held || self.can_hold).cloned()
    }

    /// Holding the key means something of its own, so the short press can only
    /// be told when the key is let go.
    pub fn waits_for_release(&self, code: u16) -> bool {
        self.can_hold && self.actions.contains_key(&Press { code, held: true })
    }

    /// The key that brings an action, a short press before a held one.
    pub fn key_for(&self, action: &Action) -> Option<Press> {
        let of = self.actions.iter().filter(|(_, a)| *a == action);
        of.map(|(&p, _)| p).filter(|p| !p.held || self.can_hold).min_by_key(|p| (p.held, p.code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> u16 {
        keys::code(name).unwrap()
    }

    #[test]
    fn examples() {
        let ir = Profile::parse(Profile::INFRARED).unwrap();
        assert!(ir.has_colours && ir.has_digits && ir.has_back);
        assert_eq!(ir.action(key("KEY_5"), false), Some(Action::Digit(5)));
        let red = Action::Command("red".into());
        assert_eq!(ir.action(key("KEY_RED"), false), Some(red));

        let dpad = Profile::parse(Profile::DPAD).unwrap();
        assert!(!dpad.has_colours && !dpad.has_digits && dpad.can_hold);
        assert_eq!(dpad.action(key("KEY_OK"), true), Some(Action::Context));
        assert!(dpad.waits_for_release(key("KEY_OK")));
        assert!(!dpad.waits_for_release(key("KEY_UP")));
        assert_eq!(dpad.action(key("KEY_RED"), false), None);

        let kb = Profile::parse(Profile::KEYBOARD).unwrap();
        assert_eq!(kb.action(key("KEY_ESC"), false), Some(Action::Back));
        assert_eq!(kb.action(key("KEY_Q"), false), Some(Action::Text('q')));

        // every device has to reach these
        for p in [ir, dpad, kb] {
            for a in [Action::Up, Action::Confirm, Action::Back, Action::Context, Action::MainMenu] {
                assert!(p.key_for(&a).is_some(), "{a}");
            }
        }
    }

    #[test]
    fn holding_needs_the_capability() {
        let p = Profile::parse("KEY_OK = confirm\nhold KEY_OK = context").unwrap();
        assert_eq!(p.action(key("KEY_OK"), true), None);
        assert_eq!(p.key_for(&Action::Context), None);
        assert!(!p.waits_for_release(key("KEY_OK")));
    }

    #[test]
    fn unknown_keys_and_numbers() {
        let p = Profile::parse("# comment\n\n464 = info").unwrap();
        assert_eq!(p.action(464, false), Some(Action::Info));
        assert_eq!(p.action(9999, false), None);
    }

    #[test]
    fn mistakes_name_their_line() {
        for (file, line) in [
            ("KEY_UP = up\nKEY_NOPE = up", 2),
            ("KEY_UP", 1),
            ("KEY_UP = upp", 1),
            ("can_hold = maybe", 1),
            ("KEY_UP = up\n\nKEY_UP = down", 3),
        ] {
            let e = Profile::parse(file).unwrap_err();
            assert!(e.starts_with(&format!("line {line}:")), "{e}");
        }
    }
}
