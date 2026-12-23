//! Reads the guide of the other transponders with a tuner nobody needs.

use nn_dvb::{ChannelId, Lists, TransponderId};
use nn_epg::read::Task;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// How long to leave the tuners alone after somebody else needed them.
const PAUSE: Duration = Duration::from_secs(120);

/// The channel whose transponder is being read.
struct On {
    /// As the tuner counts.
    serial: u64,
    transponder: TransponderId,
    /// Once the tuner is there.
    reading: Option<Task>,
}

#[derive(Default)]
pub struct GuideScan {
    done: HashSet<TransponderId>,
    on: Option<On>,
    /// Not before.
    next: Option<Instant>,
    /// When the last transponder was through.
    ended: Option<Instant>,
}

/// What there is to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Give this tuner back.
    Release(u64),
    /// Look for a tuner for this channel.
    Tune(ChannelId),
    /// All was read; true once after that.
    Ended,
}

impl GuideScan {
    pub fn is_on(&self) -> bool {
        self.on.is_some()
    }

    /// `may`: nothing speaks against it. `channels` are those whose guide is wanted, asked for only if needed.
    pub fn step(
        &mut self,
        now: Instant,
        may: bool,
        again: Duration,
        lists: &Lists,
        channels: impl FnOnce() -> Vec<ChannelId>,
    ) -> Step {
        if !may {
            return self.stop(now).map_or(Step::Nothing, Step::Release);
        }
        if self.on.is_some() || self.next.is_some_and(|next| next > now) {
            return Step::Nothing;
        }
        if self.ended.is_some_and(|ended| now.saturating_duration_since(ended) >= again) {
            self.done.clear();
            self.ended = None;
        }
        // another bouquet may be wanted by now, but nobody has to know it at once
        self.next = Some(now + Duration::from_secs(10));
        let transponder = |id: &ChannelId| lists.channel(*id)?.transponder;
        let missing = |id: &ChannelId| transponder(id).is_some_and(|transponder| !self.done.contains(&transponder));
        match channels().into_iter().find(missing) {
            Some(channel) => Step::Tune(channel),
            None if self.ended.is_none() && !self.done.is_empty() => {
                self.ended = Some(now);
                Step::Ended
            }
            None => Step::Nothing,
        }
    }

    pub fn asked(&mut self, serial: u64, channel: ChannelId, lists: &Lists) {
        let transponder = lists.channel(channel).and_then(|channel| channel.transponder);
        self.on = transponder.map(|transponder| On { serial, transponder, reading: None });
    }

    pub fn is_mine(&self, serial: u64) -> bool {
        self.on.as_ref().is_some_and(|on| on.serial == serial)
    }

    pub fn reads(&mut self, task: Task) {
        if let Some(on) = &mut self.on {
            on.reading = Some(task);
        }
    }

    /// The transponder was read, or there is no use in trying it again soon. Gives the tuner back.
    pub fn read(&mut self, serial: u64) -> Option<u64> {
        let on = self.on.take_if(|on| on.serial == serial)?;
        self.done.insert(on.transponder);
        self.next = None;
        Some(serial)
    }

    /// Somebody else needs the tuner, or all of them. What was begun is tried again later.
    pub fn stop(&mut self, now: Instant) -> Option<u64> {
        let on = self.on.take()?;
        self.next = Some(now + PAUSE);
        Some(on.serial)
    }

    /// Live TV has read this one meanwhile.
    pub fn is_known(&mut self, channel: ChannelId, lists: &Lists) {
        self.done.extend(lists.channel(channel).and_then(|channel| channel.transponder));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVICES: &str = r#"<zapit api="4"><sat name="East" position="192" diseqc="-1" uncommited="-1">
        <TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
          <S i="0001" n="One" t="1"/><S i="0002" n="Two" t="1"/></TS>
        <TS id="0002" on="0001" frq="12000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
          <S i="0003" n="Three" t="1"/></TS>
    </sat></zapit>"#;

    fn lists(name: &str) -> (Lists, Vec<ChannelId>) {
        let dir = std::env::temp_dir().join(format!("nn-guide-scan-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("services.xml"), SERVICES).unwrap();
        let lists = nn_dvb::lists::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let mut channels: Vec<ChannelId> = lists.channels.keys().copied().collect();
        channels.sort_by_key(|id| id.service_id());
        (lists, channels)
    }

    const DAY: Duration = Duration::from_secs(24 * 3600);

    #[test]
    fn each_transponder_once_a_day() {
        let (lists, channels) = lists("once");
        let mut scan = GuideScan::default();
        let step = |scan: &mut GuideScan, at| scan.step(at, true, DAY, &lists, || channels.clone());
        let mut now = Instant::now();
        assert_eq!(step(&mut scan, now), Step::Tune(channels[0]));
        scan.asked(1, channels[0], &lists);
        assert_eq!(step(&mut scan, now), Step::Nothing);
        assert_eq!((scan.read(7), scan.read(1)), (None, Some(1)));
        // the second one is on the same transponder
        assert_eq!(step(&mut scan, now), Step::Tune(channels[2]));
        scan.asked(2, channels[2], &lists);
        scan.read(2);
        assert_eq!(step(&mut scan, now), Step::Ended);
        now += Duration::from_secs(3600);
        assert_eq!(step(&mut scan, now), Step::Nothing);
        assert_eq!(step(&mut scan, now + DAY), Step::Tune(channels[0]));
    }

    #[test]
    fn it_gives_way() {
        let (lists, channels) = lists("way");
        let mut scan = GuideScan::default();
        let now = Instant::now();
        scan.is_known(channels[2], &lists);
        assert_eq!(scan.step(now, true, DAY, &lists, || channels.clone()), Step::Tune(channels[0]));
        scan.asked(5, channels[0], &lists);
        assert_eq!(scan.step(now, false, DAY, &lists, Vec::new), Step::Release(5));
        assert!(!scan.is_on());
        assert_eq!(scan.step(now + PAUSE / 2, true, DAY, &lists, || channels.clone()), Step::Nothing);
        assert_eq!(scan.step(now + PAUSE, true, DAY, &lists, || channels.clone()), Step::Tune(channels[0]));
    }
}
