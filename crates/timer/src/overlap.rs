//! Recordings that want the tuners at the same time.

use crate::{Action, State, Timer, Timers, World};
use nn_dvb::ChannelId;

/// When a timer is due in this pass, which may differ from its own times.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moments {
    pub announce: i64,
    pub alarm: i64,
    pub stop: i64,
}

/// Web channels need no tuner.
fn fit(channels: impl Iterator<Item = ChannelId>, world: &impl World) -> bool {
    let channels: Vec<_> = channels.filter(|channel| !channel.is_web()).collect();
    channels.is_empty() || world.fit(&channels)
}

impl Timers {
    /// The times a recording's programme takes, without the margins.
    fn programme(&self, timer: &Timer) -> (i64, i64) {
        let margins = timer.recording().is_some_and(|target| target.margins);
        let (lead, lag) = if margins { self.margins() } else { (0, 0) };
        (timer.alarm + lead, timer.stop - lag)
    }

    /// Two recordings that meet only in their margins and do not fit on the tuners hand over where the later programme
    /// begins. Worked out anew in every pass: when one of them is removed, the other has its margin back.
    pub(crate) fn moments(&self, world: &impl World) -> Vec<Moments> {
        let own = |t: &Timer| Moments { announce: t.announce, alarm: t.alarm, stop: t.stop };
        let mut moments: Vec<_> = self.timers.iter().map(own).collect();
        let waiting = |t: &Timer| t.stop > 0 && t.state <= State::Running;
        let recordings: Vec<(usize, &Timer, ChannelId)> = (self.timers.iter().enumerate())
            .filter(|(_, t)| waiting(t))
            .filter_map(|(at, t)| Some((at, t, t.recording()?.channel)))
            .collect();
        for &(first_at, first, _) in &recordings {
            for &(second_at, second, _) in &recordings {
                let (_, end) = self.programme(first);
                let (start, second_end) = self.programme(second);
                if first_at == second_at || end > start || first.stop <= second.alarm || start >= second_end {
                    continue;
                }
                let running = recordings.iter().filter(|(_, t, _)| t.alarm <= second.alarm && second.alarm < t.stop);
                if fit(running.map(|(_, _, channel)| *channel), world) {
                    continue;
                }
                moments[first_at].stop = moments[first_at].stop.min(start);
                if start > moments[second_at].alarm {
                    moments[second_at].alarm = start;
                    if second.announce > 0 {
                        moments[second_at].announce = second.announce + start - second.alarm;
                    }
                }
            }
        }
        moments
    }

    /// Whether a recording of the programme from `start` to `stop` meets this one only in the margins.
    fn hands_over(&self, timer: &Timer, start: i64, stop: i64) -> bool {
        let (from, to) = self.programme(timer);
        timer.stop > 0 && start < stop && from < to && (to <= start || stop <= from)
    }

    /// All timers that overlap a new one, whatever the tuners can do; the margins are added to the times.
    pub fn overlapping(&self, alarm: i64, stop: i64) -> Vec<&Timer> {
        let (lead, lag) = self.margins();
        let overlaps = |t: &&Timer| {
            if t.stop != 0 && stop != 0 {
                stop + lag > t.alarm && alarm - lead < t.stop
            } else {
                stop >= t.announce && alarm <= t.stop
            }
        };
        self.timers.iter().filter(|t| t.state != State::Terminated).filter(overlaps).collect()
    }

