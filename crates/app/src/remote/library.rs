//! What the media libraries have of a programme, for the tools.

use super::tools::{Told, late, text, time};
use super::{Remote, hit_of};
use crate::state::remote::{day_and_time, find};
use nn_epg::Entry;
use nn_web::tv::{Guide, Library, Offer, Recordings};
use serde_json::{Map, Value};
use std::time::Instant;

const MOST_OFFERS: usize = 15;
/// Characters of what the library says about one.
const SHORT_TEXT: usize = 120;

fn describe(offer: &Offer) -> String {
    let (when, minutes) = (day_and_time(offer.start), offer.duration / 60);
    let mut line = format!("{} - {} - {when} - {minutes} min", offer.title, offer.channel);
    if !offer.about.is_empty() {
        let about = offer.about.replace('\n', " ");
        line.push_str(&format!("\n    {}", &about[..about.floor_char_boundary(SHORT_TEXT)]));
    }
    line
}

/// With numbers; the one that is meant is named first.
fn list(entry: &Entry, found: &Library) -> String {
    let mut out = format!("{}  {}\n", day_and_time(entry.start), entry.title);
    if let Some(sure) = &found.sure {
        let sort = if found.is_certain { "this programme" } else { "probably this programme" };
        let at = found.all.iter().position(|offer| offer.address == sure.address).map_or(0, |at| at + 1);
        out.push_str(&format!("{at} is {sort}: {}.\n", sure.title));
    }
    for (at, offer) in found.all.iter().take(MOST_OFFERS).enumerate() {
        out.push_str(&format!("{}. {}\n", at + 1, describe(offer)));
    }
    if found.all.len() > MOST_OFFERS {
        out.push_str(&format!("... and {} more\n", found.all.len() - MOST_OFFERS));
    }
    out
}

impl Remote {
    pub(super) fn media_library(&self, input: &Map<String, Value>, end: Instant) -> Result<Told, String> {
        let action = text(input, "action");
        if !["", "play", "record"].contains(&action) {
            return Ok(Err("action: play or record".into()));
        }
        let (channel, entry) = match self.broadcast_of(input) {
            Ok(found) => found,
            Err(why) => return Ok(Err(why)),
        };
        if action == "play" && self.is_playing() {
            return Ok(Err("the box plays something already; end that first".into()));
        }
        let found = match self.library(channel, &entry) {
            Ok(found) => found,
            Err(why) => return Ok(Err(format!("the media libraries do not answer: {why}"))),
        };
        if found.all.is_empty() {
            return Ok(Err(format!(
                "the index of the media libraries has nothing of \"{}\"; that of the broadcaster may have it under another \
                 name (tv_plugins, kind media)",
                entry.title
            )));
        }
        if action.is_empty() {
            return Ok(Ok(list(&entry, &found)));
        }
        let choice = match input.get("choice") {
            Some(Value::Number(number)) => number.to_string(),
            _ => text(input, "choice").to_owned(),
        };
        let offer = if choice.is_empty() {
            // what stays has to be the right one
            found.sure.as_ref().filter(|_| found.is_certain || action == "play")
        } else {
            match find(found.all.iter().map(|offer| Some(offer.title.as_str())), &choice, "film") {
                Ok(at) => Some(&found.all[at]),
                Err(why) => return Ok(Err(why)),
            }
        };
        let Some(offer) = offer else {
            return Ok(Err(format!(
                "nothing done, for it is not certain which one is meant; give choice\n\n{}",
                list(&entry, &found)
            )));
        };
        if action == "record" {
            let is_sure = found.sure.as_ref().is_some_and(|sure| sure.address == offer.address);
            return Ok(match self.load(channel, &entry, offer, is_sure) {
                true => Ok(format!("loads {}; tv_timers lists it until it is among the recordings", offer.title)),
                false => Err("it is being loaded already".into()),
            });
        }
        let hit = hit_of(offer);
        let played = self.act(move |state| {
            let effects = state.play_from_library(&hit);
            (effects.is_some(), effects.unwrap_or_default())
        });
        Ok(match played.ok_or_else(late)? {
            true => Ok(self.with_screen(&format!("plays {}", offer.title), end)),
            false => Err("the box did not take the playback".into()),
        })
    }

    /// The programme of a channel that is on at a time, or now.
    fn broadcast_of(&self, input: &Map<String, Value>) -> Result<(nn_dvb::ChannelId, Entry), String> {
        let channel = self.channel(text(input, "channel"))?;
        if channel.is_radio() {
            return Err("there are no media libraries for radio".into());
        }
        let at = time(input, "start")?.unwrap_or_else(nn_hal::now);
        let list = self.list(self.known().channels.guide(channel.id));
        let entry = list.into_iter().find(|entry| entry.start / 60 <= at / 60 && at < entry.end());
        let entry = entry.filter(|entry| !entry.title.is_empty());
        entry
            .map(|entry| (channel.id, entry))
            .ok_or_else(|| "the guide has no programme there; tv_epg lists them".into())
    }
}
