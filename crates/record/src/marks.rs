//! Marks from the running status in the guide of the channel (EIT present/following), which some senders set by hand.

use crate::MovieInfo;
use crate::info::Bookmark;
use std::time::{Duration, SystemTime};

/// Values of the running status.
pub const PAUSING: u8 = 3;
pub const RUNNING: u8 = 4;

/// A change this close to a planned time on a whole minute may be the plan, not the programme.
const SLACK: Duration = Duration::from_secs(15);

/// The present event of the guide at one moment of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Present {
    /// Seconds from the start of the recording.
    pub position: u32,
    /// 0 while the guide names none.
    pub event: u16,
    pub start: SystemTime,
    pub duration: Duration,
    pub running: u8,
}

/// What the guide said while a recording ran.
#[derive(Clone, Debug, Default)]
pub struct Timeline(Vec<Present>);

impl Timeline {
    /// With every section of the present event; only changes are kept.
    pub fn add(&mut self, present: Present) {
        let same = |last: &Present| (last.event, last.running) == (present.event, present.running);
        if !self.0.last().is_some_and(same) {
            self.0.push(present);
        }
    }

    /// Sets start and end of the programme and a jump over each pause. True if there was a pause, so that nobody has to
    /// look for breaks otherwise. `planned` is the start the recording was made for.
    pub fn mark(
        &self,
        info: &mut MovieInfo,
        event: u16,
        planned: Option<SystemTime>,
        started: SystemTime,
        name: &str,
    ) -> bool {
        // some channels have other numbers here than in the rest of the guide
        let by_number = self.0.iter().rfind(|p| p.event != 0 && p.event == event);
        let by_time = || self.0.iter().find(|p| p.event != 0 && Some(p.start) == planned);
        let Some(ours) = by_number.or_else(by_time) else { return false };

        let (mut start, mut end, mut pause, mut breaks) = (None, None, None, false);
        let mut entries = self.0.iter().enumerate().skip_while(|(_, p)| (p.event, p.running) != (ours.event, RUNNING));
        match entries.next() {
            // before the first entry nobody measured anything
            Some((i, first)) if i > 0 => start = Some(first.position),
            _ => {}
        }
        for (_, entry) in entries {
            match (entry.event == ours.event, entry.running) {
                (true, PAUSING) => pause = pause.or(Some(entry.position)),
                (true, RUNNING) => {
                    if let Some(from) = pause.take().filter(|&from| from < entry.position) {
                        let jump = i32::try_from(entry.position - from).unwrap_or(i32::MAX);
                        breaks |= info.add_bookmark(Bookmark { position: from, jump, name: name.to_owned() });
                    }
                }
                _ => {
                    // a pause that does not go on is the advertising after the programme
                    end = pause.or(Some(entry.position));
                    break;
                }
            }
        }
        let measured = |position: u32, planned: SystemTime| {
            let real = started + Duration::from_secs(position.into());
            let off = real.duration_since(planned).unwrap_or_else(|e| e.duration());
            let seconds = planned.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
            !seconds.is_multiple_of(60) || off > SLACK
        };
        if let Some(start) = start.filter(|&at| at > 0 && info.start == 0 && measured(at, ours.start)) {
            info.start = start;
        }
        if let Some(end) = end.filter(|&at| at > 0 && info.end == 0 && measured(at, ours.start + ours.duration)) {
            info.end = end;
        }
        breaks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_200_000 + seconds)
    }

    /// Event 7 is planned from 600 to 4200; the recording starts at 480.
    fn mark(entries: &[(u32, u16, u8)], event: u16) -> (MovieInfo, bool) {
        let mut timeline = Timeline::default();
        for &(position, event, running) in entries {
            let start = if event == 7 { time(600) } else { time(event.into()) };
            timeline.add(Present { position, event, start, duration: Duration::from_secs(3600), running });
        }
        let mut info = MovieInfo::default();
        let breaks = timeline.mark(&mut info, event, Some(time(600)), time(480), "break");
        (info, breaks)
    }

    #[test]
    fn start_end_and_breaks() {
        let entries =
            [(0, 6, 4), (200, 7, 4), (210, 7, 4), (1000, 7, 3), (1400, 7, 4), (3700, 7, 3), (3800, 8, 4), (3900, 7, 4)];
        let (info, breaks) = mark(&entries, 7);
        assert!(breaks);
        assert_eq!((info.start, info.end), (200, 3700));
        assert_eq!(info.bookmarks.iter().map(|b| (b.position, b.jump)).collect::<Vec<_>>(), [(1000, 400)]);
        // another number, but the same start
        assert_eq!(mark(&entries, 99).0, info);
    }

    #[test]
    fn the_plan_is_no_measurement() {
        // 120 and 3720 are the planned times
        let (info, breaks) = mark(&[(0, 6, 4), (130, 7, 4), (3710, 8, 4)], 7);
        assert_eq!((info, breaks), (MovieInfo::default(), false));
        let (info, _) = mark(&[(0, 6, 4), (136, 7, 4), (3704, 8, 4)], 7);
        assert_eq!((info.start, info.end), (136, 3704));
    }

    #[test]
    fn without_a_beginning_or_an_event() {
        // it ran already: that is no measured start
        let (info, _) = mark(&[(3, 7, 4), (3800, 0, 0)], 7);
        assert_eq!((info.start, info.end), (0, 3800));
        assert_eq!(mark(&[(0, 6, 4), (50, 8, 4)], 9).0, MovieInfo::default());
        assert_eq!(mark(&[(0, 7, 1), (50, 8, 4)], 7).0, MovieInfo::default());
    }
}
