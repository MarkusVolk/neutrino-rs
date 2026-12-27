//! When the box goes to standby or off by itself. The times are seconds of a clock that nobody sets.

/// How often a shutdown is tried again while something is in its way.
const RETRY: i64 = 60;

/// From the settings and the box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerRules {
    /// The box can switch itself off.
    pub can_shutdown: bool,
    /// `shutdown_real`: the sleep timer and inactivity switch it off, otherwise it goes to standby.
    pub real_shutdown: bool,
    /// `shutdown_block_while_recording`: not off while a recording runs or is planned.
    pub wait_for_recordings: bool,
    /// `shutdown_count`: off after this many minutes in standby, 0 for never.
    pub standby_minutes: i64,
    /// `shutdown_min`: the same without a key.
    pub idle_minutes: i64,
}

/// What the box does at the moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub standby: bool,
    /// Without timeshift.
    pub recording: bool,
    /// `Timers::is_recording_ahead`.
    pub recording_ahead: bool,
    pub scanning: bool,
    /// Somebody watches over the network.
    pub streaming: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Standby,
    ShutDown,
    /// A recording runs: ask whether to end it, No is the default.
    AskAboutRecording,
    /// Offer for 30 s to skip the sleep timer, yes calls `skip_sleep`.
    AskToSkipSleep,
    /// The same for a shutdown timer and `skip_shutdown`.
    AskToSkipShutdown,
    /// No key for a long time: the script for that runs, and unless in standby a message can be cancelled for 60 s;
    /// if it is not, `idle_confirmed` follows.
    Idle {
        ask: bool,
    },
}

/// The decisions about switching off, and what they have to remember.
#[derive(Debug)]
pub struct Power {
    pub rules: PowerRules,
    skip_sleep: bool,
    skip_shutdown: bool,
    /// In standby instead of off, until nothing is in the way any more: the next look.
    deferred: Option<i64>,
    /// In standby without a recording: when to go off.
    standby_since: Option<i64>,
    tried: Option<i64>,
    last_key: i64,
    idle_told: bool,
}

impl Power {
    pub fn new(rules: PowerRules, now: i64) -> Self {
        Self {
            rules,
            skip_sleep: false,
            skip_shutdown: false,
            deferred: None,
            standby_since: None,
            tried: None,
            last_key: now,
            idle_told: false,
        }
    }

    pub fn key(&mut self, now: i64) {
        self.last_key = now;
        self.idle_told = false;
    }

    pub fn sleep_announced(&mut self, status: &Status) -> Step {
        self.skip_sleep = false;
        if status.standby { Step::Nothing } else { Step::AskToSkipSleep }
    }

    pub fn skip_sleep(&mut self) {
        self.skip_sleep = true;
    }

    /// The sleep timer fired.
    pub fn sleep(&mut self, now: i64, status: &Status) -> Step {
        if std::mem::take(&mut self.skip_sleep) { Step::Nothing } else { self.idle_confirmed(now, status) }
    }

    pub fn idle_confirmed(&mut self, now: i64, status: &Status) -> Step {
        if self.rules.real_shutdown {
            self.shutdown(now, status)
        } else if status.standby {
            Step::Nothing
        } else {
            Step::Standby
        }
    }

    /// In standby nobody sees the question.
    pub fn shutdown_announced(&mut self, status: &Status) -> Step {
        self.skip_shutdown = false;
        if status.standby { Step::Nothing } else { Step::AskToSkipShutdown }
    }

    pub fn skip_shutdown(&mut self) {
        self.skip_shutdown = true;
    }

    /// The shutdown timer fired.
    pub fn shutdown_due(&mut self, now: i64, status: &Status) -> Step {
        if std::mem::take(&mut self.skip_shutdown) { Step::Nothing } else { self.shutdown(now, status) }
    }

