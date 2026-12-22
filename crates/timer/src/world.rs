use crate::timer::Target;
use nn_dvb::ChannelId;

/// What the timers have to ask the rest of the program.
pub trait World {
    /// Local time minus UTC at a moment, in seconds.
    fn offset(&self, at: i64) -> i64;
    /// The guide of a channel, in order of time. A channel may have its guide under another id.
    fn programmes(&self, channel: ChannelId) -> Vec<Programme>;
    /// Whether the tuners can receive all of these at once. Never asked about web channels.
    fn fit(&self, channels: &[ChannelId]) -> bool;
    /// Tuners switched on.
    fn tuners(&self) -> usize;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Programme {
    pub id: u64,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    /// The second title.
    pub info1: String,
    pub info2: String,
}

/// Ends of one programme in two sources may differ by this much.
const SAME_END: i64 = 60;
/// A zap may come before the start of what it is for.
const AFTER_ZAP: i64 = 300;

/// Event ids do not last, a guide from the network numbers its programmes anew at every reading, so the times decide.
fn find<'a>(guide: &'a [Programme], target: &Target, from: i64, to: Option<i64>) -> Option<&'a Programme> {
    let start = if target.epg_start != 0 { target.epg_start } else { from };
    let same = |p: &&Programme| p.start == start && to.is_none_or(|to| (p.stop - to).abs() <= SAME_END);
    let by_id = |p: &&Programme| p.id == target.epg_id;
    let exact = guide.iter().filter(same).find(by_id).or_else(|| guide.iter().find(same));
    exact.or_else(|| match to {
        Some(to) => {
            let overlap = |p: &Programme| p.stop.min(to) - p.start.max(from);
            let mut best = None;
            for p in guide.iter().filter(|p| overlap(p) > 0) {
                let more = best.is_none_or(|b| overlap(p) > overlap(b) || (overlap(p) == overlap(b) && by_id(&p)));
                if more {
                    best = Some(p);
                }
            }
            best
        }
        None => guide.iter().find(|p| p.start < from + AFTER_ZAP && p.stop > from + AFTER_ZAP),
    })
}

impl Target {
    /// Finds the programme from `from` to `to`; a zap has no end.
    pub(crate) fn look_up(&mut self, from: i64, to: Option<i64>, world: &impl World) {
        let guide = world.programmes(self.channel);
        let known = |p: &&Programme| self.epg_id != 0 && p.id == self.epg_id;
        let found = find(&guide, self, from, to);
        let Some(named) = found.or_else(|| guide.iter().find(known)) else { return };
        if !self.title_given || to.is_none() {
            self.title = named.title.clone();
        }
        if let Some(p) = found {
            (self.epg_id, self.epg_start) = (p.id, p.start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testworld::{FakeWorld, programme};

    fn looked_up(guide: &[Programme], target: Target, from: i64, to: Option<i64>) -> (u64, i64, String) {
        let mut target = target;
        let world = FakeWorld { guide: guide.to_vec(), ..FakeWorld::default() };
        target.look_up(from, to, &world);
        (target.epg_id, target.epg_start, target.title)
    }

    /// TIM-42
    #[test]
    fn the_programme_of_a_recording() {
        let guide = [
            programme(1, 1000, 2000, "before"),
            programme(2, 2000, 3000, "one"),
            programme(3, 2000, 3050, "other"),
            programme(4, 3000, 9000, "after"),
        ];
        let find = |target, from, to| looked_up(&guide, target, from, Some(to)).0;
        assert_eq!(find(Target::default(), 2000, 3000), 2);
        assert_eq!(find(Target { epg_id: 3, ..Target::default() }, 2000, 3000), 3);
        // the times are right and the id is not
        assert_eq!(find(Target { epg_id: 4, ..Target::default() }, 2000, 3000), 2);
        assert_eq!(find(Target { epg_start: 1000, ..Target::default() }, 1100, 2000), 1);
        // moved: the longest overlap
        assert_eq!(find(Target::default(), 1900, 4500), 4);
        let nothing = Target { epg_id: 9, title: "kept".into(), ..Target::default() };
        assert_eq!(looked_up(&guide, nothing, 9000, Some(9500)), (9, 0, "kept".into()));
    }

    /// TIM-41
    #[test]
    fn a_given_title_stays() {
        let guide = [programme(2, 2000, 3000, "from the guide")];
        let given = Target { title: "given".into(), title_given: true, ..Target::default() };
        assert_eq!(looked_up(&guide, given, 2000, Some(3000)), (2, 2000, "given".into()));
        let old = Target { title: "old".into(), ..Target::default() };
        assert_eq!(looked_up(&guide, old, 2000, Some(3000)).2, "from the guide");
    }

    /// TIM-43
    #[test]
    fn the_programme_of_a_zap() {
        let guide = [programme(1, 1000, 2000, "a"), programme(2, 2000, 3000, "b")];
        let find = |from| looked_up(&guide, Target::default(), from, None).0;
        assert_eq!((find(1000), find(1500), find(1800), find(2900)), (1, 1, 2, 0));
    }
}
