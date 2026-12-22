use std::fmt;
use std::str::FromStr;

/// The upper half of every web channel's id.
const WEB: u64 = 0xffff_ffff_0000_0000;

/// Identifies a channel across all lists, timers and settings; the value is the one the old program stores.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ChannelId(pub u64);

impl ChannelId {
    /// `freq_id` is the frequency in MHz, `position` the orbital position in tenths of a degree, east positive.
    pub fn new(service: u16, network: u16, stream: u16, position: i16, freq_id: u16) -> Self {
        let place = (i32::from(position) + i32::from(freq_id) * 4) as u16;
        Self(u64::from(place) << 48 | u64::from(stream) << 32 | u64::from(network) << 16 | u64::from(service))
    }

    /// A web channel has no numbers of its own, so its address makes the id.
    pub fn from_url(url: &str) -> Self {
        let digest = md5::compute(url).0;
        let [a, b, c, d, ..] = digest;
        Self(WEB | u64::from(u32::from_le_bytes([a, b, c, d])))
    }

    pub fn is_web(self) -> bool {
        self.0 & WEB == WEB
    }

    pub fn service_id(self) -> u16 {
        self.0 as u16
    }

    pub fn network_id(self) -> u16 {
        (self.0 >> 16) as u16
    }

    pub fn stream_id(self) -> u16 {
        (self.0 >> 32) as u16
    }

    /// The part that stays when the transponder moves to another frequency.
    pub(crate) fn without_place(self) -> u64 {
        self.0 & 0xffff_ffff_ffff
    }
}

impl fmt::Display for ChannelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x}", self.0)
    }
}

impl FromStr for ChannelId {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        u64::from_str_radix(s, 16).map(Self)
    }
}

/// Identifies a transponder; again the value of the old program.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct TransponderId(pub u64);

impl TransponderId {
    pub fn new(freq_id: u16, position: i16, network: u16, stream: u16) -> Self {
        let place = if position >= 0 { position as u16 } else { 0xf000u16.wrapping_add(position.unsigned_abs()) };
        Self(u64::from(freq_id) << 48 | u64::from(place) << 32 | u64::from(stream) << 16 | u64::from(network))
    }

    pub fn freq_id(self) -> u16 {
        (self.0 >> 48) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_id_layout() {
        let id = ChannelId::new(0x283d, 1, 0x3fb, 192, 11494);
        // 192 + 4 * 11494 = 0xb458
        assert_eq!(id.0, 0xb458_03fb_0001_283d);
        assert_eq!((id.service_id(), id.network_id(), id.stream_id()), (0x283d, 1, 0x3fb));
        assert!(!id.is_web());
        assert_eq!(id.to_string().parse(), Ok(id));
        // west of Greenwich, and only the low 16 bits of the sum are kept
        assert_eq!(ChannelId::new(1, 2, 3, -8, 1).0 >> 48, 0xfffc);
    }

    #[test]
    fn web_channel_id_is_the_start_of_the_md5() {
        // md5 of the empty string starts with d41d8cd9
        let id = ChannelId::from_url("");
        assert_eq!(id.0, 0xffff_ffff_d98c_1dd4);
        assert!(id.is_web());
    }

    #[test]
    fn transponder_id_layout() {
        assert_eq!(TransponderId::new(11494, 192, 1, 0x3fb).0, 0x2ce6_00c0_03fb_0001);
        assert_eq!(TransponderId::new(1, -300, 0, 0).0, 0x0001_f12c_0000_0000);
        assert_eq!(TransponderId::new(11494, 192, 1, 0x3fb).freq_id(), 11494);
    }
}
