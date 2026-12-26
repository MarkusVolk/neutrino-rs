//! Web channels: the player plays their stream, where a tuner is not needed.

use super::{Effect, State};
use crate::films::{self, Film, News, Tracks};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_record::MovieInfo;
use serde_json::Value;
use std::time::{Duration, Instant};

/// Before a stream is opened again.
const PAUSE: Duration = Duration::from_secs(3);
/// One that was on for so long counts as good, however it ends.
const GOOD: Duration = Duration::from_secs(60);
/// How often to try the channel the program starts with, as the network may come later.
const FIRST_TRIES: i64 = 10;

/// What the plugins look for with a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub script: String,
    pub address: String,
    pub name: String,
    pub radio: bool,
}

/// The web channel that is on.
pub(super) struct Stream {
    /// The number of its film.
    id: u64,
    /// None while a script looks for it.
    film: Option<Film>,
    /// What the script has said.
    said: String,
    /// Since when it plays.
    since: Option<Instant>,
    was_open: bool,
    /// How often it may be opened again, and when.
    tries: i64,
    again: Option<Instant>,
    pub tracks: Tracks,
    pub audio: Option<i32>,
    pub subtitles: Option<i32>,
    pub info: MovieInfo,
}

impl Stream {
    /// A script is on its way.
    pub fn is_looked_for(&self) -> bool {
        self.film.is_none()
    }

    pub fn is_open(&self) -> bool {
        self.since.is_some()
    }
}

/// The stream of a script that is best for a height of the picture, given by its width: that one, else the next
/// smaller one, else the smallest. None if the script has said nothing of use.
fn best(text: &str, width: i64) -> Option<Film> {
    let found: Value = serde_json::from_str(text).ok()?;
    let one = [found.clone()];
    let list = if found.is_object() { &one[..] } else { found.as_array()? };
    let text = |stream: &Value, name: &str| stream[name].as_str().unwrap_or("").to_owned();
    // some scripts write numbers as texts
    let number = |stream: &Value, name: &str| {
        let value = &stream[name];
        value.as_i64().or_else(|| value.as_str()?.trim().parse().ok()).unwrap_or(1)
    };
    let streams = list.iter().filter(|stream| !text(stream, "url").is_empty());
    let stream = streams.min_by_key(|stream| {
        let own = number(stream, "res1");
        let far = if own <= width { width - own } else { i64::from(i32::MAX) + own };
        (far, -number(stream, "band"))
    })?;
    let [address, sound, headers] = ["url", "url2", "header"].map(|name| text(stream, name));
    Some(Film { address, sound, headers, ..Film::default() })
}

impl State {
    /// Has the channel come on, once nothing else plays.
    pub(super) fn bring_on(&mut self, channel: ChannelId) -> Vec<Effect> {
        let Some(url) = self.lists.channel(channel).and_then(|channel| channel.url.clone()) else {
            self.before_web = Some(channel);
            return vec![Effect::Zap(channel)];
        };
        let ended = self.end_shift();
        let restarts = self.settings.get(table::WEBTV_STREAM_RESTART_ATTEMPTS);
        self.stream = Some(Stream {
            id: 0,
            film: None,
            said: String::new(),
            since: None,
            was_open: false,
            tries: if self.before_web.is_none() { FIRST_TRIES } else { restarts },
            again: None,
            tracks: Tracks::default(),
            audio: None,
            subtitles: None,
            info: MovieInfo::default(),
        });
        let script = self.lists.web.get(&channel).map_or("", |web| &web.script);
        if script.is_empty() {
            let mut effects = ended;
            effects.extend(self.open_stream(Film { address: url, ..Film::default() }));
            return effects;
        }
        let name = self.lists.channel(channel).map_or("", |channel| channel.display_name()).to_owned();
        let wanted = Wanted { script: script.to_owned(), address: url, name, radio: self.radio };
        let mut effects = ended;
        effects.extend([Effect::LeaveLive, Effect::FindStream(Box::new(wanted))]);
        effects
    }

