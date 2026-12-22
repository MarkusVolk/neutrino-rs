//! Days and seconds since 1970 as dates, always UTC.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 is Sunday.
    pub weekday: usize,
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

impl Date {
    pub fn new(at: i64) -> Self {
        let (days, time) = (at.div_euclid(86400), at.rem_euclid(86400) as u32);
        // years that begin in March, so that the leap day is the last one, in groups of 400
        let shifted = days + 719_468;
        let (era, day) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
        let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
        let rest = day - (365 * year + year / 4 - year / 100);
        let from_march = (5 * rest + 2) / 153;
        let month = if from_march < 10 { from_march + 3 } else { from_march - 9 };
        Self {
            year: year + era * 400 + i64::from(month <= 2),
            month: month as u32,
            day: (rest - (153 * from_march + 2) / 5 + 1) as u32,
            hour: time / 3600,
            minute: time / 60 % 60,
            second: time % 60,
            weekday: (days + 4).rem_euclid(7) as usize,
        }
    }

    /// As HTTP has it.
    pub fn http(&self) -> String {
        let Self { year, month, day, hour, minute, second, weekday } = self;
        let month = MONTHS[*month as usize - 1];
        format!("{}, {day:02} {month} {year} {hour:02}:{minute:02}:{second:02} GMT", DAYS[*weekday])
    }
}

/// The moment of a date in UTC.
pub fn moment(year: i64, month: i64, day: i64, seconds: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, in_era) = (year.div_euclid(400), year.rem_euclid(400));
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + in_era * 365 + in_era / 4 - in_era / 100 + day_of_year - 719_468;
    days * 86400 + seconds
}

/// Reads the one form HTTP writes today.
pub fn parse_http(text: &str) -> Option<i64> {
    let (_, rest) = text.trim().split_once(", ")?;
    let mut parts = rest.split(' ');
    let day = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    let month = MONTHS.iter().position(|month| *month == name)? as i64 + 1;
    let year = parts.next()?.parse().ok().filter(|year| (1970..10000).contains(year))?;
    let mut clock = parts.next()?.split(':').map(|part| part.parse::<i64>().ok().filter(|n| (0..=60).contains(n)));
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    (parts.next() == Some("GMT") && (1..=31).contains(&day))
        .then(|| moment(year, month, day, hour * 3600 + minute * 60 + second))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        assert_eq!(Date::new(784_111_777).http(), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(parse_http("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
        for at in (0..4_102_444_800).step_by(86400 * 13 + 7) {
            assert_eq!(parse_http(&Date::new(at).http()), Some(at));
        }
        assert_eq!(Date::new(951_782_400).http(), "Tue, 29 Feb 2000 00:00:00 GMT");
        for bad in
            ["", "Sun, 06 Nov", "Sun, 06 Foo 1994 08:49:37 GMT", "Sun, 06 Nov 1994 8:x:37 GMT", "x, 99999999999999"]
        {
            assert_eq!(parse_http(bad), None);
        }
    }
}
