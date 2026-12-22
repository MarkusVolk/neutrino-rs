use crate::Pts;
use std::collections::VecDeque;
use std::time::Duration;

/// Something further ahead belongs to another time, after a jump of the clock.
const AHEAD_MAX: Duration = Duration::from_secs(40);
/// Showing it takes a moment as well.
const EARLY: Duration = Duration::from_millis(20);
/// Pictures are large; no sender is so far ahead.
const WAITING_MAX: usize = 64;

/// What to show from a time on; None clears the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cue<T> {
    /// At once without one.
    pub start: Option<Pts>,
    /// It goes away by itself after this, if nothing follows.
    pub timeout: Option<Duration>,
    pub show: Option<T>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change<T> {
    Show(T),
    Clear,
}

/// Keeps cues until their time. The caller says what the clock of the programme shows.
#[derive(Debug)]
pub struct Schedule<T> {
    waiting: VecDeque<Cue<T>>,
    visible: bool,
    until: Option<Pts>,
    /// For a sender whose subtitles come too early.
    pub delay: Duration,
}

impl<T> Default for Schedule<T> {
    fn default() -> Self {
        Self { waiting: VecDeque::new(), visible: false, until: None, delay: Duration::ZERO }
    }
}

impl<T> Schedule<T> {
    pub fn push(&mut self, mut cue: Cue<T>, now: Pts) {
        let start = *cue.start.get_or_insert(now);
        if start.since(now) > ticks(AHEAD_MAX) {
            return;
        }
        // the clock jumped back, or it is a more complete version of the same
        while self.waiting.back().and_then(|last| last.start).is_some_and(|last| last.since(start) >= 0) {
            self.waiting.pop_back();
        }
        if self.waiting.len() == WAITING_MAX {
            self.waiting.pop_front();
        }
        self.waiting.push_back(cue);
    }

    /// What changes now. Of several that are due only the last one counts.
    pub fn due(&mut self, now: Pts) -> Option<Change<T>> {
        let mut last = None;
        while let Some(cue) = self.waiting.pop_front_if(|cue| wait(cue, now, self.delay) <= ticks(EARLY)) {
            last = Some(cue);
        }
        if let Some(cue) = last {
            self.until = cue.start.zip(cue.timeout).map(|(start, time)| start.plus(time + self.delay));
            if let Some(show) = cue.show
                && self.until.is_none_or(|until| until.since(now) > 0)
            {
                self.visible = true;
                return Some(Change::Show(show));
            }
            return self.clear();
        }
        self.until.filter(|until| until.since(now) <= 0).and_then(|_| self.clear())
    }

    fn clear(&mut self) -> Option<Change<T>> {
        self.until = None;
        std::mem::take(&mut self.visible).then_some(Change::Clear)
    }

    /// How long nothing will change, None for ever.
    pub fn next(&self, now: Pts) -> Option<Duration> {
        let cue = self.waiting.front().map(|cue| wait(cue, now, self.delay) - ticks(EARLY));
        let end = self.until.map(|until| until.since(now));
        let next = [cue, end].into_iter().flatten().min()?;
        // rounded up, or the caller would come a little too early again and again
        Some(Duration::from_micros((next.max(0) as u64 * 100).div_ceil(9)))
    }

    /// After a zap or a jump: forgets what waits. Clear if something is on the screen.
    pub fn reset(&mut self) -> Option<Change<T>> {
        self.waiting.clear();
        self.clear()
    }
}

fn wait<T>(cue: &Cue<T>, now: Pts, delay: Duration) -> i64 {
    cue.start.map_or(0, |start| start.since(now)) + ticks(delay)
}

fn ticks(time: Duration) -> i64 {
    (time.as_micros() * 9 / 100) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 90_000;

    fn at(seconds: u64) -> Pts {
        Pts::new(seconds * SECOND)
    }

    fn cue(start: u64, timeout: u64, show: &'static str) -> Cue<&'static str> {
        let show = Some(show).filter(|show| !show.is_empty());
        Cue { start: Some(at(start)), timeout: Some(Duration::from_secs(timeout)), show }
    }

    #[test]
    fn shown_and_hidden_in_time() {
        let mut schedule = Schedule::default();
        schedule.push(cue(10, 5, "a"), at(8));
        schedule.push(cue(20, 5, "b"), at(8));
        schedule.push(cue(22, 5, ""), at(8));
        assert_eq!((schedule.due(at(8)), schedule.next(at(8))), (None, Some(Duration::from_millis(1980))));
        assert_eq!(schedule.due(Pts::new(10 * SECOND - 1800)), Some(Change::Show("a")));
        assert_eq!((schedule.due(at(11)), schedule.next(at(11))), (None, Some(Duration::from_secs(4))));
        assert_eq!((schedule.due(at(15)), schedule.due(at(16))), (Some(Change::Clear), None));
        assert_eq!((schedule.due(at(20)), schedule.due(at(22))), (Some(Change::Show("b")), Some(Change::Clear)));
        assert_eq!((schedule.due(at(30)), schedule.next(at(30))), (None, None));
    }

    #[test]
    fn late_and_far_ones() {
        let mut schedule = Schedule::default();
        // only the last of those that are due, and not if it is over already
        schedule.push(cue(10, 5, "a"), at(8));
        schedule.push(cue(11, 5, "b"), at(8));
        assert_eq!(schedule.due(at(12)), Some(Change::Show("b")));
        schedule.push(cue(13, 2, "c"), at(12));
        assert_eq!(schedule.due(at(20)), Some(Change::Clear));
        schedule.push(cue(61, 5, "far"), at(20));
        assert_eq!(schedule.next(at(20)), None);
        // one without a time comes at once
        schedule.push(Cue { start: None, timeout: None, show: Some("now") }, at(20));
        assert_eq!((schedule.due(at(20)), schedule.next(at(20))), (Some(Change::Show("now")), None));
        assert_eq!((schedule.reset(), schedule.reset()), (Some(Change::Clear), None));
    }

    #[test]
    fn replaced_and_delayed() {
        let mut schedule = Schedule { delay: Duration::from_secs(1), ..Default::default() };
        schedule.push(cue(10, 5, "part"), at(8));
        schedule.push(cue(10, 5, "whole"), at(8));
        assert_eq!((schedule.due(at(10)), schedule.due(at(11))), (None, Some(Change::Show("whole"))));
        assert_eq!((schedule.due(at(15)), schedule.due(at(16))), (None, Some(Change::Clear)));
        // over the end of the clock
        schedule.delay = Duration::ZERO;
        let end = Pts::new(0x1_ffff_ffff);
        schedule.push(Cue { start: Some(Pts::new(90)), timeout: None, show: Some("next") }, end);
        assert_eq!(schedule.due(Pts::new(100)), Some(Change::Show("next")));
    }
}
