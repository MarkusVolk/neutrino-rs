//! What a scan found goes into the files here.

use super::xml::{Element, Item};
use super::{Bouquet, Bouquets, Order, Services, describe, resolve};
use crate::lists::{Lists, Places, System, Transponder, Tuning, attribute_number, channel_base, tuning};
use crate::si::Family;
use crate::sources::Kind;
use crate::{ChannelId, TransponderId};
use std::collections::{HashMap, HashSet};

/// Values of the attribute `f`.
const NEW: &str = "1";
const REMOVED: &str = "2";
const UPDATED: &str = "4";

/// A service on a transponder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub service: u16,
    pub name: String,
    /// The service type.
    pub kind: u8,
    pub scrambled: bool,
    pub pids: Option<Pids>,
}

/// Lets the old program zap without waiting for the tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pids {
    pub video: u16,
    pub audio: u16,
    pub pcr: u16,
    pub pmt: u16,
    pub teletext: u16,
    /// As the old program counts video formats: 0 MPEG-2, 1 H.264, 6 HEVC.
    pub format: u8,
}

/// A transponder with all that was found and is wanted.
#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    pub transponder: Transponder,
    pub services: Vec<Found>,
}

impl Services {
    /// The position the channels of a provider are stored with. That of a satellite is its own.
    pub fn position(&self, kind: Kind, name: &str) -> Option<i16> {
        let mut places = Places::default();
        let sections = self.root.elements().filter_map(|section| {
            let position = places.position(&section.name, |name| section.get(name))?;
            (section.name == kind.element() && section.get("name") == Some(name)).then_some(position)
        });
        sections.last()
    }

    /// Whether channels are on air there, as far as is known.
    pub fn has_channels(&self, position: i16) -> bool {
        let mut places = Places::default();
        self.root.elements().any(|section| {
            places.position(&section.name, |name| section.get(name)) == Some(position)
                && section.elements().flat_map(Element::elements).any(is_present)
        })
    }

    /// Takes over a transponder: its channels are what was found, and those that are missing are marked as removed.
    /// `known` is whether the satellite had channels before the scan, as nobody wants all of them marked as new.
    pub fn add_scanned(&mut self, name: &str, scanned: &Scanned, known: bool) {
        let transponder = &scanned.transponder;
        let kind = transponder.tuning.kind();
        let mut section = self.section(kind, name, transponder.position);
        let found = section.place_of(transponder);
        if found.is_none() && scanned.services.is_empty() {
            return;
        }
        let at = found.unwrap_or_else(|| {
            let mut ts = Element::new("TS");
            let hex = |value: u16| format!("{value:04x}");
            ts.set("id", Some(&hex(stream_id(transponder.id))));
            ts.set("on", Some(&hex(network_id(transponder.id))));
            section.0.children.push(Item::Element(ts));
            section.0.children.len() - 1
        });
        let mut moved = section.take_moved(transponder, at, &scanned.services);
        let Item::Element(ts) = &mut section.0.children[at] else { return };
        describe_tuning(ts, &transponder.tuning);
        // gone, unless they come back below
        for entry in ts.elements_mut().filter(|entry| entry.name == "S" && is_present(entry)) {
            entry.set("f", Some(REMOVED));
        }
        for service in &scanned.services {
            let lost = |entry: &Element| attribute_number(entry.get("f"), 10) == 8;
            let entry = match (service_mut(ts, service.service), moved.remove(&service.service)) {
                (Some(entry), _) => {
                    entry.set("f", Some(if known && lost(entry) { NEW } else { UPDATED }));
                    entry
                }
                (None, Some(mut entry)) => {
                    entry.set("f", Some(if known && lost(&entry) { NEW } else { UPDATED }));
                    push(ts, entry)
                }
                (None, None) => push(ts, new_entry(service, if known { NEW } else { UPDATED })),
            };
            service.describe(entry);
        }
        section.0.children.retain(|item| !matches!(item, Item::Element(e) if e.name == "TS" && e.children.is_empty()));
    }

