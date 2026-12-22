use crate::World;

const DAY: i64 = 86400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Weekly,
    Biweekly,
    Fourweekly,
    Monthly,
    /// Bit 0 is Monday, bit 6 Sunday; at least one is set.
    Weekdays(u8),
}

impl Repeat {
    /// The number of the old program. What cannot be stepped is once.
    pub fn from_number(number: i64) -> Self {
        match number {
            1 => Self::Daily,
            2 => Self::Weekly,
            3 => Self::Biweekly,
            4 => Self::Fourweekly,
            5 => Self::Monthly,
            0x100.. => Self::on((number >> 9 & 0x7f) as u8),
            _ => Self::Once,
        }
    }

    pub fn number(self) -> i64 {
        match self {
            Self::Once => 0,
            Self::Daily => 1,
            Self::Weekly => 2,
            Self::Biweekly => 3,
            Self::Fourweekly => 4,
            Self::Monthly => 5,
            Self::Weekdays(days) => 0x100 | i64::from(days) << 9,
        }
    }

    pub(crate) fn on(days: u8) -> Self {
        if days & 0x7f == 0 { Self::Once } else { Self::Weekdays(days & 0x7f) }
    }

    /// From seven characters, Monday first, an X for each day that counts.
    pub fn from_weekdays(text: &str) -> Self {
        let days = text.bytes().take(7).enumerate();
        Self::on(days.filter(|(_, b)| b.eq_ignore_ascii_case(&b'x')).map(|(day, _)| 1 << day).sum())
    }

    pub fn weekdays(self) -> String {
        let days = if let Self::Weekdays(days) = self { days } else { 0 };
        (0..7).map(|day| if days >> day & 1 == 1 { 'X' } else { '-' }).collect()
    }

    /// The date after `alarm`, at the same local time.
    pub(crate) fn next(self, alarm: i64, world: &impl World) -> Option<i64> {
        let offset = world.offset(alarm);
        let local = alarm + offset;
        let (day, time) = (local.div_euclid(DAY), local.rem_euclid(DAY));
        let day = match self {
            Self::Once => return None,
            Self::Daily => day + 1,
            Self::Weekly => day + 7,
            Self::Biweekly => day + 14,
            Self::Fourweekly => day + 28,
            Self::Monthly => {
                let (year, month, date) = date_of(day);
                // the 31st of a shorter month is a day of the one after it
                day_of(year + i64::from(month == 12), month % 12 + 1, 1) + date - 1
            }
            Self::Weekdays(days) => {
                // day 0 was a Thursday
                let today = (day + 3).rem_euclid(7);
                day + (1..=7).find(|ahead| days >> ((today + ahead) % 7) & 1 == 1)?
            }
        };
        let next = day * DAY + time - offset;
        Some(next - (world.offset(next) - offset))
    }
}

/// Year, month and day of the month of a day since 1970, after Howard Hinnant's civil_from_days.
fn date_of(day: i64) -> (i64, i64, i64) {
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, date)
}

/// The way back.
pub(crate) fn day_of(year: i64, month: i64, date: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + date - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testworld::{FakeWorld, at};

    #[test]
    fn dates() {
        assert_eq!((day_of(1970, 1, 1), day_of(2000, 3, 1), day_of(2028, 2, 29)), (0, 11_017, 21_243));
        for day in -200_000..200_000 {
            let (year, month, date) = date_of(day);
            assert_eq!(day_of(year, month, date), day);
        }
    }

    /// TIM-01, TIM-16
    #[test]
    fn numbers() {
        for number in 0..6 {
            assert_eq!(Repeat::from_number(number).number(), number);
        }
        assert_eq!(Repeat::from_number(0x100 | 1 << 9 | 1 << 15), Repeat::Weekdays(0x41));
        assert_eq!(Repeat::Weekdays(0x41).number(), 0x100 | 1 << 9 | 1 << 15);
        for number in [6, 99, 0x100, 0x1ff, -1, i64::MIN] {
            assert_eq!(Repeat::from_number(number), Repeat::Once);
        }
        assert_eq!(Repeat::from_weekdays("X-x"), Repeat::Weekdays(5));
        assert_eq!((Repeat::Weekdays(0x45).weekdays(), Repeat::Daily.weekdays()), ("X-X---X".into(), "-------".into()));
        assert_eq!(Repeat::from_weekdays("-------"), Repeat::Once);
    }

    /// TIM-17
    #[test]
    fn steps() {
        let world = FakeWorld::default();
        let next = |repeat: Repeat, y, m, d| repeat.next(at(y, m, d, 20, 15), &world).unwrap();
        assert_eq!(next(Repeat::Daily, 2026, 12, 31), at(2027, 1, 1, 20, 15));
        assert_eq!(next(Repeat::Weekly, 2026, 12, 22), at(2026, 12, 29, 20, 15));
        assert_eq!(next(Repeat::Biweekly, 2026, 12, 22), at(2027, 1, 5, 20, 15));
        assert_eq!(next(Repeat::Fourweekly, 2026, 12, 22), at(2027, 1, 19, 20, 15));
        assert_eq!(next(Repeat::Monthly, 2026, 12, 22), at(2027, 1, 22, 20, 15));
        // 2026-12-22 is a Tuesday; Monday and Thursday, then Tuesday alone
        assert_eq!(next(Repeat::Weekdays(0b1001), 2026, 12, 22), at(2026, 12, 24, 20, 15));
        assert_eq!(next(Repeat::Weekdays(0b1001), 2026, 12, 24), at(2026, 12, 28, 20, 15));
        assert_eq!(next(Repeat::Weekdays(0b10), 2026, 12, 22), at(2026, 12, 29, 20, 15));
        assert_eq!(Repeat::Once.next(0, &world), None);
    }

    /// TIM-19: a day the month does not have
    #[test]
    fn the_31st() {
        let world = FakeWorld::default();
        assert_eq!(Repeat::Monthly.next(at(2027, 1, 31, 8, 0), &world), Some(at(2027, 3, 3, 8, 0)));
    }

    /// TIM-18
    #[test]
    fn summer_time() {
        let world = FakeWorld::default();
        let next = |from| Repeat::Daily.next(from, &world).unwrap();
        // the last Sundays of March and October 2027
        let (spring, autumn) = (at(2027, 3, 27, 20, 15), at(2027, 10, 30, 20, 15));
        assert_eq!((next(spring), next(spring) - spring), (at(2027, 3, 28, 20, 15), 23 * 3600));
        assert_eq!((next(autumn), next(autumn) - autumn), (at(2027, 10, 31, 20, 15), 25 * 3600));
        // 02:30 does not exist: an hour early, as before
        assert_eq!(next(at(2027, 3, 27, 2, 30)), at(2027, 3, 28, 1, 30));
        // 02:30 comes twice: the first one, and the next day again at 02:30
        let twice = next(at(2027, 10, 30, 2, 30));
        assert_eq!(twice - at(2027, 10, 30, 2, 30), DAY);
        assert_eq!(next(twice), at(2027, 11, 1, 2, 30));
    }
}