    /// A shutdown is wanted: by a timer, the sleep timer or a key.
    pub fn shutdown(&mut self, now: i64, status: &Status) -> Step {
        if status.streaming {
            return Step::Nothing;
        }
        let blocked = status.recording || status.recording_ahead;
        if self.rules.can_shutdown && self.rules.wait_for_recordings && blocked {
            self.deferred.get_or_insert(now + RETRY);
            return if status.standby { Step::Nothing } else { Step::Standby };
        }
        if status.recording { Step::AskAboutRecording } else { Step::ShutDown }
    }

    /// Whoever takes the box out of standby wants it on.
    pub fn left_standby(&mut self) {
        self.deferred = None;
    }

    /// To be called at `next` and whenever the status changes.
    pub fn tick(&mut self, now: i64, status: &Status) -> Step {
        if self.deferred.is_some() {
            let busy = status.recording || status.recording_ahead || status.scanning || status.streaming;
            if status.standby && !busy {
                self.deferred = None;
                return Step::ShutDown;
            }
            self.deferred = Some(now + RETRY);
        }

        if status.standby && !status.recording {
            self.standby_since.get_or_insert(now);
        } else {
            (self.standby_since, self.tried) = (None, None);
        }
        if self.standby_due().is_some_and(|due| due <= now) {
            self.tried = Some(now);
            let step = self.shutdown(now, status);
            if step != Step::Nothing {
                return step;
            }
        }

        if self.idle_due(status).is_some_and(|due| due <= now) {
            self.idle_told = true;
            return Step::Idle { ask: !status.standby };
        }
        Step::Nothing
    }

    /// When to call `tick` again; None: when something changes.
    pub fn next(&self, status: &Status) -> Option<i64> {
        [self.deferred, self.standby_due(), self.idle_due(status)].into_iter().flatten().min()
    }

    fn standby_due(&self) -> Option<i64> {
        let since = self.standby_since.filter(|_| self.rules.standby_minutes > 0)?;
        Some(self.tried.map_or(since + self.rules.standby_minutes * 60, |tried| tried + RETRY))
    }

    fn idle_due(&self, status: &Status) -> Option<i64> {
        let waits = self.rules.idle_minutes > 0 && !self.idle_told && !status.recording;
        waits.then_some(self.last_key + self.rules.idle_minutes * 60)
    }
}

/// At the start: the hardware says that its clock woke the box, and the settings kept what for.
pub fn woken_for_recording(woken_by_clock: bool, kept: bool) -> bool {
    woken_by_clock && kept
}

