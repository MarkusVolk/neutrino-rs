//! What is remembered from one zap to the next, and in files over the end of the program.
//! Formats: docs/contracts/files.md, sections 1.4, 1.5 and 2.6.

use crate::options::FILE as ZAPIT;
use crate::{ChannelId, Error, Lists, Result};
use nn_config::KeyValues;
use std::collections::{BTreeMap, VecDeque};
use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

const AUDIO: &str = "audio.conf";
const VOLUME: &str = "volume.conf";

/// The channels to begin with next time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastChannels {
    /// Whether they are written at all.
    pub save: bool,
    /// Radio was on, not television.
    pub radio_mode: bool,
    pub tv: Option<ChannelId>,
    pub radio: Option<ChannelId>,
    pub current: Option<ChannelId>,
    /// The last one that was no web channel.
    pub broadcast: Option<ChannelId>,
}

impl LastChannels {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(ZAPIT);
        Ok(Self::read(&KeyValues::load(&path).map_err(|e| Error::io(path, e))?.unwrap_or_default()))
    }

    fn read(file: &KeyValues) -> Self {
        // the old program writes the ids as signed numbers
        let channel = |name| {
            let id = file.get(name).and_then(|text| text.trim().parse::<i64>().ok());
            id.filter(|&id| id != 0).map(|id| ChannelId(id as u64))
        };
        Self {
            save: file.get("saveLastChannel").is_none_or(|text| !matches!(text.trim(), "false" | "0")),
            radio_mode: file.get("lastChannelMode").is_some_and(|text| text.trim() == "1"),
            tv: channel("lastChannelTV"),
            radio: channel("lastChannelRadio"),
            current: channel("lastChannel"),
            broadcast: channel("lastOTAChannel"),
        }
    }

    /// To be called for each channel that is on; a radio channel is the last of its own mode.
    pub fn store(&mut self, channel: ChannelId, radio: bool) {
        self.radio_mode = radio;
        *(if radio { &mut self.radio } else { &mut self.tv }) = Some(channel);
        self.current = Some(channel);
        if !channel.is_web() {
            self.broadcast = Some(channel);
        }
    }

    /// Changes only these keys of zapit.conf.
    pub fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(ZAPIT);
        let old = KeyValues::load(&path).map_err(|e| Error::io(&path, e))?;
        let mut file = old.clone().unwrap_or_default();
        file.set("saveLastChannel", if self.save { "true" } else { "false" });
        if self.save {
            file.set("lastChannelMode", if self.radio_mode { "1" } else { "0" });
            let list = [
                ("lastChannelTV", self.tv),
                ("lastChannelRadio", self.radio),
                ("lastChannel", self.current),
                ("lastOTAChannel", self.broadcast),
            ];
            for (name, channel) in list {
                file.set(name, &channel.map_or(0, |id| id.0 as i64).to_string());
            }
        }
        if old.as_ref() == Some(&file) {
            return Ok(());
        }
        file.save(&path).map_err(|e| Error::io(path, e))
    }

    /// Where to begin: the start channel of the settings, else the last one of the mode. None if there is
    /// neither, or it is gone. A transponder that has moved does not matter.
    pub fn start(&self, lists: &Lists, radio: bool, start: Option<ChannelId>) -> Option<ChannelId> {
        let last = if radio { self.radio } else { self.tv };
        lists.find_moved(start.or(last)?)
    }
}

impl Lists {
    /// The channel with this id, or the same one on another frequency.
    pub fn find_moved(&self, id: ChannelId) -> Option<ChannelId> {
        if self.channels.contains_key(&id) {
            return Some(id);
        }
        let same = |other: &&ChannelId| !id.is_web() && !other.is_web() && other.without_place() == id.without_place();
        self.channels.keys().find(same).copied()
    }
}

/// The channels zapped to, the newest first, for going back. One that was on for a moment only is left out.
#[derive(Clone, Debug, Default)]
pub struct History {
    entries: VecDeque<Entry>,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    channel: ChannelId,
    radio: bool,
    /// None: long enough ago in any case.
    since: Option<Instant>,
}

