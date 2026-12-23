//! Timeshift: live TV that is held, and what was missed, from the file that is written behind it.

use super::player::Showing;
use super::quick::Order;
use super::{Content, Effect, State};
use crate::films::{self, Film};
use crate::recorder::News;
use nn_config::table;
use nn_dvb::ChannelId;
use nn_record::MovieInfo;
use nn_record::timeshift::{Event, Live, Orders, Rules, Stop, Timeshift};
use nn_ui::{Answer as Choice, Colour};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Timers have smaller numbers.
const FIRST: u32 = 1 << 31;
/// The first press on the key that leads back.
const BACK: Duration = Duration::from_secs(60);
/// So near to the end it is live TV again.
pub(super) const AT_END: Duration = Duration::from_secs(5);

/// Whether a recording is none, but the timeshift.
pub fn is_shift(recording: u32) -> bool {
    recording >= FIRST
}

/// The file that is written while its channel is on.
#[derive(Clone, Debug)]
pub(super) struct Tape {
    pub path: PathBuf,
    /// When its beginning was on the air, also on the clock.
    pub since: Instant,
    clock: i64,
    /// It gets no longer, and goes when the viewer leaves it.
    pub is_left_over: bool,
    /// The programme that is on, by its times.
    programme: (i64, i64),
}

impl Tape {
    pub fn new(path: PathBuf, clock: i64) -> Self {
        Self { path, since: Instant::now(), clock, is_left_over: false, programme: (0, 0) }
    }

    fn time_of(&self, place: Duration) -> i64 {
        self.clock + place.as_secs() as i64
    }
}

struct Run {
    id: u32,
    channel: ChannelId,
    tape: Option<Tape>,
}

#[derive(Clone, Copy)]
struct Held {
    since: Instant,
    /// The picture was so far behind the air.
    behind: Duration,
}

/// Where the player begins.
#[derive(Clone, Copy, Debug)]
enum Entry {
    /// Where live TV was held; true if it is to stand there.
    Held(bool),
    Back(Duration),
}

#[derive(Default)]
pub(super) struct Shift {
    rules: Timeshift,
    run: Option<Run>,
    count: u32,
    held: Option<Held>,
    /// It was held, and went on from there.
    is_behind: bool,
    /// The viewer waits for the file.
    entry: Option<Entry>,
}

impl Shift {
    pub fn set_rules(&mut self, rules: Rules) {
        self.rules.set_rules(rules);
    }

    /// Another picture comes.
    pub fn forget_held(&mut self) {
        (self.held, self.is_behind, self.entry) = (None, false, None);
    }

    pub fn wake_at(&self) -> Option<Instant> {
        self.rules.wake_at()
    }

    pub fn channel_of(&self, recording: u32) -> Option<ChannelId> {
        self.run.as_ref().filter(|run| run.id == recording).map(|run| run.channel)
    }
    #[cfg(test)]
    pub fn run_tape(&mut self) -> Option<&mut Tape> {
        self.run.as_mut()?.tape.as_mut()
    }
}

impl State {
    // --- live TV ---

    /// Holds the picture while the file goes on, or lets it run again.
    pub(super) fn hold_live(&mut self) -> Vec<Effect> {
        if self.shift.held.is_some() {
            return self.go_on_live();
        }
        let held = Held { since: Instant::now(), behind: Duration::ZERO };
        if self.stream.as_ref().is_some_and(super::streams::Stream::is_open) {
            self.shift.held = Some(held);
            return vec![Effect::Film(films::Order::Speed(0))];
        }
        if self.playing.is_none() {
            return Vec::new();
        }
        if !self.settings.get(table::TIMESHIFT_PAUSE) {
            return self.watch_tape(Entry::Back(Duration::ZERO));
        }
        self.shift.held = Some(held);
        let mut effects = vec![Effect::Hold];
        effects.extend(self.want_tape());
        effects
    }

    /// The picture stands, so far behind the air; None if it cannot be held.
    pub fn live_held(&mut self, behind: Option<Duration>) -> Vec<Effect> {
        match (behind, &mut self.shift.held) {
            (Some(behind), Some(held)) => {
                held.behind = behind;
                Vec::new()
            }
            (None, Some(_)) => self.watch_tape(Entry::Held(true)),
            _ => Vec::new(),
        }
    }

    fn go_on_live(&mut self) -> Vec<Effect> {
        let Some(held) = self.shift.held else { return Vec::new() };
        if self.stream.is_some() {
            (self.shift.held, self.shift.is_behind) = (None, true);
            return vec![Effect::Film(films::Order::Speed(1))];
        }
        vec![Effect::GoOn(held.since.elapsed() + held.behind)]
    }

    /// Whether the picture runs again by itself. If not, it is in the file.
    pub fn live_goes_on(&mut self, does: bool) -> Vec<Effect> {
        if does {
            (self.shift.held, self.shift.is_behind) = (None, true);
            return Vec::new();
        }
        self.watch_tape(Entry::Held(false))
    }