    /// The web channel whose stream has come.
    pub fn web_channel_on(&self) -> Option<ChannelId> {
        self.current().filter(|_| self.stream.as_ref().is_some_and(Stream::is_open))
    }

    fn open_stream(&mut self, film: Film) -> Vec<Effect> {
        let Some(stream) = &mut self.stream else { return Vec::new() };
        self.films += 1;
        (stream.id, stream.since, stream.again) = (self.films, None, None);
        stream.film = Some(film.clone());
        vec![Effect::Film(films::Order::Open(self.films, film))]
    }

    /// What the script has said, or what is wrong with it.
    pub fn stream_found(&mut self, said: Result<String, String>) -> Vec<Effect> {
        if self.stream.as_ref().is_none_or(|stream| stream.film.is_some()) {
            return Vec::new();
        }
        let width = self.settings.get(table::LIVESTREAM_RESOLUTION);
        let film = said.as_ref().ok().and_then(|text| best(text, width));
        let mut effects = match (film, said) {
            (Some(film), Ok(said)) => {
                self.stream.iter_mut().for_each(|stream| stream.said.clone_from(&said));
                self.open_stream(film)
            }
            (_, Err(why)) => self.give_up(&why),
            (None, Ok(_)) => self.give_up(""),
        };
        effects.extend(self.offer_info());
        effects.extend(self.refresh());
        effects
    }

    /// Another resolution is wanted.
    pub(super) fn choose_stream_again(&mut self) -> Vec<Effect> {
        let width = self.settings.get(table::LIVESTREAM_RESOLUTION);
        let Some(stream) = &self.stream else { return Vec::new() };
        let other = best(&stream.said, width).filter(|film| stream.film.as_ref() != Some(film));
        other.map(|film| self.open_stream(film)).unwrap_or_default()
    }

    /// Whatever plays or is looked for ends.
    pub(super) fn end_stream(&mut self) -> Vec<Effect> {
        match self.stream.take() {
            Some(Stream { film: Some(_), .. }) => vec![Effect::Film(films::Order::Close)],
            Some(_) if self.depth > 0 => {
                self.plugin_ended();
                vec![Effect::AbortPlugin]
            }
            _ => Vec::new(),
        }
    }

    /// Back to the broadcast channel from before if there was nothing to see at all.
    pub(super) fn give_up(&mut self, why: &str) -> Vec<Effect> {
        let name = self.current().and_then(|id| self.lists.channel(id)).map_or("", |channel| channel.display_name());
        let text = format!("{name}\n{}\n{why}", self.text("channel.not_played"));
        self.failed_zap = self.zaps;
        let was_open = self.stream.as_ref().is_some_and(|stream| stream.was_open);
        let film = self.stream.as_ref().and_then(|stream| stream.film.as_ref());
        let host = film.filter(|_| !was_open && self.settings.get(table::WEBTV_DNS_DIAGNOSTICS));
        let host = host.and_then(|film| crate::resolver::host(&film.address)).map(str::to_owned);
        let mut effects = self.end_stream();
        let before = self.before_web.filter(|channel| !was_open && self.can_zap(*channel));
        match before.and_then(|channel| Some((channel, self.place_of(channel)?))) {
            Some((channel, at)) => {
                self.mark(at);
                effects.extend(self.tune_in(channel));
                effects.extend(self.tell(text.trim_end()));
            }
            None => effects.extend(self.not_found()),
        }
        effects.extend(host.map(|host| Effect::CheckName(self.zaps, host)));
        effects
    }

    /// Why the address of a web channel leads nowhere, if it is the name.
    pub fn name_checked(&mut self, zap: u64, host: &str, name: &crate::resolver::Name) -> Vec<Effect> {
        use crate::resolver::Name;
        if self.zaps != zap {
            return Vec::new();
        }
        let text = match name {
            Name::Good => return Vec::new(),
            Name::Unknown => self.text("webtv.dns.failed").replacen("%s", host, 1),
            Name::Blocked(address) => {
                let text = self.text("webtv.dns.blocker_suspected");
                text.replacen("%s", host, 1).replacen("%s", &address.to_string(), 1)
            }
        };
        self.tell(&text)
    }