impl History {
    const LENGTH: usize = 22;
    /// On for no longer than this is zapping past.
    const MOMENT: Duration = Duration::from_secs(3);

    pub fn store(&mut self, channel: ChannelId, radio: bool, now: Instant) {
        // whole seconds, as the old program counts
        let passed = |since: Instant| now.saturating_duration_since(since) < Self::MOMENT + Duration::from_secs(1);
        if self.entries.front().is_some_and(|entry| entry.since.is_some_and(passed)) {
            self.entries.pop_front();
        }
        self.entries.retain(|entry| entry.channel != channel);
        self.entries.push_front(Entry { channel, radio, since: Some(now) });
        self.entries.truncate(Self::LENGTH);
    }

    /// The channel that is on stays in the list, however soon the next zap comes.
    pub fn keep(&mut self) {
        if let Some(entry) = self.entries.front_mut() {
            entry.since = None;
        }
    }

    /// The channel before this one, and whether it was heard as radio.
    pub fn previous(&self) -> Option<(ChannelId, bool)> {
        self.iter().nth(1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (ChannelId, bool)> {
        self.entries.iter().map(|entry| (entry.channel, entry.radio))
    }
}

/// What was on when a channel was left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The PID of the track.
    pub audio: u16,
    /// Stereo, left or right, by the numbers of the old program.
    pub mode: i32,
    pub volume: i32,
    /// The PID of the subtitles that are pictures; 0 is none.
    pub subtitle: u16,
    /// PID and page of teletext subtitles; 0 is none.
    pub teletext: u16,
    pub teletext_page: u16,
}

/// audio.conf
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioMap {
    channels: BTreeMap<ChannelId, Kept>,
    /// Lines nobody understands.
    others: Vec<String>,
}

impl AudioMap {
    pub fn load(dir: &Path) -> Result<Self> {
        read(dir, AUDIO).map(|text| Self::parse(&text))
    }

    fn parse(text: &str) -> Self {
        let mut map = Self::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match numbers(line).as_ref().map(|(id, list)| (*id, list.as_slice())) {
                Some((id, [audio, mode, volume, rest @ ..])) => {
                    let pid = |at: usize| rest.get(at).and_then(|&pid| u16::try_from(pid).ok()).unwrap_or(0);
                    let audio = u16::try_from(*audio).unwrap_or(0);
                    let (subtitle, teletext, teletext_page) = (pid(0), pid(1), pid(2));
                    let kept = Kept { audio, mode: *mode, volume: *volume, subtitle, teletext, teletext_page };
                    map.channels.insert(id, kept);
                }
                _ => map.others.push(line.to_owned()),
            }
        }
        map
    }

    pub fn get(&self, channel: ChannelId) -> Option<&Kept> {
        self.channels.get(&channel)
    }

    /// Whether that changed anything.
    pub fn set(&mut self, channel: ChannelId, kept: Kept) -> bool {
        self.channels.insert(channel, kept) != Some(kept)
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        write(dir, AUDIO, &self.to_text())
    }

    fn to_text(&self) -> String {
        let line = |(id, kept): (&ChannelId, &Kept)| {
            let &Kept { audio, mode, volume, subtitle, teletext, teletext_page } = kept;
            format!("{id} {audio} {mode} {volume} {subtitle} {teletext} {teletext_page}\n")
        };
        self.channels.iter().map(line).chain(self.others.iter().map(|line| format!("{line}\n"))).collect()
    }
}

/// volume.conf: how loud a track is made, in percent, so that all channels sound alike.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volumes {
    /// By PID; in a list, as the file may name one twice and the first counts.
    channels: BTreeMap<ChannelId, Vec<(i32, i32)>>,
    others: Vec<String>,
}

impl Volumes {
    pub fn load(dir: &Path) -> Result<Self> {
        read(dir, VOLUME).map(|text| Self::parse(&text))
    }