    /// To what is on the air now. None if that is on the screen.
    pub(super) fn catch_up(&mut self) -> Option<Vec<Effect>> {
        if self.shift.held.is_none() && !self.shift.is_behind {
            return None;
        }
        self.shift.forget_held();
        let mut effects = if self.stream.is_some() { self.reopen_stream() } else { vec![Effect::CatchUp] };
        effects.extend(self.show_info());
        Some(effects)
    }

    pub(super) fn is_held(&self) -> bool {
        self.shift.held.is_some()
    }

    /// A minute back in what there is of the channel.
    pub(super) fn go_back_in_time(&mut self) -> Vec<Effect> {
        if !self.has_tape() {
            return Vec::new();
        }
        let held = self.shift.held.map_or(Duration::ZERO, |held| held.since.elapsed() + held.behind);
        self.watch_tape(Entry::Back(held + BACK))
    }

    // --- the file ---

    pub(super) fn has_tape(&self) -> bool {
        self.playing.is_some() && self.tape().is_some()
    }

    /// Of the channel that is on; a recording serves as well.
    fn tape(&self) -> Option<Tape> {
        let channel = self.current()?;
        let shift = self.shift.run.as_ref().filter(|run| run.channel == channel).and_then(|run| run.tape.as_ref());
        shift.or_else(|| self.schedule.as_ref()?.tape_of(channel)).cloned()
    }

    fn want_tape(&mut self) -> Vec<Effect> {
        self.shift_event(Event::Wanted)
    }

    fn watch_tape(&mut self, entry: Entry) -> Vec<Effect> {
        match self.tape() {
            Some(tape) => self.open_tape(tape, entry),
            None => {
                self.shift.entry = Some(entry);
                self.want_tape()
            }
        }
    }

    fn open_tape(&mut self, mut tape: Tape, entry: Entry) -> Vec<Effect> {
        let written = tape.since.elapsed();
        let (start, stands) = match (entry, self.shift.held) {
            (Entry::Back(by), _) => (written.saturating_sub(by), false),
            (Entry::Held(stands), Some(held)) => (written.saturating_sub(held.since.elapsed() + held.behind), stands),
            (Entry::Held(stands), None) => (written, stands),
        };
        let info = self.programme_on_tape(&mut tape, start).unwrap_or_default();
        let audio = self.playing.as_ref().and_then(|playing| playing.audio);
        let address = tape.path.to_string_lossy().into_owned();
        let film = Film { address, start, growing: true, audio, ..Film::default() };
        self.films += 1;
        self.layers.clear();
        let (title, path) = (info.title.clone(), tape.path.clone());
        let effects = self.begin_film(title, Some(path), info, film);
        if let Some(film) = &mut self.film {
            film.put_on(tape, stands);
        }
        effects
    }

    /// The programme at this place, if it is another one than before.
    pub(super) fn programme_on_tape(&self, tape: &mut Tape, place: Duration) -> Option<MovieInfo> {
        let time = tape.time_of(place);
        if (tape.programme.0..tape.programme.1).contains(&time) {
            return None;
        }
        let channel = self.current()?;
        let list = self.programmes.list(channel);
        let entry = list.iter().find(|entry| (entry.start..entry.end()).contains(&time));
        let Some(entry) = entry else {
            // it may come later
            tape.programme = (time, time + 60);
            let name = self.lists.channel(channel).map_or("", |channel| channel.display_name());
            return Some(MovieInfo { title: name.to_owned(), ..MovieInfo::default() });
        };
        tape.programme = (entry.start, entry.end());
        let texts = self.programmes.event(entry).map(|event| self.programmes.texts(&event));
        let (subtitle, description) = texts.unwrap_or_default();
        Some(MovieInfo { title: entry.title.clone(), subtitle, description, ..MovieInfo::default() })
    }

    // --- the recording behind it ---

    fn shift_event(&mut self, event: Event) -> Vec<Effect> {
        let watched = self.film.as_ref().and_then(Showing::tape);
        let channel = match watched {
            Some(_) => self.current(),
            None => self.playing.as_ref().map(|playing| playing.channel),
        };
        let run = self.shift.run.as_ref().and_then(|run| run.tape.as_ref());
        let live = Live {
            at: Instant::now(),
            channel,
            live: self.playing.is_some() && !self.has_page() && !self.is_away() && !self.is_in_standby(),
            recorded: channel.is_some_and(|channel| self.recorded(channel)),
            watched: watched.zip(run).is_some_and(|(watched, run)| watched.path == run.path),
        };
        let Orders { stop, start } = self.shift.rules.handle(event, &live);
        let mut effects = Vec::new();
        if let Some((how, run)) = stop.and_then(|how| Some((how, self.shift.run.take()?))) {
            effects.push(match how {
                Stop::Discard => Effect::DiscardRecording(run.id),
                Stop::PlayOut => {
                    self.film.iter_mut().for_each(Showing::leave_over);
                    Effect::StopRecording(run.id)
                }
            });
        }
        if let Some(channel) = start {
            self.shift.count += 1;
            let id = FIRST + self.shift.count;
            self.shift.run = Some(Run { id, channel, tape: None });
            self.shift.rules.started(channel, live.at);
            effects.push(Effect::Record(id, channel));
        }
        effects
    }

