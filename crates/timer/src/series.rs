//! Series timers: every coming broadcast of a title on a channel gets a recording, but not an episode that is recorded
//! or planned already, and not what no tuner is free for.

use crate::{NewTimer, Programme, State, Target, Timer, Timers, World};
use nn_dvb::ChannelId;
use serde_json::ser::{PrettyFormatter, Serializer};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{ErrorKind, Result};
use std::path::Path;

const MOST_RULES: usize = 200;
const LOOK_EVERY: i64 = 3600;
/// Longer than any guide goes back.
const KEPT: i64 = 15 * 86400;
/// So many broadcasts with one long text, and it tells no episode.
const FILLER_FROM: usize = 3;
const MOST_FILLERS: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// Stays the same over restarts.
    pub id: String,
    /// As `series_name` gives it.
    pub title: String,
    pub channel: ChannelId,
    pub created: i64,
    /// Recordings of the series that wait, when they were counted last.
    pub timers: usize,
    /// Broadcasts left out at the last look, for want of a tuner.
    pub conflicts: usize,
    /// Starts of the broadcasts that had a timer. When one has none any more, the user deleted it.
    set: Vec<i64>,
    /// Those of them whose timer the rule made; they go with it.
    made: Vec<i64>,
    /// Marks of long texts that tell no episode.
    fillers: Vec<String>,
    /// Those that are over, and nobody has recorded them.
    missed: Vec<i64>,
    /// All the file says about it.
    raw: Map<String, Value>,
}

/// A recording that is there already.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    pub title: String,
    pub info1: String,
    pub info2: String,
}

/// What came of a look for coming broadcasts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    /// Timers that were set.
    pub added: usize,
    /// More may be to be set, but what is recorded has to be known.
    pub asks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoRule {
    /// The id of the one there is.
    Exists(String),
    TooMany,
    /// Without a title or a channel.
    Nothing,
}

#[derive(Debug, Default)]
pub struct SeriesRules {
    rules: Vec<Rule>,
    /// Entries that cannot be used, and what else the file has.
    odd: Vec<Value>,
    raw: Map<String, Value>,
    /// The file could not be read as a whole; it is kept beside the new one.
    broken: bool,
    changed: bool,
    due: Option<i64>,
}

impl SeriesRules {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Self::parse(&bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(Value::Object(mut raw)) = serde_json::from_str(&String::from_utf8_lossy(bytes)) else {
            return Self { broken: true, ..Self::default() };
        };
        let mut rules = Self::default();
        if let Some(Value::Array(entries)) = raw.remove("rules") {
            for entry in entries {
                match Rule::parse(&entry) {
                    Some(rule) => rules.rules.push(rule),
                    None => rules.odd.push(entry),
                }
            }
        }
        rules.raw = raw;
        rules
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let entries = self.rules.iter().map(Rule::entry).chain(self.odd.iter().cloned()).collect();
        let mut root = self.raw.clone();
        root.insert("rules".into(), Value::Array(entries));
        let mut bytes = Vec::new();
        let mut json = Serializer::with_formatter(&mut bytes, PrettyFormatter::with_indent(b"\t"));
        serde::Serialize::serialize(&root, &mut json).expect("a map with text keys, written to memory");
        bytes.push(b'\n');
        bytes
    }

