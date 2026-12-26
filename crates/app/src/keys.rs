//! From key events to actions: short and held presses.

use nn_config::{Settings, table};
use nn_hal::{KeyEvent, KeyState};
use nn_ui::{Action, Press, Profile};
use std::time::{Duration, Instant};

/// How long a key is held until it counts as held, and how it repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub hold: Duration,
    /// Until the first repeat.
    pub first: Duration,
    /// Between two of them.
    pub next: Duration,
}

/// The old program said 499 for off.
pub fn import_hold(settings: &mut Settings) {
    let old = settings.file().get("longkeypress_duration").and_then(|old| old.trim().parse().ok());
    let into = table::KEY_HOLD_DURATION.info();
    if let Some(old) = old.filter(|_| !settings.file().contains(into.key)) {
        settings.set_number(into, if old > 499 { old } else { 0 });
    }
}

impl Times {
    pub fn of(settings: &Settings) -> Self {
        let time = |setting| Duration::from_millis(u64::try_from(settings.get(setting)).unwrap_or(0));
        let hold = time(table::KEY_HOLD_DURATION);
        Self {
            // off, but some keys may be held all the same
            hold: if hold.is_zero() { Duration::from_millis(500) } else { hold },
            first: time(table::REPEAT_BLOCKER),
            next: time(table::REPEAT_GENERICBLOCKER),
        }
    }
}

#[derive(Default)]
pub struct Keys {
    /// A key whose held press means something else: what it does shows when it is released or held.
    waiting: Option<(u16, Instant)>,
    /// The key that is down has done what it does.
    done: Option<u16>,
    /// The earliest time for the next repeat of the key that is down.
    repeat: Option<(u16, Instant)>,
}

impl Keys {
    pub fn action(&mut self, event: KeyEvent, now: Instant, profile: &Profile, times: Times) -> Option<Action> {
        let press = self.press(event, now, profile.waits_for_release(event.code), times)?;
        profile.action(press.code, press.held)
    }

    /// Whichever key it is, short or held. `waits`: it is only known when the key goes up.
    pub fn press(&mut self, event: KeyEvent, now: Instant, waits: bool, times: Times) -> Option<Press> {
        let KeyEvent { code, state } = event;
        let press = |held| Some(Press { code, held });
        if self.done == Some(code) {
            match state {
                KeyState::Repeat => return None,
                _ => self.done = None,
            }
            if state == KeyState::Up {
                return None;
            }
        }
        if !waits {
            return match state {
                KeyState::Up => None,
                KeyState::Down => {
                    self.repeat = Some((code, now + times.first));
                    press(false)
                }
                KeyState::Repeat => {
                    if self.repeat.is_some_and(|(down, at)| down == code && now < at) {
                        return None;
                    }
                    self.repeat = Some((code, now + times.next));
                    press(false)
                }
            };
        }
        match (state, self.waiting) {
            (KeyState::Down, None) => {
                self.waiting = Some((code, now));
                None
            }
            (KeyState::Down | KeyState::Repeat, Some((held, since))) if held == code => {
                // some devices repeat the press itself, so this one counts as a repeat, too
                (now - since >= times.hold).then(|| self.waiting.take()).flatten()?;
                self.done = Some(code);
                press(true)
            }
            (KeyState::Down, Some(_)) => {
                self.waiting = Some((code, now));
                None
            }
            (KeyState::Up, Some((held, _))) if held == code => {
                self.waiting = None;
                press(false)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: Times =
        Times { hold: Duration::from_millis(500), first: Duration::from_millis(450), next: Duration::from_millis(100) };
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
            self.keys.action(KeyEvent { code, state }, self.start + Duration::from_millis(ms), &self.profile, TIMES)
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
    fn arrows_repeat_after_a_while() {
        let mut b = Bench::new();
        assert_eq!(b.at(0, UP, KeyState::Down), Some(Action::Up));
        assert_eq!(b.at(300, UP, KeyState::Repeat), None);
        assert_eq!(b.at(460, UP, KeyState::Repeat), Some(Action::Up));
        assert_eq!(b.at(500, UP, KeyState::Repeat), None);
        assert_eq!(b.at(570, UP, KeyState::Repeat), Some(Action::Up));
        assert_eq!(b.at(580, UP, KeyState::Up), None);
        assert_eq!(b.at(590, UP, KeyState::Down), Some(Action::Up));
    }

    /// While a key is chosen, all of them may be held; what comes after that means nothing.
    #[test]
    fn a_key_that_was_held_is_done() {
        let mut b = Bench::new();
        let at = |ms| b.start + Duration::from_millis(ms);
        let event = |state| KeyEvent { code: UP, state };
        let times = [at(0), at(600), at(700), at(800)];
        assert_eq!(b.keys.press(event(KeyState::Down), times[0], true, TIMES), None);
        let held = Some(Press { code: UP, held: true });
        assert_eq!(b.keys.press(event(KeyState::Repeat), times[1], true, TIMES), held);
        assert_eq!(b.keys.press(event(KeyState::Repeat), times[2], false, TIMES), None);
        assert_eq!(b.keys.press(event(KeyState::Up), times[3], false, TIMES), None);
        assert_eq!(b.at(900, UP, KeyState::Down), Some(Action::Up));
    }

    #[test]
    fn nothing_waits_with_holding_off() {
        let mut b = Bench::new();
        b.profile.can_hold = false;
        assert_eq!(b.at(0, OK, KeyState::Down), Some(Action::Confirm));
        assert_eq!(b.at(100, OK, KeyState::Up), None);
    }

    #[test]
    fn the_old_hold_time() {
        for (old, new) in [("499", 0), ("800", 800)] {
            let mut settings = Settings::load(std::path::Path::new("/nonexistent")).unwrap();
            settings.set_raw("longkeypress_duration", old);
            import_hold(&mut settings);
            assert_eq!(settings.get(table::KEY_HOLD_DURATION), new);
            // only once
            settings.set(table::KEY_HOLD_DURATION, 499);
            import_hold(&mut settings);
            assert_eq!(settings.get(table::KEY_HOLD_DURATION), 499);
        }
    }

    #[test]
    fn unknown_keys_do_nothing() {
        let mut b = Bench::new();
        assert_eq!(b.at(0, 700, KeyState::Down), None);
    }
}
