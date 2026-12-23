//! The lock of the remote control, against children and cats. Clients of the web server are not locked out.

use super::*;

/// How long a key shows that it is locked.
const SHOWN: Duration = Duration::from_secs(2);
/// Between the two keys that unlock.
const BETWEEN: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Lock {
    is_on: bool,
    /// The first of the two keys came.
    begun: Option<Instant>,
    /// The note is on the screen.
    until: Option<Instant>,
}

impl State {
    pub fn is_locked(&self) -> bool {
        self.lock.is_on
    }

    pub fn set_locked(&mut self, on: bool) -> Vec<Effect> {
        if std::mem::replace(&mut self.lock, Lock { is_on: on, ..Lock::default() }).is_on == on {
            return Vec::new();
        }
        self.say_lock(if on { "rclock.locked" } else { "rclock.unlockmsg" })
    }

    fn say_lock(&mut self, key: &str) -> Vec<Effect> {
        let screen = self.dialog(self.text("rclock.title"), self.text(key), Vec::new(), 0);
        self.note(screen, SHOWN)
    }

    pub(super) fn ask_for_lock(&mut self) -> Vec<Effect> {
        let text = self.text("lock.question").to_owned();
        self.ask(&text, true, Order::Lock(true))
    }

    /// For the front of the box.
    pub(super) fn locked_line(&self) -> Option<String> {
        let shows = self.lock.until.is_some_and(|until| until > Instant::now());
        (shows && self.settings.get(table::LCD_NOTIFY_RCLOCK)).then(|| self.text("rclock.locked").to_owned())
    }

    /// What comes from the remote control itself.
    pub fn act_by_remote(&mut self, action: Action) -> Vec<Effect> {
        if !self.lock.is_on {
            return self.act(action);
        }
        let now = Instant::now();
        let begun = self.lock.begun.take().is_some_and(|begun| now - begun < BETWEEN);
        match action {
            Action::Confirm if begun => return self.set_locked(false),
            Action::MainMenu => self.lock.begun = Some(now),
            _ => {}
        }
        if self.lock.until.is_some_and(|until| until > now) {
            return Vec::new();
        }
        self.lock.until = Some(now + SHOWN);
        self.say_lock("rclock.locked")
    }
}
