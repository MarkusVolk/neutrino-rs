//! What has to be done to the guide from time to time.

use std::time::Duration;

/// How often to ask.
pub const PERIOD: Duration = Duration::from_secs(5 * 60);
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// `Store::expire`.
    pub expire: bool,
    /// `Store::forget_sections`.
    pub forget: bool,
    /// Save the guide and read the saved one again, as far as the settings say so.
    pub save: bool,
    /// Read the XMLTV guides again.
    pub xmltv: bool,
}

/// Times are those of a clock that is never set, from any beginning.
#[derive(Clone, Debug)]
pub struct Upkeep {
    expired: Duration,
    forgotten: Duration,
    xmltv: Duration,
    passes: u32,
}

impl Upkeep {
    pub fn new(now: Duration) -> Self {
        Self { expired: now, forgotten: now, xmltv: now, passes: 0 }
    }

    /// The XMLTV guides are being read for another reason, such as a change of the settings.
    pub fn xmltv_read(&mut self, now: Duration) {
        self.xmltv = now;
    }

    /// In standby nothing comes in, so old programmes go every hour only, and it is saved every twelve hours.
    pub fn due(&mut self, now: Duration, standby: bool) -> Due {
        let mut due = Due::default();
        if now.saturating_sub(self.xmltv) >= HOUR {
            (self.xmltv, due.xmltv) = (now, true);
        }
        if now.saturating_sub(self.forgotten) >= DAY {
            (self.forgotten, due.forget) = (now, true);
        }
        if now.saturating_sub(self.expired) >= if standby { HOUR } else { PERIOD } {
            (self.expired, due.expire) = (now, true);
            self.passes = (self.passes + 1) % 12;
            due.save = self.passes == 0;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minutes at which something is due within so many hours.
    fn times(hours: u32, standby: bool, what: fn(Due) -> bool) -> Vec<u32> {
        let mut upkeep = Upkeep::new(Duration::ZERO);
        (1..=hours * 12)
            .map(|n| n * 5)
            .filter(|&at| what(upkeep.due(Duration::from_secs(at.into()) * 60, standby)))
            .collect()
    }

    #[test]
    fn while_the_box_is_in_use() {
        assert_eq!(times(1, false, |due| due.expire).len(), 12);
        assert_eq!(times(3, false, |due| due.save), [60, 120, 180]);
        assert_eq!(times(2, false, |due| due.xmltv), [60, 120]);
        assert_eq!(times(49, false, |due| due.forget), [24 * 60, 48 * 60]);
    }

    #[test]
    fn in_standby() {
        assert_eq!(times(3, true, |due| due.expire), [60, 120, 180]);
        assert_eq!(times(25, true, |due| due.save), [12 * 60, 24 * 60]);
        assert_eq!(times(2, true, |due| due.xmltv), [60, 120]);
    }

    #[test]
    fn xmltv_guides_that_were_just_read() {
        let mut upkeep = Upkeep::new(Duration::ZERO);
        upkeep.xmltv_read(HOUR / 2);
        assert!(!upkeep.due(HOUR, false).xmltv && upkeep.due(HOUR + HOUR / 2, false).xmltv);
    }
}