    /// Compares a transponder that is received with what is stored, and takes over the differences. Whether there
    /// are any. Only television and radio count, and `scrambled` alone is no difference.
    pub fn follow(&mut self, transponder: TransponderId, services: &[Found]) -> bool {
        let mut places = Places::default();
        let sections = self.root.elements_mut().filter_map(|section| {
            let position = places.position(&section.name, |name| section.get(name))?;
            Some(Section(section, position))
        });
        let found = sections.into_iter().find_map(|section| {
            let at = section.ids().find(|&(_, id)| id == transponder)?.0;
            match &mut section.0.children[at] {
                Item::Element(ts) => Some(ts),
                _ => None,
            }
        });
        let Some(ts) = found else { return false };
        let mut changed = false;
        for entry in ts.elements_mut().filter(|entry| entry.name == "S" && is_present(entry)) {
            let service = attribute_number(entry.get("i"), 16) as u16;
            let kind = attribute_number(entry.get("t"), 16) as u8;
            if Family::of(kind) != Family::Data && !services.iter().any(|found| found.service == service) {
                entry.set("f", Some(REMOVED));
                changed = true;
            }
        }
        for service in services {
            match service_mut(ts, service.service) {
                Some(entry) if entry.get("n") != Some(&service.name) || !is_present(entry) => {
                    entry.set("n", Some(&service.name));
                    entry.set("s", Some(if service.scrambled { "1" } else { "0" }));
                    entry.set("f", Some(UPDATED));
                }
                Some(_) => continue,
                None => service.describe(push(ts, new_entry(service, NEW))),
            }
            changed = true;
        }
        changed
    }

    /// All channels are numbered anew at the next start, even if numbers are to be kept.
    pub fn reset_numbers(&mut self) {
        self.each(|_, entry| {
            entry.set("num", Some("0"));
            true
        });
    }

    /// Gives these channels their numbers, as a network wants it.
    pub fn give_numbers(&mut self, numbers: &HashMap<ChannelId, u32>) {
        self.each(|id, entry| {
            if let Some(number) = numbers.get(&id) {
                entry.set("num", Some(&number.to_string()));
            }
            true
        });
    }

    fn section(&mut self, kind: Kind, name: &str, position: i16) -> Section<'_> {
        let mut places = Places::default();
        let at = self.root.children.iter().position(|item| {
            let Item::Element(section) = item else { return false };
            places.position(&section.name, |name| section.get(name)) == Some(position) && section.name == kind.element()
        });
        let at = at.unwrap_or_else(|| {
            let mut section = Element::new(kind.element());
            section.set("name", Some(name));
            section.set("position", Some(&position.to_string()));
            if kind == Kind::Satellite {
                section.set("diseqc", Some("-1"));
                section.set("uncommited", Some("-1"));
            }
            self.root.children.push(Item::Element(section));
            self.root.children.len() - 1
        });
        match &mut self.root.children[at] {
            Item::Element(section) => Section(section, position),
            _ => unreachable!("just found or made"),
        }
    }
}

/// A satellite or provider and its position.
struct Section<'a>(&'a mut Element, i16);

impl Section<'_> {
    /// The transponders by their place among the children.
    fn transponders(&self) -> impl Iterator<Item = (usize, Transponder)> {
        self.0.children.iter().enumerate().filter_map(|(at, item)| match item {
            Item::Element(ts) if ts.name == "TS" => {
                let base = channel_base(&self.0.name, self.1, |name| ts.get(name));
                let tuning = tuning(&self.0.name, |name| ts.get(name));
                let id = TransponderId::new(tuning.freq_id(), self.1, base.network_id(), base.stream_id());
                Some((at, Transponder { id, position: self.1, tuning }))
            }
            _ => None,
        })
    }

    fn ids(&self) -> impl Iterator<Item = (usize, TransponderId)> {
        self.transponders().map(|(at, transponder)| (at, transponder.id))
    }

    /// Also if its frequency is a little different now: then its channels go along.
    fn place_of(&self, wanted: &Transponder) -> Option<usize> {
        let same =
            |t: &Transponder| (stream_id(t.id), network_id(t.id)) == (stream_id(wanted.id), network_id(wanted.id));
        let near = |t: &Transponder| same(t) && t.is_near(wanted) && distance(t.id, wanted.id) < 3;
        let mut known = self.transponders();
        let exact = self.ids().find(|&(_, id)| id == wanted.id).map(|(at, _)| at);
        exact.or_else(|| known.find(|(_, t)| near(t)).map(|(at, _)| at))
    }

    /// Takes the services out of the other transponders that are at most 2 MHz away: the same, announced twice.
    fn take_moved(&mut self, wanted: &Transponder, at: usize, services: &[Found]) -> HashMap<u16, Element> {
        let ids = |id| (stream_id(id), network_id(id));
        let others: Vec<usize> = self
            .ids()
            .filter(|&(other, id)| other != at && ids(id) == ids(wanted.id) && distance(id, wanted.id) < 3)
            .map(|(at, _)| at)
            .collect();
        let wanted: HashSet<u16> = services.iter().map(|found| found.service).collect();
        let mut moved = HashMap::new();
        for at in others {
            let Item::Element(ts) = &mut self.0.children[at] else { continue };
            ts.children.retain(|item| {
                let Item::Element(entry) = item else { return true };
                let service = attribute_number(entry.get("i"), 16) as u16;
                let take = entry.name == "S" && wanted.contains(&service);
                if take {
                    moved.entry(service).or_insert_with(|| entry.clone());
                }
                !take
            });
        }
        moved
    }
}

