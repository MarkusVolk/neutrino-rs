//! Small decisions about recordings that need nothing but numbers.

use crate::Status;
use std::time::{Duration, SystemTime};

/// Broadcast recordings at the same time; those of web channels and the timeshift do not count.
pub const MAX_RECORDINGS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    /// Data was lost on the way from the tuner.
    Overflow,
    /// The drive does not keep up.
    Slow,
}

/// What to tell the viewer about the running recordings, each thing once.
#[derive(Clone, Debug, Default)]
pub struct Warnings {
    overflow: bool,
    slow: bool,
}

impl Warnings {
    /// With every new recording.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Asked every few seconds, but not in standby. `slow_wanted` is the setting recording_slow_warning.
    pub fn check<'a>(&mut self, all: impl IntoIterator<Item = &'a Status>, slow_wanted: bool) -> Option<Warning> {
        let (mut overflow, mut slow) = (false, false);
        for status in all {
            overflow |= status.lost > 0;
            slow |= status.slow > 0;
        }
        if overflow && !self.overflow {
            // that the drive is slow is no news then
            (self.overflow, self.slow) = (true, true);
            Some(Warning::Overflow)
        } else if (overflow || slow) && slow_wanted && !self.slow {
            self.slow = true;
            Some(Warning::Slow)
        } else {
            None
        }
    }
}

/// When a recording ends that the viewer started: with the running programme and the lag time of the timers, or after
/// the hours of the setting. `programme_end` is None where the guide knows nothing or the setting does not ask for it.
pub fn manual_end(now: SystemTime, hours: u32, programme_end: Option<SystemTime>, lag: Duration) -> SystemTime {
    match programme_end {
        Some(end) => end + lag,
        None => now + Duration::from_secs(u64::from(hours) * 3600),
    }
}

/// Tells when a recording stays scrambled: the key of a channel may take a while to come and may fail for a moment.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScrambleWatch(u8);

impl ScrambleWatch {
    const CHECKS: u8 = 3;
    const FIRST: Duration = Duration::from_secs(20);

    /// True once, at the third check in a row.
    pub fn check(&mut self, age: Duration, scrambled: bool) -> bool {
        if self.0 >= Self::CHECKS || age < Self::FIRST {
            return false;
        }
        self.0 = if scrambled { self.0 + 1 } else { 0 };
        self.0 == Self::CHECKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_warning_once() {
        let slow = Status { slow: 1, ..Default::default() };
        let lost = Status { lost: 1, ..Default::default() };
        let good = Status::default();
        let mut warnings = Warnings::default();
        assert_eq!(warnings.check([&good, &slow], false), None);
        assert_eq!(warnings.check([&good, &slow], true), Some(Warning::Slow));
        assert_eq!(warnings.check([&slow], true), None);
        assert_eq!(warnings.check([&slow, &lost], true), Some(Warning::Overflow));
        assert_eq!(warnings.check([&slow, &lost], true), None);
        warnings.reset();
        assert_eq!(warnings.check([&slow, &lost], false), Some(Warning::Overflow));
        assert_eq!(warnings.check([&slow], true), None);
    }

    #[test]
    fn end_of_a_manual_recording() {
        let (now, lag) = (SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000), Duration::from_secs(300));
        let end = now + Duration::from_secs(60);
        assert_eq!(manual_end(now, 4, Some(end), lag), end + lag);
        assert_eq!(manual_end(now, 4, None, lag), now + Duration::from_secs(4 * 3600));
    }

    #[test]
    fn scrambled_three_times_in_a_row() {
        let mut watch = ScrambleWatch::default();
        let mut check = |age, scrambled| watch.check(Duration::from_secs(age), scrambled);
        assert!(!check(15, true) && !check(20, true) && !check(25, true) && !check(30, false));
        assert!(!check(35, true) && !check(40, true) && check(45, true) && !check(50, true));
    }
}