    /// The timers a recording of the programme from `start` to `stop` cannot run beside. At its start and at the start
    /// of each recording within it, all that is recorded has to fit on the tuners.
    pub fn conflicts(&self, start: i64, stop: i64, channel: Option<ChannelId>, world: &impl World) -> Vec<&Timer> {
        if channel.is_some_and(ChannelId::is_web) {
            return Vec::new();
        }
        let mut conflicts = Vec::new();
        let mut recordings = Vec::new();
        for timer in self.overlapping(start, stop) {
            let recorded = timer.recording().map(|target| target.channel);
            if recorded.is_some_and(ChannelId::is_web) {
                continue;
            }
            match (recorded, channel) {
                (Some(recorded), Some(_)) if !self.hands_over(timer, start, stop) => recordings.push((timer, recorded)),
                (Some(_), Some(_)) => {}
                // nothing is known about the channel: only one tuner is surely too few
                _ if world.tuners() == 1 => conflicts.push(timer),
                _ => {}
            }
        }
        let Some(channel) = channel else { return conflicts };
        let starts = recordings.iter().map(|(t, _)| t.alarm).filter(|&at| at > start && at < stop);
        for at in std::iter::once(start).chain(starts) {
            let running: Vec<_> = recordings.iter().filter(|(t, _)| t.alarm <= at && at < t.stop).collect();
            if fit(running.iter().map(|(_, c)| *c).chain([channel]), world) {
                continue;
            }
            for (timer, _) in running {
                if !conflicts.iter().any(|t| t.id == timer.id) {
                    conflicts.push(timer);
                }
            }
        }
        conflicts
    }