fn distance(a: TransponderId, b: TransponderId) -> u16 {
    a.freq_id().abs_diff(b.freq_id())
}

fn stream_id(id: TransponderId) -> u16 {
    (id.0 >> 16) as u16
}

fn network_id(id: TransponderId) -> u16 {
    id.0 as u16
}

fn is_present(entry: &Element) -> bool {
    let flags = attribute_number(entry.get("f"), 10);
    flags == 0 || flags & 5 != 0
}

fn service_mut(ts: &mut Element, service: u16) -> Option<&mut Element> {
    ts.elements_mut().find(|entry| entry.name == "S" && attribute_number(entry.get("i"), 16) as u16 == service)
}

fn push(parent: &mut Element, entry: Element) -> &mut Element {
    parent.children.push(Item::Element(entry));
    match parent.children.last_mut() {
        Some(Item::Element(entry)) => entry,
        _ => unreachable!("just pushed"),
    }
}

/// The attributes in the order of the old program.
fn new_entry(found: &Found, flag: &str) -> Element {
    let mut entry = Element::new("S");
    entry.set("i", Some(&format!("{:04x}", found.service)));
    entry.set("n", Some(""));
    found.describe(&mut entry);
    entry.set("num", Some("0"));
    entry.set("f", Some(flag));
    entry
}

impl Found {
    fn describe(&self, entry: &mut Element) {
        let mut hex = |name, value: u16| entry.set(name, Some(&format!("{value:x}")));
        if let Some(pids) = &self.pids {
            for (name, pid) in
                [("v", pids.video), ("a", pids.audio), ("p", pids.pcr), ("pmt", pids.pmt), ("tx", pids.teletext)]
            {
                hex(name, pid);
            }
        }
        hex("t", self.kind.into());
        if let Some(pids) = &self.pids {
            hex("vt", pids.format.into());
        }
        entry.set("n", Some(&self.name));
        entry.set("s", Some(if self.scrambled { "1" } else { "0" }));
    }
}

fn describe_tuning(ts: &mut Element, tuning: &Tuning) {
    let stated = ts.get("sys").map(|sys| attribute_number(Some(sys), 0));
    let mut put = |name, value: Option<u32>| ts.set(name, value.map(|value| value.to_string()).as_deref());
    let system = match tuning {
        Tuning::Satellite(satellite) => {
            put("frq", Some(satellite.frequency));
            put("inv", Some(satellite.inversion));
            put("sr", Some(satellite.symbol_rate));
            put("fec", Some(satellite.fec));
            put("pol", Some(u32::from(satellite.vertical) | u32::from(satellite.circular) << 1));
            put("mod", Some(satellite.modulation));
            let stream = satellite.stream.map(|stream| [stream.id, stream.scrambling_code, stream.mode]);
            for (at, name) in ["pli", "plc", "plm"].into_iter().enumerate() {
                put(name, stream.map(|values| values[at]));
            }
            match (satellite.system, &satellite.stream) {
                (System::Dvbs, _) => 0,
                // DVB-S2X, of which the lists do not know, is the same to them
                (System::Dvbs2, None) if stated == Some(12) => 12,
                (System::Dvbs2, None) => 1,
                (System::Dvbs2, Some(_)) => 12,
            }
        }
        Tuning::Cable(cable) => {
            put("frq", Some(cable.frequency));
            put("inv", Some(cable.inversion));
            put("sr", Some(cable.symbol_rate));
            put("fec", Some(cable.fec));
            put("mod", Some(cable.modulation));
            2
        }
        Tuning::Terrestrial(terrestrial) => {
            put("frq", Some(terrestrial.frequency.saturating_mul(1000)));
            put("inv", Some(terrestrial.inversion));
            put("bw", Some(terrestrial.bandwidth));
            put("hp", Some(terrestrial.fec_high));
            put("lp", Some(terrestrial.fec_low));
            put("con", Some(terrestrial.modulation));
            put("tm", Some(terrestrial.transmission));
            put("gi", Some(terrestrial.guard));
            put("hi", Some(terrestrial.hierarchy));
            put("pli", Some(terrestrial.stream));
            if terrestrial.second { 5 } else { 4 }
        }
    };
    put("sys", Some(system));
}