/// The television stays off, too, when the box was woken for a recording.
pub fn start_in_standby(always: bool, woken_for_recording: bool, asked_for_once: bool) -> bool {
    always || woken_for_recording || asked_for_once
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Status =
        Status { standby: false, recording: false, recording_ahead: false, scanning: false, streaming: false };
    const STANDBY: Status = Status { standby: true, ..ON };
    const RULES: PowerRules = PowerRules {
        can_shutdown: true,
        real_shutdown: true,
        wait_for_recordings: false,
        standby_minutes: 0,
        idle_minutes: 0,
    };

    /// PWR-08
    #[test]
    fn off_after_some_time_in_standby() {
        let mut power = Power::new(PowerRules { standby_minutes: 10, ..RULES }, 0);
        assert_eq!((power.tick(0, &ON), power.next(&ON)), (Step::Nothing, None));
        assert_eq!((power.tick(100, &STANDBY), power.next(&STANDBY)), (Step::Nothing, Some(700)));
        // a recording starts the count again
        let recording = Status { recording: true, ..STANDBY };
        assert_eq!((power.tick(600, &recording), power.next(&recording)), (Step::Nothing, None));
        assert_eq!((power.tick(1000, &STANDBY), power.tick(1599, &STANDBY)), (Step::Nothing, Step::Nothing));
        // PWR-10: a stream holds it up, and it is tried again
        let streaming = Status { streaming: true, ..STANDBY };
        assert_eq!((power.tick(1600, &streaming), power.next(&streaming)), (Step::Nothing, Some(1660)));
        assert_eq!(power.tick(1660, &STANDBY), Step::ShutDown);
        let mut never = Power::new(RULES, 0);
        assert_eq!((never.tick(1 << 40, &STANDBY), never.next(&STANDBY)), (Step::Nothing, None));
    }

    /// PWR-09, TMSG-14
    #[test]
    fn idle() {
        let mut power = Power::new(PowerRules { idle_minutes: 10, ..RULES }, 0);
        power.key(100);
        assert_eq!((power.tick(699, &ON), power.next(&ON)), (Step::Nothing, Some(700)));
        let recording = Status { recording: true, ..ON };
        assert_eq!((power.tick(700, &recording), power.next(&recording)), (Step::Nothing, None));
        assert_eq!(power.tick(800, &ON), Step::Idle { ask: true });
        assert_eq!((power.tick(9000, &ON), power.next(&ON)), (Step::Nothing, None));
        power.key(9000);
        assert_eq!(power.tick(9600, &STANDBY), Step::Idle { ask: false });
        assert_eq!(power.idle_confirmed(9660, &ON), Step::ShutDown);
        power.rules.real_shutdown = false;
        assert_eq!(power.idle_confirmed(9660, &ON), Step::Standby);
    }

    /// TMSG-12, TMSG-13, TMSG-15
    #[test]
    fn questions_before() {
        let mut power = Power::new(RULES, 0);
        assert_eq!((power.sleep_announced(&ON), power.sleep(60, &ON)), (Step::AskToSkipSleep, Step::ShutDown));
        power.skip_sleep();
        assert_eq!((power.sleep(60, &ON), power.sleep(60, &ON)), (Step::Nothing, Step::ShutDown));
        assert_eq!(
            (power.shutdown_announced(&ON), power.shutdown_due(60, &ON)),
            (Step::AskToSkipShutdown, Step::ShutDown)
        );
        power.skip_shutdown();
        assert_eq!((power.shutdown_due(60, &ON), power.shutdown_due(60, &ON)), (Step::Nothing, Step::ShutDown));
        // only the timer is skipped, not the key of the viewer
        power.skip_shutdown();
        assert_eq!(power.shutdown(30, &ON), Step::ShutDown);
        assert_eq!(power.sleep_announced(&STANDBY), Step::Nothing);
        assert_eq!(power.shutdown_announced(&STANDBY), Step::Nothing);
        power.rules.real_shutdown = false;
        assert_eq!((power.sleep(60, &ON), power.sleep(60, &STANDBY)), (Step::Standby, Step::Nothing));
    }

    /// PWR-12, PWR-13
    #[test]
    fn waiting_for_recordings() {
        let ahead = Status { recording_ahead: true, ..STANDBY };
        let mut power = Power::new(PowerRules { wait_for_recordings: true, ..RULES }, 0);
        assert_eq!(power.shutdown(0, &Status { recording: true, ..ON }), Step::Standby);
        assert_eq!((power.tick(1, &ahead), power.next(&ahead)), (Step::Nothing, Some(61)));
        assert_eq!(power.shutdown(2, &ahead), Step::Nothing);
        for busy in [Status { scanning: true, ..STANDBY }, Status { streaming: true, ..STANDBY }] {
            assert_eq!(power.tick(61, &busy), Step::Nothing);
        }
        assert_eq!((power.tick(121, &STANDBY), power.tick(181, &STANDBY)), (Step::ShutDown, Step::Nothing));

        assert_eq!(power.shutdown(200, &ahead), Step::Nothing);
        power.left_standby();
        assert_eq!(power.tick(300, &STANDBY), Step::Nothing);
        // a box that cannot switch itself off only ends the program
        power.rules.can_shutdown = false;
        assert_eq!(power.shutdown(300, &ahead), Step::ShutDown);
    }

    /// PWR-14
    #[test]
    fn during_a_recording() {
        let recording = Status { recording: true, ..ON };
        assert_eq!(Power::new(RULES, 0).shutdown(0, &recording), Step::AskAboutRecording);
    }

    /// PWR-21, PWR-23
    #[test]
    fn start() {
        assert!(woken_for_recording(true, true) && !woken_for_recording(true, false));
        assert!(!woken_for_recording(false, true));
        assert!(start_in_standby(false, true, false) && !start_in_standby(false, false, false));
    }
}