    /// Writes the file if anything changed.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        if !self.changed {
            return Ok(());
        }
        if self.broken {
            let mut aside = path.as_os_str().to_owned();
            aside.push(".broken");
            std::fs::copy(path, aside)?;
            self.broken = false;
        }
        nn_config::write(path, &self.to_bytes(), 0o644)?;
        self.changed = false;
        Ok(())
    }

    pub fn changed(&self) -> bool {
        self.changed
    }

    pub fn list(&self) -> &[Rule] {
        &self.rules
    }

    pub fn find(&self, title: &str, channel: ChannelId) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.channel == channel && same_series(&rule.title, title))
    }

    /// A new rule for the series a title belongs to, and its id. A `look` for it is due at once.
    pub fn add(&mut self, title: &str, channel: ChannelId, now: i64) -> std::result::Result<String, NoRule> {
        let title = series_name(title);
        if title.is_empty() || channel.0 == 0 {
            return Err(NoRule::Nothing);
        }
        if let Some(rule) = self.find(title, channel) {
            return Err(NoRule::Exists(rule.id.clone()));
        }
        if self.rules.len() >= MOST_RULES {
            return Err(NoRule::TooMany);
        }
        let mut ids = (0u32..).map(|serial| format!("{now:x}{serial:02x}"));
        let id = ids.find(|id| self.rules.iter().all(|rule| rule.id != *id)).unwrap_or_default();
        self.rules.push(Rule::new(&id, title, channel, now));
        self.changed = true;
        self.kick(now, 0);
        Ok(id)
    }

    /// The recordings it made go, too, but not one that runs and not that of the broadcast starting at `keep`.
    /// Broadcasts that are over and nowhere to be found among the recordings.
    pub fn missed(&self) -> impl Iterator<Item = (ChannelId, i64)> {
        self.rules.iter().flat_map(|rule| rule.missed.iter().map(|start| (rule.channel, *start)))
    }

    /// One that was missed is there now, or the viewer does not want it.
    pub fn is_settled(&mut self, channel: ChannelId, start: i64) {
        for rule in self.rules.iter_mut().filter(|rule| rule.channel == channel && rule.missed.contains(&start)) {
            rule.missed.retain(|missed| *missed != start);
            rule.set.push(start);
            self.changed = true;
        }
    }

    pub fn remove(&mut self, id: &str, keep: Option<i64>, timers: &mut Timers) -> bool {
        let Some(at) = self.rules.iter().position(|rule| rule.id == id) else { return false };
        let rule = self.rules.remove(at);
        self.changed = true;
        let goes = |timer: &&Timer| {
            timer.state != State::Running
                && timer.recording().is_some_and(|target| {
                    target.channel == rule.channel
                        && Some(target.epg_start) != keep
                        && rule.made.contains(&target.epg_start)
                })
        };
        let ids: Vec<u32> = timers.list().iter().filter(goes).map(|timer| timer.id).collect();
        for id in ids {
            timers.remove(id);
        }
        true
    }

    /// Timers were set or have gone.
    pub fn count(&mut self, now: i64, timers: &Timers) {
        let waiting = || timers.list().iter().filter(|timer| timer.alarm > now).filter_map(Timer::recording);
        for rule in &mut self.rules {
            rule.timers = waiting().filter(|target| rule.is_for(target)).count();
        }
    }

    /// Look again in `delay` seconds at the latest: 180 after the start, 120 after the guide of a transponder is read,
    /// so that a scan through all of them asks seldom.
    pub fn kick(&mut self, now: i64, delay: i64) {
        self.due = Some(self.due.map_or(now + delay, |due| due.min(now + delay)));
    }

    /// When to call `look`.
    pub fn next(&self) -> Option<i64> {
        self.due
    }

    /// Sets the timers the guide gives for all rules. Without the recordings that are there it only tells whether they
    /// are needed, which is when a timer would be set: a disk that sleeps is not woken every hour.
    pub fn look(
        &mut self,
        now: i64,
        timers: &mut Timers,
        world: &impl World,
        recordings: Option<&[Recorded]>,
    ) -> Looked {
        let mut looked = Looked::default();
        // without the clock every broadcast in the guide is a coming one
        if !timers.is_ready() {
            self.due = Some(now + 60);
            return looked;
        }
        self.due = Some(now + LOOK_EVERY);
        for rule in &mut self.rules {
            let before = (rule.set.clone(), rule.made.clone(), rule.fillers.clone());
            let of_rule = rule.look(now, timers, world, recordings);
            looked.added += of_rule.added;
            looked.asks |= of_rule.asks;
            self.changed |= before != (rule.set.clone(), rule.made.clone(), rule.fillers.clone());
        }
        self.count(now, timers);
        looked
    }
}

