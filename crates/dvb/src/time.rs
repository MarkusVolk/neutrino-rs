//! The time of day in the stream: start times in the guide and the clock tables.

use crate::psi::{descriptors, section};

const TDT: u8 = 0x70;
const TOT: u8 = 0x73;
const LOCAL_TIME_OFFSET: u8 = 0x58;

/// The PID of both clock tables.
pub const CLOCK_PID: u16 = 0x14;

/// Seconds since 1970, UTC, from a modified Julian date and hours, minutes and seconds in BCD.
pub fn epoch(data: [u8; 5]) -> Option<i64> {
    let [high, low, time @ ..] = data;
    let day = i64::from(u16::from_be_bytes([high, low])) - 40587;
    seconds(time).map(|time| day * 86400 + i64::from(time))
}

/// A length in BCD; None where the sender leaves it open.
pub fn seconds([hours, minutes, seconds]: [u8; 3]) -> Option<u32> {
    let bcd = |byte: u8| (byte >> 4 < 10 && byte & 15 < 10).then(|| u32::from(byte >> 4) * 10 + u32::from(byte & 15));
    Some(bcd(hours)? * 3600 + bcd(minutes)? * 60 + bcd(seconds)?)
}

/// What a clock table says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub now: i64,
    /// Not so for a time offset table without an offset: such senders often have a wrong time.
    pub trusted: bool,
}

impl Clock {
    /// None for a damaged table and for all others.
    pub fn parse(data: &[u8]) -> Option<Self> {
        let data = section(data)?;
        let now = epoch(*data.get(3..)?.first_chunk()?)?;
        let trusted = match data[0] {
            TDT => true,
            TOT => descriptors(data.get(10..data.len() - 4)?).any(|(tag, _)| tag == LOCAL_TIME_OFFSET),
            _ => return None,
        };
        Some(Self { now, trusted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psi::seal;

    #[test]
    fn dates() {
        // the example of EN 300 468, annex C: 1993-10-13 12:45:00
        assert_eq!(epoch([0xc0, 0x79, 0x12, 0x45, 0x00]), Some(750516300));
        assert_eq!(epoch([0xff; 5]), None);
        assert_eq!((seconds([0x01, 0x45, 0x30]), seconds([0xff; 3]), seconds([0, 0, 0x1a])), (Some(6330), None, None));
    }

    #[test]
    fn clock_tables() {
        let time = [0xc0, 0x79, 0x12, 0x45, 0x00];
        let tdt = [&[TDT, 0x70, 5][..], &time].concat();
        assert_eq!(Clock::parse(&tdt), Some(Clock { now: 750516300, trusted: true }));
        assert_eq!(Clock::parse(&tdt[..7]), None);
        let tot = |loops: &[u8]| {
            let length = (5 + 2 + loops.len() + 4) as u8;
            seal([&[TOT, 0x70, length][..], &time, &[0xf0, loops.len() as u8], loops].concat())
        };
        assert_eq!(Clock::parse(&tot(&[])), Some(Clock { now: 750516300, trusted: false }));
        assert_eq!(Clock::parse(&tot(&[LOCAL_TIME_OFFSET, 0])).map(|clock| clock.trusted), Some(true));
        let mut damaged = tot(&[]);
        damaged[4] ^= 1;
        assert_eq!(Clock::parse(&damaged), None);
    }
}
