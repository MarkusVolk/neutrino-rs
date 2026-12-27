//! The channel lists as clients see them.

use nn_dvb::ChannelId;
use nn_dvb::edit::Bouquets;
use nn_dvb::lists::{BouquetKind, Channel, Lists};
use nn_epg::EventId;
use nn_web::tv::{Bouquet, Channels};
use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

/// What there is until the lists are read again.
pub struct Known {
    pub channels: Arc<Channels>,
    /// What can be watched, in the order of the channel list.
    pub watchable: Vec<ChannelId>,
    pub radio: Vec<ChannelId>,
}

/// The main loop exchanges what is in it.
#[derive(Clone)]
pub struct Shown(Arc<RwLock<Arc<Known>>>);

impl Shown {
    pub fn new(lists: &Lists, bouquets: Option<&Bouquets>, guides: HashMap<ChannelId, ChannelId>) -> Self {
        Self(Arc::new(RwLock::new(Arc::new(Known::new(lists, bouquets, guides)))))
    }

    pub fn set(&self, lists: &Lists, bouquets: Option<&Bouquets>, guides: HashMap<ChannelId, ChannelId>) {
        let known = Arc::new(Known::new(lists, bouquets, guides));
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = known;
    }

    pub fn get(&self) -> Arc<Known> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Known {
    fn new(lists: &Lists, bouquets: Option<&Bouquets>, guides: HashMap<ChannelId, ChannelId>) -> Self {
        let [watchable, radio] = [false, true].map(|radio| crate::state::channels_of(lists, radio));
        Self { channels: Arc::new(channels(lists, bouquets, guides)), watchable, radio }
    }

    pub fn name(&self, channel: ChannelId) -> String {
        self.channels.get(channel).map_or_else(|| channel.to_string(), |channel| channel.display_name().to_owned())
    }

    /// The channel list of a mode.
    pub fn of_mode(&self, radio: bool) -> impl Iterator<Item = &Channel> {
        let list = if radio { &self.radio } else { &self.watchable };
        list.iter().filter_map(|id| self.channels.get(*id))
    }

    /// By number, id or name, first in the list of the mode, as TV and radio channels have the same numbers.
    pub fn find(&self, what: &str, radio: bool) -> Option<&Channel> {
        if what.len() <= 5
            && what.bytes().all(|b| b.is_ascii_digit())
            && let Some(channel) = self.of_mode(radio).find(|channel| Some(channel.number) == what.parse().ok())
        {
            return Some(channel);
        }
        if what.len() >= 8
            && let Ok(id) = u64::from_str_radix(what, 16)
            && let Some(channel) = self.channels.get(ChannelId(id))
        {
            return Some(channel);
        }
        let wanted = what.to_lowercase();
        let all = self.channels.all_of(false).into_iter().chain(self.channels.all_of(true));
        named(self.of_mode(radio), &wanted).or_else(|| named(all, &wanted))
    }

    /// The channels that can be watched, by the id their guide is under.
    pub fn by_guide(&self) -> HashMap<ChannelId, ChannelId> {
        // the first in the list counts
        self.watchable
            .iter()
            .chain(&self.radio)
            .rev()
            .map(|id| (EventId::new(self.channels.guide(*id), 0).channel(), *id))
            .collect()
    }
}

/// The channels as clients see them. `files` has the bouquets that are hidden or have no channels, too.
fn channels(lists: &Lists, files: Option<&Bouquets>, guides: HashMap<ChannelId, ChannelId>) -> Channels {
    let mut bouquets: Vec<Bouquet> = Vec::new();
    let mut kinds = Vec::new();
    for (at, info) in files.into_iter().flat_map(|files| files.iter().enumerate()) {
        let present = |id: &ChannelId| info.hidden && lists.channel(*id).is_some_and(|channel| channel.present);
        let hidden = |radio| files.map_or(Vec::new(), |files| files.channels(at, lists, radio));
        let [tv, radio] = [false, true].map(|radio| hidden(radio).into_iter().filter(present).collect());
        let (name, user, locked) = (info.name.to_owned(), info.user, info.locked);
        bouquets.push(Bouquet { name, user, locked, hidden: info.hidden, tv, radio, ..Bouquet::default() });
        kinds.push(if user { BouquetKind::User } else { BouquetKind::Provider });
    }
    for (list, radio) in lists.tv.iter().map(|list| (list, false)).chain(lists.radio.iter().map(|list| (list, true))) {
        // one with both is there once
        let known = bouquets.iter().zip(&kinds).position(|(b, kind)| b.name == list.name && *kind == list.kind);
        let at = known.unwrap_or_else(|| {
            let (name, user) = (list.name.clone(), list.kind == BouquetKind::User);
            let web = list.kind == BouquetKind::Web;
            bouquets.push(Bouquet { name, user, web, locked: list.locked, ..Bouquet::default() });
            kinds.push(list.kind);
            bouquets.len() - 1
        });
        let ids = lists.channels_of(list).filter(|channel| channel.present).map(|channel| channel.id).collect();
        *(if radio { &mut bouquets[at].radio } else { &mut bouquets[at].tv }) = ids;
    }
    let all = lists.channels.iter().filter(|(_, channel)| channel.present);
    let has_web = |radio| lists.channels.values().any(|channel| channel.url.is_some() && channel.is_radio() == radio);
    Channels {
        all: all.map(|(id, c)| (*id, c.clone())).collect(),
        guides,
        bouquets,
        web_tv: has_web(false),
        web_radio: has_web(true),
    }
}

/// The one with this name, else the shortest name with it as a part.
fn named<'a>(channels: impl Iterator<Item = &'a Channel>, wanted: &str) -> Option<&'a Channel> {
    let named = channels.map(|channel| (channel.display_name().to_lowercase(), channel));
    let fitting = named.filter(|(name, _)| name.contains(wanted));
    fitting.min_by_key(|(name, _)| (name != wanted, name.len())).map(|(_, channel)| channel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_one_of_the_mode() {
        const SERVICES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<zapit api="4">
  <sat name="East" position="192" diseqc="-1" uncommited="-1">
    <TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
      <S i="0001" n="One" t="1"/>
      <S i="0002" n="Two" t="1"/>
      <S i="0003" n="One FM" t="2"/>
    </TS>
  </sat>
</zapit>"#;
        let dir = std::env::temp_dir().join(format!("nn-known-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("services.xml"), SERVICES).unwrap();
        let lists = nn_dvb::lists::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let known = Known::new(&lists, None, HashMap::new());
        let find = |what, radio| known.find(what, radio).map(Channel::display_name);
        assert_eq!([find("1", false), find("1", true)], [Some("One"), Some("One FM")]);
        // a part of a name, too; one that the mode does not have comes from the other
        assert_eq!([find("one", false), find("one", true)], [Some("One"), Some("One FM")]);
        assert_eq!([find("one fm", false), find("two", true)], [Some("One FM"), Some("Two")]);
    }
}
