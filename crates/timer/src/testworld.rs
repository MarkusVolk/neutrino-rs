use crate::repeat::day_of;
use crate::{Programme, World};
use nn_dvb::ChannelId;

/// Central European time, one guide for all channels, and tuners that each take one channel.
pub struct FakeWorld {
    pub guide: Vec<Programme>,
    pub tuners: usize,
}

impl Default for FakeWorld {
    fn default() -> Self {
        Self { guide: Vec::new(), tuners: 1 }
    }
}

impl World for FakeWorld {
    fn offset(&self, at: i64) -> i64 {
        offset(at)
    }

    fn programmes(&self, _: ChannelId) -> Vec<Programme> {
        self.guide.clone()
    }

    fn fit(&self, channels: &[ChannelId]) -> bool {
        assert!(channels.iter().all(|c| !c.is_web()));
        let mut channels = channels.to_vec();
        channels.sort();
        channels.dedup();
        channels.len() <= self.tuners
    }

    fn tuners(&self) -> usize {
        self.tuners
    }
}

fn offset(at: i64) -> i64 {
    let sunday = |year, month| {
        let last = day_of(year, month, 31);
        (last - (last + 4).rem_euclid(7)) * 86400 + 3600
    };
    let summer = (2000..2045).any(|year| (sunday(year, 3)..sunday(year, 10)).contains(&at));
    if summer { 7200 } else { 3600 }
}

/// A local time.
pub fn at(year: i64, month: i64, date: i64, hour: i64, minute: i64) -> i64 {
    let local = day_of(year, month, date) * 86400 + hour * 3600 + minute * 60;
    let winter = local - 3600;
    if offset(winter - 3600) == 7200 { winter - 3600 } else { winter }
}

pub fn programme(id: u64, start: i64, stop: i64, title: &str) -> Programme {
    Programme { id, start, stop, title: title.into(), ..Programme::default() }
}