impl Rule {
    fn new(id: &str, title: &str, channel: ChannelId, created: i64) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            channel,
            created,
            timers: 0,
            conflicts: 0,
            set: Vec::new(),
            made: Vec::new(),
            fillers: Vec::new(),
            missed: Vec::new(),
            raw: Map::new(),
        }
    }

    fn parse(entry: &Value) -> Option<Self> {
        let raw = entry.as_object()?;
        let text = |key: &str| raw.get(key).and_then(Value::as_str).unwrap_or("");
        let list = |key: &str| raw.get(key).and_then(Value::as_array).into_iter().flatten();
        let times = |key: &str| list(key).filter_map(Value::as_i64).collect();
        let created = raw.get("created").and_then(Value::as_i64).unwrap_or(0);
        let rule = Self {
            set: times("set"),
            made: times("made"),
            fillers: list("generic").filter_map(|text| Some(text.as_str()?.into())).collect(),
            raw: raw.clone(),
            ..Self::new(text("id"), series_name(text("title")), text("channel_id").parse().ok()?, created)
        };
        (!rule.id.is_empty() && !rule.title.is_empty() && rule.channel.0 != 0).then_some(rule)
    }

    fn entry(&self) -> Value {
        let mut raw = self.raw.clone();
        for (key, value) in [
            ("id", json!(self.id)),
            ("title", json!(self.title)),
            ("channel_id", json!(self.channel.to_string())),
            ("created", json!(self.created)),
            ("set", json!(self.set)),
            ("made", json!(self.made)),
            ("generic", json!(self.fillers)),
        ] {
            raw.insert(key.into(), value);
        }
        Value::Object(raw)
    }

    /// A timer of its own may have no title.
    /// How many broadcasts that are over are still looked for.
    pub fn missed(&self) -> usize {
        self.missed.len()
    }

    fn is_for(&self, target: &Target) -> bool {
        target.channel == self.channel
            && (same_series(&target.title, &self.title) || self.set.contains(&target.epg_start))
    }

    fn look(&mut self, now: i64, timers: &mut Timers, world: &impl World, recordings: Option<&[Recorded]>) -> Looked {
        self.set.retain(|&start| start > now - KEPT);
        self.made.retain(|&start| start > now);

        let guide = world.programmes(self.channel);
        let is_of_it =
            |p: &&Programme| p.id != 0 && (p.start > now || p.stop <= now) && same_series(&p.title, &self.title);
        let mut broadcasts: Vec<&Programme> = guide.iter().filter(is_of_it).collect();
        // what is over is only looked for if it does not come again
        broadcasts.sort_by_key(|p| (p.start <= now, p.start));
        let episodes: Vec<Episode> = broadcasts.iter().map(|p| Episode::new(&p.title, &p.info1, &p.info2)).collect();
        let second_titles: BTreeSet<&str> =
            episodes.iter().map(|e| e.info1.as_str()).filter(|t| !t.is_empty()).collect();
        let distinct = second_titles.len() > 1;
        if !distinct {
            self.learn_fillers(&episodes);
        }

        let (mut known, mut taken) = (Vec::new(), Vec::new());
        let mut guides: HashMap<ChannelId, Vec<Programme>> = HashMap::new();
        for timer in timers.list() {
            let Some(target) = timer.recording() else { continue };
            let here = target.channel == self.channel;
            if here {
                taken.push((timer.alarm, timer.stop, target.epg_start));
            }
            let guide = guides.entry(target.channel).or_insert_with(|| world.programmes(target.channel));
            if let Some(p) = planned(guide, target).filter(|p| same_series(&p.title, &self.title)) {
                known.push(Episode::new(&p.title, &p.info1, &p.info2));
            }
        }

        self.conflicts = 0;
        let (mut added, mut asks) = (0, false);
        let missed = std::mem::take(&mut self.missed);
        for (programme, episode) in broadcasts.into_iter().zip(episodes) {
            let (start, stop) = (programme.start, programme.stop);
            // one that was set by hand counts as well, or from before the guide moved the broadcast a little
            let covers = |&(from, to, epg_start): &(i64, i64, i64)| {
                epg_start == start || stop.min(to) - start.max(from) > (stop - start) / 2
            };
            if taken.iter().any(covers) {
                if !self.set.contains(&start) {
                    self.set.push(start);
                }
                continue;
            }
            if self.set.contains(&start) {
                continue;
            }
            let repeats = |known: &Episode| episode.repeats(known, distinct, &self.fillers);
            if known.iter().any(repeats) {
                continue;
            }
            if missed.contains(&start) {
                self.missed.push(start);
                known.push(episode);
                continue;
            }
            let Some(recordings) = recordings else {
                asks = true;
                continue;
            };
            let same = |r: &&Recorded| same_series(&r.title, &self.title);
            if recordings.iter().filter(same).any(|r| repeats(&Episode::new(&r.title, &r.info1, &r.info2))) {
                if start <= now {
                    // the recordings need not be read again for it
                    self.set.push(start);
                }
                continue;
            }
            if start <= now {
                self.missed.push(start);
                known.push(episode);
                continue;
            }
            if !timers.conflicts(start, stop, Some(self.channel), world).is_empty() {
                self.conflicts += 1;
                continue;
            }
            if timers.add(NewTimer::recording(self.channel, programme, now), true, world).is_err() {
                continue;
            }
            self.set.push(start);
            self.made.push(start);
            known.push(episode);
            taken.push((start, stop, start));
            added += 1;
        }
        Looked { added, asks }
    }

    /// One long text on several broadcasts is what a channel writes when it has nothing to say. It is remembered, as
    /// later there may be only two of them to see.
    fn learn_fillers(&mut self, episodes: &[Episode]) {
        let mut shared: HashMap<String, usize> = HashMap::new();
        for episode in episodes.iter().filter(|e| !e.info2.is_empty()) {
            let mark = episode.mark();
            let count = shared.entry(mark.clone()).or_default();
            *count += 1;
            if *count == FILLER_FROM && !self.fillers.contains(&mark) {
                if self.fillers.len() >= MOST_FILLERS {
                    self.fillers.remove(0);
                }
                self.fillers.push(mark);
            }
        }
    }
}