    /// None if it is not about the stream.
    pub(super) fn stream_news(&mut self, id: u64, news: &News) -> Option<Vec<Effect>> {
        let stream = self.stream.as_mut().filter(|stream| stream.id == id && stream.film.is_some())?;
        match news {
            News::Opened(_, tracks) => {
                (stream.since, stream.was_open) = (Some(Instant::now()), true);
                stream.audio = tracks.audio.first().map(|track| track.id);
                stream.tracks = (**tracks).clone();
                self.trouble = None;
                return Some(if self.info_shown() { self.show_info() } else { Vec::new() });
            }
            News::At(..) | News::About(..) | News::Closed(_) => return Some(Vec::new()),
            News::Failed(..) | News::Ended(_) => {}
        }
        if stream.since.take().is_some_and(|since| since.elapsed() > GOOD) {
            stream.tries = self.settings.get(table::WEBTV_STREAM_RESTART_ATTEMPTS);
        }
        if stream.tries > 0 {
            stream.tries -= 1;
            stream.again = Some(Instant::now() + PAUSE);
            return Some(vec![Effect::Film(films::Order::Close)]);
        }
        let why = if let News::Failed(_, why) = news { why.clone() } else { String::new() };
        Some(self.give_up(&why))
    }

    pub(super) fn stream_due(&self) -> Option<Instant> {
        self.stream.as_ref()?.again
    }

    pub(super) fn reopen_stream(&mut self) -> Vec<Effect> {
        let film = self.stream.as_ref().and_then(|stream| stream.film.clone());
        film.map(|film| self.open_stream(film)).unwrap_or_default()
    }

    /// Nothing is left of the web channel that was chosen.
    pub(super) fn has_lost_stream(&self) -> bool {
        self.stream.is_none() && self.current().is_some_and(|id| self.is_web(id))
    }

    pub(super) fn is_web(&self, channel: ChannelId) -> bool {
        self.lists.channel(channel).is_some_and(|channel| channel.url.is_some())
    }

    /// What the infobar says of a web channel without a guide.
    pub(super) fn web_description(&self, channel: ChannelId) -> Option<&str> {
        self.lists.web.get(&channel).map(|web| web.description.as_str()).filter(|text| !text.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_leads_nowhere() {
        use crate::resolver::Name;
        let Some(mut s) = super::super::tests::state("name-checked") else { return };
        assert!(s.name_checked(s.zaps, "tv.example", &Name::Good).is_empty() && s.layers.is_empty());
        s.name_checked(s.zaps + 1, "tv.example", &Name::Unknown);
        assert!(s.layers.is_empty());
        s.name_checked(s.zaps, "tv.example", &Name::Unknown);
        assert_eq!(s.layers.len(), 1);
    }

    #[test]
    fn the_best_stream_of_a_script() {
        let address = |text: &str, width| best(text, width).map(|film| film.address);
        let list = r#"[{"url":"a","res1":"640","band":"1"},{"url":"b","res1":1280},{"url":"c","res1":1920,"band":5},
            {"url":"d","res1":1920,"band":9},{"res1":1280}]"#;
        assert_eq!(address(list, 1920).as_deref(), Some("d"));
        assert_eq!(address(list, 1300).as_deref(), Some("b"));
        assert_eq!(address(list, 320).as_deref(), Some("a"));
        assert_eq!(address("[]", 320), None);
        assert_eq!(address("nothing", 320), None);
        let film = best(r#"{"url":"v","url2":"s","header":"A: b"}"#, 1920).unwrap();
        assert_eq!((film.address.as_str(), film.sound.as_str(), film.headers.as_str()), ("v", "s", "A: b"));
    }
}