    /// Whether there is a timer that does the same at the same time.
    pub(crate) fn is_double(&self, new: &Timer) -> bool {
        let times = |t: &Timer| (t.announce, t.alarm, t.stop, t.repeat, t.count);
        self.timers.iter().filter(|t| times(t) == times(new)).any(|old| match (&old.action, &new.action) {
            (Action::Zap(old), Action::Zap(new)) => {
                old.channel == new.channel
                    && (new.epg_id == 0 || new.epg_id == old.epg_id)
                    && (new.epg_start == 0 || new.epg_start == old.epg_start)
            }
            (Action::Record(old), Action::Record(new)) => {
                (old.channel, old.tracks, &old.dir) == (new.channel, new.tracks, &new.dir)
                    && (new.epg_id == 0 || new.epg_id == old.epg_id)
                    && (new.epg_start == 0 || new.epg_start == old.epg_start)
            }
            _ => false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testworld::FakeWorld;
    use crate::{Event, NewTimer, Refused, Target};

    fn record(channel: u64, alarm: i64, stop: i64) -> NewTimer {
        let target = Target { channel: ChannelId(channel), ..Target::default() };
        NewTimer { stop, ..NewTimer::once(alarm - 180, alarm, Action::Record(target)) }
    }

    fn zap(channel: u64, alarm: i64) -> NewTimer {
        NewTimer::once(0, alarm, Action::Zap(Target { channel: ChannelId(channel), ..Target::default() }))
    }

    /// Margins of 300 s, the clock at 1.
    fn timers(world: &FakeWorld, new: &[NewTimer]) -> Timers {
        let mut timers = Timers::new(None);
        timers.tick(Some(1), world);
        for new in new {
            timers.add(new.clone(), true, world).unwrap();
        }
        timers
    }

    fn starts_and_stops(timers: &mut Timers, world: &FakeWorld) -> Vec<(i64, &'static str, u32)> {
        let mut seen = Vec::new();
        for now in 1..40_000 {
            for event in timers.tick(Some(now), world).events {
                match event {
                    Event::RecordingAnnounced { id, .. } => seen.push((now, "announced", id)),
                    Event::RecordingStart { id, .. } => seen.push((now, "start", id)),
                    Event::RecordingStop { id, .. } => seen.push((now, "stop", id)),
                    _ => {}
                }
            }
        }
        seen
    }

    /// TIM-37, TIM-11
    #[test]
    fn handing_over() {
        let world = FakeWorld::default();
        let two = [record(2, 20_000, 30_000), record(1, 10_000, 20_000)];
        let seen = starts_and_stops(&mut timers(&world, &two), &world);
        // the end comes first, although that timer is the later one in the list
        let expected = [
            (9520, "announced", 2),
            (9700, "start", 2),
            (19_820, "announced", 1),
            (20_000, "stop", 2),
            (20_000, "start", 1),
            (30_300, "stop", 1),
        ];
        assert_eq!(seen, expected);

        // with a second tuner both keep their margins
        let world = FakeWorld { tuners: 2, ..FakeWorld::default() };
        let seen = starts_and_stops(&mut timers(&world, &two), &world);
        assert!(seen.contains(&(20_300, "stop", 2)) && seen.contains(&(19_700, "start", 1)));
    }

    /// TIM-37, TIM-38
    #[test]
    fn the_margin_comes_back() {
        let world = FakeWorld::default();
        let mut both = timers(&world, &[record(1, 10_000, 20_000), record(2, 20_000, 30_000)]);
        assert_eq!(both.moments(&world)[1].alarm, 20_000);
        both.remove(1);
        assert_eq!(both.moments(&world)[0].alarm, 19_700);
        let web = 0xffff_ffff_0000_0001;
        let both = timers(&world, &[record(web, 10_000, 20_000), record(2, 20_000, 30_000)]);
        assert_eq!((both.moments(&world)[0].stop, both.moments(&world)[1].alarm), (20_300, 19_700));
    }

    /// TIM-31, TIM-32
    #[test]
    fn overlaps() {
        let world = FakeWorld::default();
        let mut timers = timers(&world, &[record(1, 10_000, 20_000)]);
        assert_eq!(timers.add(record(2, 20_500, 30_000), false, &world), Err(Refused::Overlaps(vec![1])));
        // 9700 to 20300, and 300 on both sides of the new one
        let count = |alarm, stop| timers.overlapping(alarm, stop).len();
        assert_eq!((count(20_600, 30_000), count(20_599, 30_000)), (0, 1));
        assert_eq!((count(1000, 9400), count(1000, 9401)), (0, 1));
        assert_eq!(count(15_000, 0), 0);
        assert_eq!(timers.add(record(2, 20_600, 30_000), false, &world), Ok(2));
        assert_eq!(timers.add(record(3, 15_000, 16_000), true, &world), Ok(3));
    }

    /// TIM-39, TIM-40
    #[test]
    fn conflicts() {
        let web = 0xffff_ffff_0000_0001;
        let new = [record(1, 10_000, 20_000), record(2, 15_000, 25_000), record(web, 10_000, 25_000), zap(3, 12_000)];
        let conflicts = |tuners, channel: u64, start, stop| {
            let world = FakeWorld { tuners, ..FakeWorld::default() };
            let timers = timers(&world, &new);
            let channel = Some(ChannelId(channel)).filter(|c| c.0 != 0);
            timers.conflicts(start, stop, channel, &world).iter().map(|t| t.id).collect::<Vec<_>>()
        };
        assert_eq!(conflicts(1, 9, 11_000, 12_000), [1]);
        // free at its start, and too much at the start of the second one within it
        assert_eq!(conflicts(2, 9, 11_000, 16_000), [1, 2]);
        assert_eq!((conflicts(2, 9, 11_000, 12_000), conflicts(3, 9, 11_000, 16_000)), (vec![], vec![]));
        assert_eq!((conflicts(1, 1, 11_000, 12_000), conflicts(1, web, 11_000, 12_000)), (vec![], vec![]));
        // only the margins meet
        assert_eq!(conflicts(1, 9, 25_000, 30_000), [] as [u32; 0]);
        // without a channel
        assert_eq!((conflicts(1, 0, 11_000, 12_000), conflicts(2, 0, 11_000, 12_000)), (vec![1], vec![]));
    }

    /// TIM-30
    #[test]
    fn doubles() {
        let world = FakeWorld::default();
        let mut timers = timers(&world, &[record(1, 10_000, 20_000), zap(1, 5000)]);
        let mut add = |new| timers.add(new, true, &world);
        assert_eq!(add(record(1, 10_000, 20_000)), Err(Refused::Double));
        assert_eq!(add(zap(1, 5000)), Err(Refused::Double));
        assert_eq!((add(record(2, 10_000, 20_000)), add(zap(2, 5000)), add(zap(1, 5001))), (Ok(3), Ok(4), Ok(5)));
        let mut other = record(1, 10_000, 20_000);
        if let Action::Record(target) = &mut other.action {
            target.dir = "/elsewhere".into();
        }
        assert_eq!(add(other), Ok(6));
        // no announcement stays none with a margin, and is found again
        let silent = || NewTimer { announce: 0, ..record(1, 50_000, 60_000) };
        assert_eq!((add(silent()), add(silent())), (Ok(7), Err(Refused::Double)));
        // others may come twice
        let remind = || NewTimer::once(0, 5000, Action::Remind("x".into()));
        assert_eq!((add(remind()), add(remind())), (Ok(8), Ok(9)));
    }
}
