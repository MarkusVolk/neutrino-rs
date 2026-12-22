//! When a timeshift starts and ends, and what is left of the last run. It is written by `Recording`.

use crate::names::{TIMESHIFT, with_suffix};
use crate::recording::settle;
use nn_dvb::ChannelId;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Result};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Beside a file that has the name of a timeshift but is a recording: one line with the name it is to get.
pub(crate) const KEEP: &str = ".keep";

/// One that broke sooner would do so again.
const WORTH_ANOTHER: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// How long after a zap it starts by itself, if at all.
    pub auto: Option<Duration>,
    /// Then a new one begins.
    pub limit: Duration,
}

/// What the program knows at the moment.
#[derive(Clone, Copy, Debug)]
pub struct Live {
    pub at: Instant,
    /// The channel on the screen; None while a zap is under way.
    pub channel: Option<ChannelId>,
    /// Television or radio is on the screen, not standby, a game, the audio player or an HbbTV application.
    pub live: bool,
    /// The channel is being recorded.
    pub recorded: bool,
    /// Somebody plays the timeshift.
    pub watched: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The channel is there.
    Zapped,
    ZapFailed,
    /// The viewer pressed pause or rewind.
    Wanted,
    /// Every few seconds, and at `Timeshift::wake_at`.
    Tick,
    /// `Recording::status` has an end.
    Broke,
    RecordingStarted(ChannelId),
    RecordingEnded(ChannelId),
    /// `Recording::keep` made a recording of it.
    Kept,
    /// The viewer ended it, or standby comes.
    Stop,
}

/// What is to be done, the stop before the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orders {
    pub stop: Option<Stop>,
    /// The answer is `started` or nothing.
    pub start: Option<ChannelId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Its files go.
    Discard,
    /// The player plays the file to its end and deletes it then.
    PlayOut,
}

/// There is one timeshift at most. It is no timer, does not count as a recording and gives its tuner to whoever needs it.
#[derive(Clone, Debug, Default)]
pub struct Timeshift {
    rules: Rules,
    due: Option<Instant>,
    running: Option<(ChannelId, Instant)>,
}

impl Timeshift {
    pub fn new(rules: Rules) -> Self {
        Self { rules, ..Default::default() }
    }

    pub fn set_rules(&mut self, rules: Rules) {
        self.rules = rules;
    }

    pub fn channel(&self) -> Option<ChannelId> {
        self.running.map(|(channel, _)| channel)
    }

    /// An order to start was carried out.
    pub fn started(&mut self, channel: ChannelId, at: Instant) {
        self.running = Some((channel, at));
    }

    /// When the next `Tick` matters.
    pub fn wake_at(&self) -> Option<Instant> {
        let end = self.running.map(|(_, since)| since + self.rules.limit);
        self.due.into_iter().chain(end).min()
    }

    pub fn handle(&mut self, event: Event, now: &Live) -> Orders {
        let mut orders = Orders::default();
        match event {
            Event::Zapped => {
                // also when the player comes back while a recording has taken its place
                if self.running.is_some_and(|(channel, _)| now.recorded || now.channel != Some(channel)) {
                    orders.stop = self.stop(Stop::Discard);
                }
                self.arm(now);
            }
            Event::ZapFailed => self.due = None,
            Event::Wanted => return self.start(now),
            Event::Tick => {
                if self.running.is_some_and(|(_, since)| now.at >= since + self.rules.limit) {
                    orders.stop = self.end(now);
                } else if self.due.is_some_and(|due| now.at >= due) {
                    self.due = None;
                    if now.live {
                        return self.start(now);
                    }
                }
            }
            Event::Broke => {
                let again = self.running.is_some_and(|(_, since)| now.at > since + WORTH_ANOTHER);
                if again {
                    orders.stop = self.end(now);
                } else {
                    orders.stop = self.stop(if now.watched { Stop::PlayOut } else { Stop::Discard });
                }
            }
            Event::RecordingStarted(channel) => {
                if self.channel() == Some(channel) && !now.watched {
                    orders.stop = self.stop(Stop::Discard);
                }
            }
            Event::RecordingEnded(channel) => {
                // it kept one from starting
                if now.channel == Some(channel) && self.running.is_none() {
                    self.arm(now);
                }
            }
            Event::Kept => (self.running, self.due) = (None, None),
            Event::Stop => orders.stop = self.stop(Stop::Discard),
        }
        orders
    }

    fn start(&mut self, now: &Live) -> Orders {
        self.due = None;
        let mut orders = Orders::default();
        let Some(channel) = now.channel.filter(|_| !now.recorded) else { return orders };
        if self.channel() != Some(channel) {
            orders.stop = self.stop(Stop::Discard);
            orders.start = Some(channel);
        }
        orders
    }