    /// The channel that was looked for is there.
    pub(super) fn shift_zapped(&mut self) -> Vec<Effect> {
        self.shift_event(Event::Zapped)
    }

    pub(super) fn shift_not_zapped(&mut self) {
        self.shift_event(Event::ZapFailed);
    }

    pub(super) fn shift_due(&mut self) -> Vec<Effect> {
        self.shift_event(Event::Tick)
    }

    /// Something else plays from now on, or nothing.
    pub(super) fn end_shift(&mut self) -> Vec<Effect> {
        self.shift.forget_held();
        self.shift_event(Event::Stop)
    }

    /// Somebody needs its drive. A viewer who watches it gets live TV.
    pub fn stop_shift(&mut self) -> Vec<Effect> {
        let watched = self.film.as_ref().is_some_and(|film| film.tape().is_some());
        let mut effects = if watched { self.leave_film() } else { Vec::new() };
        effects.extend(self.end_shift());
        effects
    }

    /// Something more important has its tuner.
    pub fn shift_lost(&mut self) -> Vec<Effect> {
        self.shift_event(Event::Broke)
    }

    pub(super) fn shift_recorded(&mut self, channel: ChannelId, begins: bool) -> Vec<Effect> {
        self.shift_event(if begins { Event::RecordingStarted(channel) } else { Event::RecordingEnded(channel) })
    }

    pub(super) fn shift_news(&mut self, news: News) -> Vec<Effect> {
        let clock = self.moment.now;
        let is_ours = |id: u32| self.shift.channel_of(id).is_some();
        match news {
            News::Started(id, path) | News::Moved(id, path) if is_ours(id) => {
                let Some(run) = &mut self.shift.run else { return Vec::new() };
                let tape = run.tape.insert(Tape::new(path, clock)).clone();
                let entry = self.shift.entry.take();
                entry.map(|entry| self.open_tape(tape, entry)).unwrap_or_default()
            }
            News::Broke(id) if is_ours(id) => self.shift_event(Event::Broke),
            News::Failed(id, why) if is_ours(id) => {
                println!("[timeshift] {why}");
                let waited = self.shift.held.is_some() || self.shift.entry.is_some();
                self.shift_event(Event::Kept);
                self.shift.run = None;
                if !waited {
                    return Vec::new();
                }
                self.shift.forget_held();
                let mut effects = vec![Effect::CatchUp];
                let text = format!("{}\n{why}", self.text("recording.failed"));
                effects.extend(self.tell(&text));
                effects
            }
            _ => Vec::new(),
        }
    }

    // --- keeping it ---

    /// Whether to record from its beginning. None if there is no timeshift of the channel.
    pub(super) fn ask_to_keep_shift(&mut self) -> Option<Vec<Effect>> {
        let channel = self.current()?;
        self.shift.run.as_ref().filter(|run| run.channel == channel && run.tape.is_some())?;
        let choices = vec![
            Choice::new(self.text("messagebox.yes")).on(Colour::Green),
            Choice::new(self.text("messagebox.no")).on(Colour::Red),
            Choice::new(self.text("messagebox.cancel")).leaving(),
        ];
        let text = self.text("recording.timeshift_from_start");
        let screen = self.dialog(self.text("mainmenu.recording"), text, choices, 0);
        let (order, other) = (Order::KeepShift(true), Some(Box::new(Order::KeepShift(false))));
        Some(self.push(Content::Ask { screen, order, other }))
    }

    pub(super) fn keep_shift(&mut self, from_start: bool) -> Vec<Effect> {
        let Some(run) = &self.shift.run else { return self.record_channel(true) };
        let (from, channel) = (run.id, run.channel);
        let to = self.add_recording(channel);
        to.map(|to| Effect::KeepShift { from, to, from_start }).into_iter().collect()
    }

    /// It is a recording now, unless there is a reason why not.
    pub fn shift_kept(&mut self, id: u32, kept: Result<PathBuf, String>) -> Vec<Effect> {
        match kept {
            Ok(path) => {
                self.shift_event(Event::Kept);
                let tape = self.shift.run.take().and_then(|run| run.tape);
                let tape = tape.map(|tape| Tape { path, ..tape });
                self.recording_runs(id, tape)
            }
            Err(why) => {
                println!("[timeshift] not kept: {why}");
                self.begin_recording(id)
            }
        }
    }
}
