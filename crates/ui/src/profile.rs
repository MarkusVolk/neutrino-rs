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
use std::fmt;
use std::io;
use std::path::Path;

/// A key, pressed or held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Press {
    pub code: u16,
    pub held: bool,
}

impl Press {
    fn parse(text: &str) -> Result<Self, String> {
        let held = text.strip_prefix("hold ");
        let name = held.unwrap_or(text).trim();
        let code = keys::code(name).ok_or_else(|| format!("unknown key `{name}`"))?;
        Ok(Self { code, held: held.is_some() })
    }
}

impl fmt::Display for Press {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", if self.held { "hold " } else { "" }, keys::name(self.code))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub has_colours: bool,
    pub has_digits: bool,
    /// The device tells how long a key is down, and the viewer wants it to count.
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
        match self.actions.insert(Press::parse(name)?, action.parse()?) {
            Some(_) => Err(format!("`{name}` given twice")),
            None => Ok(()),
        }
    }

    /// Lines that count more than what is there already; `none` takes the meaning away. What cannot be read is told
    /// and left out.
    pub fn change(&mut self, file: &str) -> Vec<String> {
        let mut faults = Vec::new();
        for (n, line) in file.lines().map(str::trim).enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let changed = line.split_once('=').ok_or("no `=`".to_owned()).and_then(|(name, action)| {
                let press = Press::parse(name.trim())?;
                let action = action.trim();
                self.set(press, if action == "none" { None } else { Some(action.parse()?) });
                Ok(())
            });
            if let Err(e) = changed {
                faults.push(format!("line {}: {e}", n + 1));
            }
        }
        faults
    }

    pub fn set(&mut self, press: Press, action: Option<Action>) {
        match action {
            Some(action) => self.actions.insert(press, action),
            None => self.actions.remove(&press),
        };
    }

    /// What makes this one out of the other, as `change` reads it.
    pub fn changes_from(&self, other: &Self) -> String {
        let mut presses: Vec<&Press> = self.actions.keys().chain(other.actions.keys()).collect();
        presses.sort_unstable();
        presses.dedup();
        let changed = presses.into_iter().filter(|press| self.actions.get(press) != other.actions.get(press));
        let line = |press: &Press| match self.actions.get(press) {
            Some(action) => format!("{press} = {action}\n"),
            None => format!("{press} = none\n"),
        };
        changed.map(line).collect()
    }

    /// All keys that bring an action.
    pub fn keys_for(&self, action: &Action) -> Vec<Press> {
        let mut keys: Vec<Press> = self.actions.iter().filter(|(_, a)| *a == action).map(|(&p, _)| p).collect();
        keys.sort_unstable_by_key(|press| (press.held, press.code));
        keys
    }

    /// What a key means, `None` for one the profile does not name.
    pub fn action(&self, code: u16, held: bool) -> Option<Action> {
        let press = Press { code, held };
        self.actions.get(&press).filter(|action| !held || self.may_hold(action)).cloned()
    }

    /// Holding the key means something of its own, so the short press can only
    /// be told when the key is let go.
    pub fn waits_for_release(&self, code: u16) -> bool {
        self.action(code, true).is_some()
    }

    /// The speech is for those who may not find the setting.
    fn may_hold(&self, action: &Action) -> bool {
        self.can_hold || *action == Action::Command("speech".into())
    }

    /// Without a key of its own for the options, the menu key has them.
    pub fn menu_has_options(&self) -> bool {
        self.key_for(&Action::Context).is_none()
    }

    /// The key that brings an action, a short press before a held one.
    pub fn key_for(&self, action: &Action) -> Option<Press> {
        let of = self.actions.iter().filter(|(_, a)| *a == action);
        of.map(|(&p, _)| p).filter(|p| !p.held || self.may_hold(action)).min_by_key(|p| (p.held, p.code))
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

    #[test]
    fn changed_keys() {
        let base = Profile::parse(Profile::INFRARED).unwrap();
        let mut own = base.clone();
        let faults =
            own.change("# mine\nKEY_HELP = command epg\nKEY_EPG = none\nhold KEY_UP = page-up\nKEY_X\nKEY_OK = jump");
        assert_eq!(faults.len(), 2, "{faults:?}");
        assert_eq!(own.keys_for(&Action::Command("epg".into())), [Press { code: key("KEY_HELP"), held: false }]);
        let changes = own.changes_from(&base);
        assert_eq!(changes.lines().count(), 3, "{changes}");
        let mut again = base.clone();
        assert!(again.change(&changes).is_empty());
        assert_eq!(again, own);
        assert_eq!(base.changes_from(&base), "");
    }
}