impl Bouquets {
    /// Takes out the bouquets of the providers of one satellite, or all of them: a scan makes new ones.
    pub fn clear_provided(&mut self, position: Option<i16>) {
        self.list.retain(|bouquet| {
            let mut positions =
                bouquet.element.elements().filter(|entry| entry.name == "S").map(position_of).peekable();
            let gone = match position {
                None => true,
                Some(position) => positions.peek().is_some() && positions.all(|other| other == position),
            };
            bouquet.user || !gone
        });
    }

    /// Adds channels to bouquets of the providers, which are made if they are not there; nothing is taken out.
    /// They are sorted by name, as the old program does it.
    pub fn provide(&mut self, bouquets: &[(String, Vec<ChannelId>)], lists: &Lists) {
        self.follow_moved(lists);
        let mut locked = HashSet::new();
        for bouquet in &self.list {
            let entries = bouquet.element.elements().filter(|entry| entry.get("l").is_some());
            locked.extend(entries.filter_map(|entry| resolve(entry, bouquet.user, lists)));
        }
        for (name, channels) in bouquets.iter().filter(|(_, channels)| !channels.is_empty()) {
            let found = self.list.iter().position(|bouquet| !bouquet.user && bouquet.info().name == name);
            let at = found.unwrap_or_else(|| {
                let mut element = Element::new("Bouquet");
                element.set("name", Some(name));
                self.list.push(Bouquet { user: false, element });
                self.list.len() - 1
            });
            self.list[at].fill(channels, &locked, lists);
            self.sort(at, Order::Name, lists);
        }
    }

    /// The channels of a network in the order given, in a bouquet of the user before all others. If there is one of
    /// that name, it keeps its place and what the user added.
    pub fn number(&mut self, name: &str, channels: &[ChannelId], lists: &Lists) {
        let found = self.list.iter().position(|bouquet| bouquet.user && bouquet.info().name == name);
        let at = found.unwrap_or_else(|| {
            let at = self.create(name);
            self.shift(at, 0);
            0
        });
        let bouquet = &mut self.list[at];
        bouquet.fill(channels, &HashSet::new(), lists);
        let order: HashMap<ChannelId, usize> = channels.iter().copied().zip(0..).collect();
        for radio in [false, true] {
            let mut places = bouquet.places(lists, radio);
            places.sort_by_key(|(_, id)| order.get(id).copied().unwrap_or(usize::MAX));
            bouquet.arrange(&places);
        }
    }

    /// Entries of provider bouquets name one frequency only. Where the scan has corrected it, they go along, or the
    /// channel would be in there a second time.
    fn follow_moved(&mut self, lists: &Lists) {
        for bouquet in self.list.iter_mut().filter(|bouquet| !bouquet.user) {
            for entry in bouquet.element.elements_mut().filter(|entry| resolve(entry, false, lists).is_none()) {
                // as if it were one of the user
                let found = resolve(entry, true, lists).and_then(|id| lists.channel(id));
                if let Some(channel) = found.filter(|channel| channel.transponder.is_some()) {
                    describe(entry, channel);
                }
            }
        }
    }
}

impl Bouquet {
    /// Adds those that are missing.
    fn fill(&mut self, channels: &[ChannelId], locked: &HashSet<ChannelId>, lists: &Lists) {
        let mut there: HashSet<ChannelId> =
            self.element.elements().filter_map(|entry| resolve(entry, self.user, lists)).collect();
        for channel in channels.iter().filter_map(|&id| lists.channel(id)) {
            if there.insert(channel.id) {
                let mut entry = Element::new("S");
                describe(&mut entry, channel);
                entry.set_flag("l", locked.contains(&channel.id));
                self.element.children.push(Item::Element(entry));
            }
        }
    }
}

fn position_of(entry: &Element) -> i16 {
    attribute_number(entry.get("s"), 10) as i16
}
