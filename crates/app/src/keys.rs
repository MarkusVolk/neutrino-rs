//! From key events to actions: short and held presses.

use nn_hal::{KeyEvent, KeyState};
use nn_ui::{Action, Profile};
use std::time::{Duration, Instant};

pub const HOLD: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Keys {
    /// A key whose held press means something else: what it does shows when it is released or held.
    waiting: Option<(u16, Instant)>,
}

impl Keys {
    pub fn action(&mut self, event: KeyEvent, now: Instant, profile: &Profile) -> Option<Action> {
        let KeyEvent { code, state } = event;
        if !profile.waits_for_release(code) {
            return (state != KeyState::Up).then(|| profile.action(code, false)).flatten();
        }
        match (state, self.waiting) {
            (KeyState::Down, None) => {
                self.waiting = Some((code, now));
                None
            }
            (KeyState::Down | KeyState::Repeat, Some((held, since))) if held == code => {
                // some devices repeat the press itself, so this one counts as a repeat, too
                (now - since >= HOLD).then(|| self.waiting.take()).flatten()?;
                profile.action(code, true)
            }
            (KeyState::Down, Some(_)) => {
                self.waiting = Some((code, now));
                None
            }
            (KeyState::Up, Some((held, _))) if held == code => {
                self.waiting = None;
                profile.action(code, false)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: u16 = 352;
    const UP: u16 = 103;

    struct Bench {
        keys: Keys,
        profile: Profile,
        start: Instant,
    }

    impl Bench {
        fn new() -> Self {
            Self { keys: Keys::default(), profile: Profile::parse(Profile::INFRARED).unwrap(), start: Instant::now() }
        }

        fn at(&mut self, ms: u64, code: u16, state: KeyState) -> Option<Action> {
            self.keys.action(KeyEvent { code, state }, self.start + Duration::from_millis(ms), &self.profile)
        }
    }

    #[test]
    fn short_press_acts_on_release() {
        let mut b = Bench::new();
        assert_eq!(b.at(0, OK, KeyState::Down), None);
        assert_eq!(b.at(100, OK, KeyState::Up), Some(Action::Confirm));
    }

    #[test]
    fn held_press_acts_once() {
        let mut b = Bench::new();
        b.at(0, OK, KeyState::Down);
        assert_eq!(b.at(300, OK, KeyState::Repeat), None);
        assert_eq!(b.at(520, OK, KeyState::Repeat), Some(Action::Context));
        assert_eq!(b.at(600, OK, KeyState::Repeat), None);
        assert_eq!(b.at(700, OK, KeyState::Up), None);
        b.at(1000, OK, KeyState::Down);
        assert_eq!(b.at(1050, OK, KeyState::Up), Some(Action::Confirm));
    }

    #[test]
    fn repeated_presses_count_as_held() {
        let mut b = Bench::new();
        b.at(0, OK, KeyState::Down);
        assert_eq!(b.at(250, OK, KeyState::Down), None);
        assert_eq!(b.at(510, OK, KeyState::Down), Some(Action::Context));
    }

    #[test]
    fn arrows_repeat_without_delay() {
        let mut b = Bench::new();
        assert_eq!(b.at(0, UP, KeyState::Down), Some(Action::Up));
        assert_eq!(b.at(50, UP, KeyState::Repeat), Some(Action::Up));
        assert_eq!(b.at(60, UP, KeyState::Up), None);
    }

    #[test]
    fn unknown_keys_do_nothing() {
        let mut b = Bench::new();
        assert_eq!(b.at(0, 700, KeyState::Down), None);
    }
}