    fn parse(text: &str) -> Self {
        let mut volumes = Self::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match numbers(line).as_ref().map(|(id, list)| (*id, list.as_slice())) {
                Some((id, [pid, percent, ..])) => volumes.channels.entry(id).or_default().push((*pid, *percent)),
                _ => volumes.others.push(line.to_owned()),
            }
        }
        volumes
    }

    /// None: what the settings say for this kind of sound.
    pub fn get(&self, channel: ChannelId, pid: u16) -> Option<u8> {
        let list = self.channels.get(&channel)?;
        let &(_, percent) = list.iter().find(|&&(known, _)| known == i32::from(pid))?;
        // below zero counts as not set in the old program as well
        (percent >= 0).then_some(percent.min(100) as u8)
    }

    pub fn set(&mut self, channel: ChannelId, pid: u16, percent: u8) {
        let list = self.channels.entry(channel).or_default();
        let percent = percent.min(100).into();
        match list.iter_mut().find(|(known, _)| *known == i32::from(pid)) {
            Some((_, old)) => *old = percent,
            None => list.push((pid.into(), percent)),
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        write(dir, VOLUME, &self.to_text())
    }

    fn to_text(&self) -> String {
        let entries = self.channels.iter().flat_map(|(id, list)| list.iter().map(move |entry| (id, entry)));
        let lines = entries.map(|(id, (pid, percent))| format!("{id} {pid} {percent}\n"));
        lines.chain(self.others.iter().map(|line| format!("{line}\n"))).collect()
    }
}

/// A channel and the numbers after it, up to the first that is none.
fn numbers(line: &str) -> Option<(ChannelId, Vec<i32>)> {
    let mut words = line.split_whitespace();
    let id = words.next()?;
    let id = id.strip_prefix("0x").unwrap_or(id).parse().ok()?;
    Some((id, words.map_while(|word| word.parse().ok()).collect()))
}

/// Nothing without a file.
fn read(dir: &Path, name: &str) -> Result<String> {
    let path = dir.join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Error::io(path, e)),
    }
}