    /// It ends by itself. If nobody watches, a new one follows; else the way back to live TV brings it.
    fn end(&mut self, now: &Live) -> Option<Stop> {
        if now.watched {
            return self.stop(Stop::PlayOut);
        }
        let stop = self.stop(Stop::Discard);
        self.arm(now);
        stop
    }

    fn stop(&mut self, how: Stop) -> Option<Stop> {
        self.due = None;
        self.running.take().map(|_| how)
    }

    fn arm(&mut self, now: &Live) {
        self.due = self.rules.auto.filter(|_| now.live).map(|wait| now.at + wait);
    }
}

/// At the start of the program: what the last run left. A timeshift goes, a recording with a note gets its name; the
/// answer has these. One that cannot get it now, as its drive is not there, stays with its note.
pub fn clean(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut names = Vec::new();
    match fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries {
                names.push(entry?.file_name());
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut kept = Vec::new();
    let mut waiting = Vec::new();
    for name in &names {
        let Some(base) = name.as_bytes().strip_suffix(KEEP.as_bytes()).filter(|base| !base.is_empty()) else {
            continue;
        };
        let base = dir.join(OsStr::from_bytes(base));
        let ts = with_suffix(&base, ".ts");
        if fs::symlink_metadata(&ts).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            let _ = fs::remove_file(dir.join(name));
            continue;
        }
        let note = fs::read(dir.join(name)).unwrap_or_default();
        let to = PathBuf::from(std::ffi::OsString::from_vec(
            note.split(|&b| b == b'\n').next().unwrap_or_default().to_vec(),
        ));
        match to.is_absolute().then(|| settle(&base, &to)) {
            Some(Ok(to)) => kept.push(with_suffix(&to, ".ts")),
            _ => waiting.push(base),
        }
    }
    for name in names {
        let base = [".ts", ".xml"].iter().find_map(|end| name.as_bytes().strip_suffix(end.as_bytes()));
        if let Some(base) = base.filter(|base| base.ends_with(TIMESHIFT.as_bytes()) && base.len() > TIMESHIFT.len())
            && !waiting.contains(&dir.join(OsStr::from_bytes(base)))
        {
            let _ = fs::remove_file(dir.join(name));
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dir;

    const ONE: ChannelId = ChannelId(1);
    const TWO: ChannelId = ChannelId(2);
    const DISCARD: Orders = Orders { stop: Some(Stop::Discard), start: None };
    const PLAY_OUT: Orders = Orders { stop: Some(Stop::PlayOut), start: None };
    const NOTHING: Orders = Orders { stop: None, start: None };

    fn start(channel: ChannelId) -> Orders {
        Orders { stop: None, start: Some(channel) }
    }

    struct Test {
        shift: Timeshift,
        now: Live,
    }

    impl Test {
        fn new(auto: u64) -> Self {
            let auto = (auto > 0).then(|| Duration::from_secs(auto));
            let shift = Timeshift::new(Rules { auto, limit: Duration::from_secs(4 * 3600) });
            let now = Live { at: Instant::now(), channel: Some(ONE), live: true, recorded: false, watched: false };
            Self { shift, now }
        }

        fn running(auto: u64) -> Self {
            let mut test = Self::new(auto);
            assert_eq!(test.send(Event::Wanted), start(ONE));
            test.shift.started(ONE, test.now.at);
            test
        }

        fn send(&mut self, event: Event) -> Orders {
            self.shift.handle(event, &self.now)
        }

        fn wait(&mut self, seconds: u64) -> Orders {
            self.now.at += Duration::from_secs(seconds);
            self.send(Event::Tick)
        }
    }

    #[test]
    fn it_starts_by_itself_after_a_zap() {
        let mut test = Test::new(10);
        assert_eq!(
            (test.send(Event::Zapped), test.wait(9), test.wait(1), test.wait(9)),
            (NOTHING, NOTHING, start(ONE), NOTHING)
        );
        let mut test = Test::new(0);
        assert_eq!((test.send(Event::Zapped), test.shift.wake_at()), (NOTHING, None));
        let mut test = Test::new(10);
        test.send(Event::Zapped);
        test.send(Event::ZapFailed);
        assert_eq!(test.wait(20), NOTHING);
    }

    #[test]
    fn not_by_itself_away_from_live_tv() {
        let mut test = Test::new(10);
        test.now.live = false;
        test.send(Event::Zapped);
        assert_eq!(test.shift.wake_at(), None);
        test.now.live = true;
        test.send(Event::Zapped);
        test.now.live = false;
        assert_eq!(test.wait(10), NOTHING);
        // a zap is under way when the time comes
        test.now.live = true;
        test.send(Event::Zapped);
        test.now.channel = None;
        assert_eq!(test.wait(10), NOTHING);
    }

    #[test]
    fn a_recording_of_the_channel_serves_as_well() {
        let mut test = Test::new(10);
        test.now.recorded = true;
        assert_eq!(test.send(Event::Wanted), NOTHING);
        test.now.recorded = false;
        assert_eq!((test.send(Event::RecordingEnded(TWO)), test.shift.wake_at()), (NOTHING, None));
        assert_eq!((test.send(Event::RecordingEnded(ONE)), test.wait(10)), (NOTHING, start(ONE)));
    }

    #[test]
    fn a_recording_takes_its_place() {
        let mut test = Test::running(0);
        assert_eq!(test.send(Event::RecordingStarted(TWO)), NOTHING);
        test.now.watched = true;
        assert_eq!(test.send(Event::RecordingStarted(ONE)), NOTHING);
        // back from the player
        (test.now.watched, test.now.recorded) = (false, true);
        assert_eq!(test.send(Event::Zapped), DISCARD);
        let mut test = Test::running(0);
        assert_eq!((test.send(Event::RecordingStarted(ONE)), test.shift.channel()), (DISCARD, None));
    }

    #[test]
    fn a_zap_ends_it() {
        let mut test = Test::running(10);
        assert_eq!((test.send(Event::Zapped), test.shift.channel()), (NOTHING, Some(ONE)));
        assert_eq!(test.wait(10), NOTHING);
        test.now.channel = Some(TWO);
        assert_eq!((test.send(Event::Zapped), test.wait(10)), (DISCARD, start(TWO)));
        // one that a zap left behind
        let mut test = Test::running(0);
        test.now.channel = Some(TWO);
        assert_eq!(test.send(Event::Wanted), Orders { stop: Some(Stop::Discard), start: Some(TWO) });
    }

    #[test]
    fn it_gets_too_old() {
        let mut test = Test::running(10);
        assert_eq!(test.shift.wake_at(), Some(test.now.at + Duration::from_secs(4 * 3600)));
        assert_eq!((test.wait(4 * 3600 - 1), test.wait(1), test.wait(10)), (NOTHING, DISCARD, start(ONE)));
        let mut test = Test::running(10);
        test.now.watched = true;
        assert_eq!((test.wait(4 * 3600), test.wait(10)), (PLAY_OUT, NOTHING));
    }

    #[test]
    fn it_breaks() {
        let mut test = Test::running(10);
        test.now.at += Duration::from_secs(60);
        assert_eq!((test.send(Event::Broke), test.wait(10)), (DISCARD, NOTHING));
        let mut test = Test::running(10);
        test.now.at += Duration::from_secs(61);
        assert_eq!((test.send(Event::Broke), test.wait(10)), (DISCARD, start(ONE)));
        let mut test = Test::running(10);
        test.now.watched = true;
        assert_eq!(test.send(Event::Broke), PLAY_OUT);
    }

    #[test]
    fn kept_or_stopped() {
        let mut test = Test::running(10);
        assert_eq!((test.send(Event::Kept), test.shift.channel()), (NOTHING, None));
        let mut test = Test::running(10);
        assert_eq!((test.send(Event::Stop), test.send(Event::Stop)), (DISCARD, NOTHING));
    }

    #[test]
    fn left_over_from_the_last_run() {
        let dir = Dir::new("clean");
        let to = dir.path("movies");
        fs::create_dir(&to).unwrap();
        let file = |name: &str, text: &str| fs::write(dir.path(name), text).unwrap();
        for name in ["a_temp.ts", "a_temp.xml", "b_temp.ts", "b_temp.xml", "c_temp.ts", "d_temp.ts", "e.ts", "_temp.ts"]
        {
            file(name, name);
        }
        file("b_temp.keep", &format!("{}/B\n", to.display()));
        // its drive is not there; the old program deletes such a recording
        file("c_temp.keep", "/nonexistent/C\n");
        file("d_temp.keep", "");
        file("f_temp.keep", "/x\n");
        fs::write(to.join("B.ts"), "other").unwrap();
        assert_eq!(clean(&dir.path("")).unwrap(), [to.join("B_002.ts")]);
        assert_eq!(dir.names(), ["_temp.ts", "c_temp.keep", "c_temp.ts", "d_temp.keep", "d_temp.ts", "e.ts", "movies"]);
        assert_eq!(fs::read(to.join("B_002.ts")).unwrap(), b"b_temp.ts");
        assert_eq!(fs::read(to.join("B_002.xml")).unwrap(), b"b_temp.xml");
        assert!(clean(&dir.path("none")).unwrap().is_empty());
    }
}
