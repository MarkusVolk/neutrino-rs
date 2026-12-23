//! services.xml and webchannels.xml.

use super::xml::{self, Element, Item};
use crate::lists::{Places, attribute_number, channel_base};
use crate::{ChannelId, Lists, Result};
use std::path::Path;

const SERVICES: &str = "services.xml";
const WEB_NUMBERS: &str = "webchannels.xml";

/// The stored channels, to change some of them. New ones come from a scan.
#[derive(Clone, Debug)]
pub struct Services {
    pub(super) root: Element,
}

impl Services {
    pub fn load(dir: &Path) -> Result<Self> {
        Ok(Self { root: xml::load(&dir.join(SERVICES))?.unwrap_or_else(xml::zapit) })
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        xml::save(&dir.join(SERVICES), &self.root)
    }

    /// Writes down the numbers the lists have now, which count at the next start if numbers are to be kept.
    pub fn set_numbers(&mut self, lists: &Lists) {
        self.each(|id, entry| {
            if let Some(channel) = lists.channel(id) {
                entry.set("num", Some(&channel.number.to_string()));
            }
            true
        });
    }

    /// Takes a channel out for good, until a scan finds it again. Whether it was there.
    pub fn remove(&mut self, id: ChannelId) -> bool {
        let mut found = false;
        self.each(|other, _| {
            found |= other == id;
            other != id
        });
        found
    }

    /// These are known now. Whether any was new.
    pub fn no_longer_new(&mut self, ids: &[ChannelId]) -> bool {
        const NEW: i64 = 1;
        let mut found = false;
        self.each(|id, entry| {
            if attribute_number(entry.get("f"), 10) & NEW != 0 && ids.contains(&id) {
                entry.set("f", Some("4"));
                found = true;
            }
            true
        });
        found
    }

    /// Takes out those the last scans did not find any more.
    pub fn remove_gone(&mut self) {
        const REMOVED: i64 = 2;
        self.each(|_, entry| attribute_number(entry.get("f"), 10) & REMOVED == 0);
    }

    /// All channels of a satellite, save for the one that is on.
    pub fn remove_satellite(&mut self, position: i16, live: Option<ChannelId>) {
        let of_satellite = |section: &Element| {
            section.name == "sat" && attribute_number(section.get("position"), 10) as i16 == position
        };
        self.each_in(of_satellite, |id, _| Some(id) == live);
    }

    pub(super) fn each(&mut self, keep: impl FnMut(ChannelId, &mut Element) -> bool) {
        self.each_in(|_| true, keep);
    }

    /// Calls for every channel. Transponders and satellites that lose their last one go as well, as in the old
    /// program.
    fn each_in(&mut self, wanted: impl Fn(&Element) -> bool, mut keep: impl FnMut(ChannelId, &mut Element) -> bool) {
        let mut places = Places::default();
        retain(&mut self.root, |section| {
            // also those that are not wanted count for the positions of cable and terrestrial providers
            let Some(position) = places.position(&section.name, |name| section.get(name)) else { return true };
            if !wanted(section) {
                return true;
            }
            let kind = section.name.clone();
            retain(section, |ts| {
                if ts.name != "TS" {
                    return true;
                }
                let base = channel_base(&kind, position, |name| ts.get(name));
                let id = |entry: &Element| ChannelId(base.0 | attribute_number(entry.get("i"), 16) as u16 as u64);
                retain(ts, |entry| entry.name != "S" || keep(id(entry), entry))
            })
        });
    }
}

/// Keeps the children that are wanted. False if there is no element left because of that.
fn retain(parent: &mut Element, mut keep: impl FnMut(&mut Element) -> bool) -> bool {
    let before = parent.children.len();
    parent.children.retain_mut(|item| if let Item::Element(element) = item { keep(element) } else { true });
    parent.children.len() == before || parent.elements().next().is_some()
}

/// Writes webchannels.xml, only of use if numbers are to be kept.
pub fn save_web_numbers(dir: &Path, lists: &Lists) -> Result<()> {
    let mut root = Element::new("webchannels");
    for channel in lists.channels.values().filter(|channel| channel.id.is_web() && channel.number != 0) {
        let mut entry = Element::new("S");
        entry.set("id", Some(&channel.id.to_string()));
        entry.set("num", Some(&channel.number.to_string()));
        root.children.push(Item::Element(entry));
    }
    xml::save(&dir.join(WEB_NUMBERS), &root)
}