fn write(dir: &Path, name: &str, text: &str) -> Result<()> {
    let path = dir.join(name);
    nn_config::write(&path, text.as_bytes(), 0o644).map_err(|e| Error::io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::Channel;
    use crate::lists::tests::Dir;
    use std::fs;

    const TV: ChannelId = ChannelId(0xb458_03fb_0001_283d);
    const RADIO: ChannelId = ChannelId(0x1000_0001_0001_0002);
    const WEB: ChannelId = ChannelId(0xffff_ffff_0000_0007);

    /// ZAP-18 as well: what the file held stays.
    #[test]
    fn last_channels() {
        let text =
            "future=1\nfeTimeout=60\nlastChannelTV=-5451602972360234947\nlastChannelMode=0\nsaveLastChannel=true\n";
        let dir = Dir::new("last", &[(ZAPIT, text)]);
        let mut last = LastChannels::load(&dir.0).unwrap();
        assert_eq!((last.tv, last.radio, last.radio_mode, last.save), (Some(TV), None, false, true));
        last.store(RADIO, true);
        last.store(WEB, false);
        assert_eq!((last.tv, last.radio, last.current), (Some(WEB), Some(RADIO), Some(WEB)));
        assert_eq!(last.broadcast, Some(RADIO));
        last.save(&dir.0).unwrap();
        let file = KeyValues::load(&dir.0.join(ZAPIT)).unwrap().unwrap();
        assert_eq!((file.get("future"), file.get("feTimeout")), (Some("1"), Some("60")));
        assert_eq!(file.get("lastChannelTV"), Some((WEB.0 as i64).to_string().as_str()));
        assert_eq!(LastChannels::load(&dir.0).unwrap(), last);
        // not wanted: the old ones stay in the file
        LastChannels { save: false, tv: None, ..last }.save(&dir.0).unwrap();
        let again = LastChannels::load(&dir.0).unwrap();
        assert_eq!((again.save, again.tv), (false, Some(WEB)));
    }

    /// ZAP-17, ZAP-19
    #[test]
    fn where_to_begin() {
        let mut lists = Lists::default();
        let moved = ChannelId(TV.0 ^ 4 << 48);
        for id in [moved, RADIO, WEB] {
            let channel = Channel {
                id,
                transponder: None,
                position: 0,
                name: String::new(),
                user_name: None,
                number: 0,
                service_type: 1,
                scrambled: false,
                locked: false,
                url: None,
                present: true,
                is_new: false,
            };
            lists.channels.insert(id, channel);
        }
        let last = LastChannels { tv: Some(TV), radio: Some(RADIO), ..LastChannels::read(&KeyValues::default()) };
        assert_eq!(last.start(&lists, false, None), Some(moved));
        assert_eq!(last.start(&lists, true, None), Some(RADIO));
        assert_eq!(last.start(&lists, false, Some(WEB)), Some(WEB));
        assert_eq!(last.start(&lists, false, Some(ChannelId(0xffff_ffff_0001_283d))), None);
        assert_eq!(LastChannels { tv: None, ..last }.start(&lists, false, None), None);
    }

    #[test]
    fn history() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let ids = |history: &History| history.iter().map(|(id, _)| id.0).collect::<Vec<_>>();
        let mut history = History::default();
        assert_eq!(history.previous(), None);
        history.store(ChannelId(1), false, at(0));
        history.store(ChannelId(2), true, at(10));
        // zapped past
        history.store(ChannelId(3), false, at(13));
        assert_eq!(ids(&history), [3, 1]);
        history.store(ChannelId(4), true, at(17));
        assert_eq!((ids(&history), history.previous()), (vec![4, 3, 1], Some((ChannelId(3), false))));
        // each one once
        history.store(ChannelId(1), false, at(30));
        assert_eq!(ids(&history), [1, 4, 3]);
        history.keep();
        history.store(ChannelId(5), false, at(30));
        assert_eq!(ids(&history), [5, 1, 4, 3]);
        for id in 100..200 {
            history.store(ChannelId(id), false, at(id * 10));
        }
        assert_eq!((history.iter().count(), ids(&history)[0]), (22, 199));
    }

    /// ZAP-11
    #[test]
    fn audio_map() {
        let text = "b45803fb0001283d 257 1 80 0 32 336\nnonsense\n1 2 0 90\n5\n";
        let dir = Dir::new("audio", &[(AUDIO, text)]);
        let mut map = AudioMap::load(&dir.0).unwrap();
        let kept = Kept { audio: 257, mode: 1, volume: 80, subtitle: 0, teletext: 32, teletext_page: 336 };
        assert_eq!(map.get(TV), Some(&kept));
        // a short line lacks what the oldest versions did not know
        assert_eq!(map.get(ChannelId(1)), Some(&Kept { audio: 2, volume: 90, ..Default::default() }));
        assert!(!map.set(TV, kept) && map.set(RADIO, kept));
        map.save(&dir.0).unwrap();
        let expected = "1 2 0 90 0 0 0\n1000000100010002 257 1 80 0 32 336\nb45803fb0001283d 257 1 80 0 32 336\n\
                        nonsense\n5\n";
        assert_eq!(fs::read_to_string(dir.0.join(AUDIO)).unwrap(), expected);
        assert_eq!(AudioMap::load(&dir.0.join("none")).unwrap(), AudioMap::default());
    }

    /// ZAP-12
    #[test]
    fn volumes() {
        let mut volumes = Volumes::parse("b45803fb0001283d 257 70\nb45803fb0001283d 258 -1\n7 1\n");
        assert_eq!((volumes.get(TV, 257), volumes.get(TV, 258), volumes.get(TV, 1)), (Some(70), None, None));
        volumes.set(TV, 257, 60);
        volumes.set(RADIO, 5, 200);
        assert_eq!(volumes.get(RADIO, 5), Some(100));
        let expected = "1000000100010002 5 100\nb45803fb0001283d 257 60\nb45803fb0001283d 258 -1\n7 1\n";
        assert_eq!(volumes.to_text(), expected);
        volumes.clear();
        assert_eq!(volumes, Volumes::default());
    }
}
