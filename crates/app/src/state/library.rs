//! What is on, or was, from the media libraries of the broadcasters.

use super::media::Aim;
use super::quick::Order;
use super::{Effect, State};
use crate::media::{Job, Track};
use crate::online::{Found, Hit, Wanted};
use nn_epg::Entry;
use nn_ui::MenuItem;

impl State {
    /// Much is there days before it is sent.
    pub(super) fn may_be_online(&self, entry: &Entry) -> bool {
        !entry.title.is_empty() && !self.is_radio()
    }

    pub(super) fn look_online(&mut self, aim: Aim) -> Vec<Effect> {
        let Some((channel, entry)) = self.shown_programme().filter(|(_, entry)| self.may_be_online(entry)) else {
            return Vec::new();
        };
        let event = self.programmes.event(&entry);
        let episode = event.map(|event| self.programmes.texts(&event).0).unwrap_or_default();
        let channel = self.lists.channel(channel).map_or(String::new(), |c| c.display_name().to_owned());
        let wanted = Wanted::new(channel, &entry, episode);
        self.media.aim = aim;
        let mut effects = self.wait_for_media("online.title", "online.looking");
        effects.push(self.ask_media(|id| Job::Online(id, wanted)));
        effects
    }

    /// Plays the one that is meant, or lets the viewer choose.
    pub(super) fn found_online(&mut self, found: Result<Found, String>) -> Vec<Effect> {
        let aim = std::mem::take(&mut self.media.aim);
        match found {
            Ok(Found { sure: Some(hit), .. }) => self.play_online(&hit),
            _ if matches!(aim, Aim::OrZap) => self.zap_in_timeline(),
            Ok(Found { all, .. }) if all.is_empty() => {
                let text = self.text("online.nothing").to_owned();
                self.tell(&text)
            }
            Ok(Found { all, .. }) => {
                let entries = all.into_iter().map(|hit| (self.online_item(&hit), Some(Order::Online(Box::new(hit)))));
                let entries = entries.collect();
                self.show_list("online.title", entries, "online.nothing", 0)
            }
            Err(why) => {
                let text = format!("{}\n{why}", self.text("online.failed"));
                self.tell(text.trim_end())
            }
        }
    }

    fn online_item(&self, hit: &Hit) -> MenuItem {
        let (date, minutes) = (self.date(hit.start), hit.length.as_secs() / 60);
        let from = [hit.channel.as_str(), hit.topic.as_str()].into_iter().filter(|text| !text.is_empty());
        let mut hint = from.collect::<Vec<_>>().join(" · ");
        if !hit.about.is_empty() {
            hint = format!("{hint}\n{}", hit.about);
        }
        let value = format!("{date}, {minutes} {}", self.text("unit.short.minute"));
        MenuItem { value, hint, ..MenuItem::entry(hit.title.as_str()) }
    }

    /// The screens from now are there again after it.
    pub(super) fn play_online(&mut self, hit: &Hit) -> Vec<Effect> {
        let (address, name) = (hit.address.clone(), hit.title.clone());
        let track = Track { address, name, length: hit.length, ..Track::default() };
        self.start_reel(vec![track], 0)
    }
}