/// The programme a recording is planned for.
fn planned<'a>(guide: &'a [Programme], target: &Target) -> Option<&'a Programme> {
    let same = |p: &&Programme| p.start == target.epg_start;
    // a guide that was read again may have given it another id
    guide.iter().filter(same).find(|p| p.id == target.epg_id).or_else(|| guide.iter().find(same))
}

/// What tells one episode from the next.
struct Episode {
    /// From the title, where it has one.
    number: String,
    info1: String,
    info2: String,
}

impl Episode {
    fn new(title: &str, info1: &str, info2: &str) -> Self {
        Self { number: number_in(title), info1: trim(info1).into(), info2: trim(info2).into() }
    }

    /// The same episode again. Rather one twice than one missed: a broadcast without texts is told from no other.
    /// `distinct`: the broadcasts of the series differ in the second title.
    fn repeats(&self, known: &Self, distinct: bool, fillers: &[String]) -> bool {
        if !self.number.is_empty() && !known.number.is_empty() {
            return self.number == known.number;
        }
        if self.info1 != known.info1 {
            return false;
        }
        if distinct && !self.info1.is_empty() {
            return true;
        }
        !self.info2.is_empty() && self.info2 == known.info2 && !fillers.contains(&self.mark())
    }

    /// The texts in a few letters, to remember them by: FNV-1a, and the file has them.
    fn mark(&self) -> String {
        let bytes = self.info1.bytes().chain(*b"\n").chain(self.info2.bytes());
        let hash = bytes.fold(0xcbf2_9ce4_8422_2325u64, |hash, b| (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        format!("{hash:016x}")
    }
}

fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

fn same_series(a: &str, b: &str) -> bool {
    series_name(a).eq_ignore_ascii_case(series_name(b))
}

/// The number of the episode a title carries, the count of all with it.
fn number_in(title: &str) -> String {
    let title = trim(title);
    let mut number = String::new();
    for c in title[series_name(title).len()..].chars() {
        if c.is_ascii_digit() || (c == '/' && !number.is_empty()) {
            number.push(c);
        }
    }
    number
}

/// The series in the title of a broadcast: without a number in brackets, also that of a season, or "Folge" and a number at the end, which some
/// channels put there. Rules are kept and compared by it.
pub fn series_name(title: &str) -> &str {
    let title = trim(title);
    let mut name = title;
    loop {
        let before = name.len();
        if let Some((head, tail)) = name.rsplit_once('(')
            && !head.is_empty()
            && let Some(number) = tail.strip_suffix(')')
            && !number.is_empty()
            && number.bytes().any(|b| b.is_ascii_digit())
            && number.bytes().all(|b| b.is_ascii_digit() || b"/SE ".contains(&b))
        {
            name = trim(head);
        }
        name = without_episode(name).unwrap_or(name);
        if name.len() == before {
            break;
        }
    }
    if name.is_empty() { title } else { name }
}

fn without_episode(name: &str) -> Option<&str> {
    let head = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if head.len() == name.len() {
        return None;
    }
    let head = trim(head);
    let (series, word) = head.split_at_checked(head.len().checked_sub(5)?)?;
    if series.len() < 2 || !word.eq_ignore_ascii_case("folge") {
        return None;
    }
    let series = trim(series);
    let dash = series.strip_suffix('\u{2013}').filter(|rest| !rest.is_empty());
    Some(trim(dash.or_else(|| series.strip_suffix(['-', ':', ','])).unwrap_or(series)))
}

#[cfg(test)]
mod tests;
