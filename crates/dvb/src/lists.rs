//! The channel and bouquet lists of an existing installation, read only.

use crate::tuners::Delivery;
use crate::{ChannelId, Error, Result, TransponderId};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;

/// First position given to a terrestrial or cable provider whose file states none.
const FIRST_TERRESTRIAL: i16 = 0xe11;
const FIRST_CABLE: i16 = 0xf01;

const RADIO: u8 = 2;

/// Values of the `f` attribute that mean the channel is on air: new or updated.
const PRESENT: i64 = 1 | 4;

#[derive(Default, Debug)]
pub struct Lists {
    pub channels: BTreeMap<ChannelId, Channel>,
    pub transponders: BTreeMap<TransponderId, Transponder>,
    /// What the channel list shows, in this order: favourites, providers, the rest.
    pub tv: Vec<Bouquet>,
    pub radio: Vec<Bouquet>,
    /// Files that were left out because they are missing or broken.
    pub problems: Vec<Error>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: ChannelId,
    /// None for a web channel, and for one that only a favourites file still knows.
    pub transponder: Option<TransponderId>,
    /// Orbital position in tenths of a degree, east positive.
    pub position: i16,
    pub name: String,
    /// The name the user gave the channel in the favourites.
    pub user_name: Option<String>,
    /// Counted from 1, television and radio apart.
    pub number: u32,
    /// As in the service descriptor of the SDT.
    pub service_type: u8,
    pub scrambled: bool,
    pub locked: bool,
    /// The address of a web channel.
    pub url: Option<String>,
    /// Whether the last scan found the channel.
    pub present: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Sd,
    Hd,
    Uhd,
}

impl Channel {
    pub fn display_name(&self) -> &str {
        self.user_name.as_deref().unwrap_or(&self.name)
    }

    pub fn is_radio(&self) -> bool {
        self.service_type == RADIO
    }

    /// Many senders announce plain television, so the name decides as well.
    pub fn quality(&self) -> Quality {
        let named_uhd = self.name.contains("UHD") || self.name.contains("4k");
        match self.service_type {
            0x1f => Quality::Uhd,
            0x01 | 0x19 if named_uhd => Quality::Uhd,
            0x11 | 0x19 => Quality::Hd,
            0x01 if self.name.ends_with("HD") => Quality::Hd,
            _ => Quality::Sd,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BouquetKind {
    /// Made by the user.
    User,
    Provider,
    /// All channels that no provider bouquet holds; its name is up to the language.
    Rest,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bouquet {
    pub name: String,
    pub kind: BouquetKind,
    pub locked: bool,
    pub channels: Vec<ChannelId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transponder {
    pub id: TransponderId,
    pub position: i16,
    pub tuning: Tuning,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tuning {
    Satellite(Satellite),
    Cable(Cable),
    Terrestrial(Terrestrial),
}

impl Tuning {
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Satellite(Satellite { system: System::Dvbs, .. }) => Delivery::Dvbs,
            Self::Satellite(_) => Delivery::Dvbs2,
            Self::Cable(_) => Delivery::Cable,
            Self::Terrestrial(Terrestrial { second: false, .. }) => Delivery::Terrestrial,
            Self::Terrestrial(_) => Delivery::Terrestrial2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Dvbs,
    Dvbs2,
}

/// The numbers of modulation, code rate and inversion are those of linux/dvb/frontend.h, as the files hold them.
#[derive(Clone, Debug, PartialEq)]
pub struct Satellite {
    pub system: System,
    /// In kHz, as sent by the satellite.
    pub frequency: u32,
    /// In symbols per second.
    pub symbol_rate: u32,
    pub vertical: bool,
    pub modulation: u32,
    pub fec: u32,
    pub inversion: u32,
    pub stream: Option<InputStream>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cable {
    /// In kHz.
    pub frequency: u32,
    /// In symbols per second.
    pub symbol_rate: u32,
    pub modulation: u32,
    pub fec: u32,
    pub inversion: u32,
}

/// Again with the numbers of linux/dvb/frontend.h, also for the bandwidth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terrestrial {
    /// DVB-T2.
    pub second: bool,
    /// In kHz.
    pub frequency: u32,
    pub bandwidth: u32,
    pub modulation: u32,
    pub transmission: u32,
    pub fec_high: u32,
    pub fec_low: u32,
    pub guard: u32,
    pub hierarchy: u32,
    pub inversion: u32,
    /// One of several streams of DVB-T2.
    pub stream: u32,
}

/// One of several streams on a DVB-S2 transponder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputStream {
    pub id: u32,
    pub scrambling_code: u32,
}

impl Lists {
    pub fn channel(&self, id: ChannelId) -> Option<&Channel> {
        self.channels.get(&id)
    }

    pub fn channels_of<'a>(&'a self, bouquet: &'a Bouquet) -> impl Iterator<Item = &'a Channel> {
        bouquet.channels.iter().filter_map(|id| self.channels.get(id))
    }

    /// By the shown name, without regard to case.
    pub fn find(&self, name: &str) -> Option<&Channel> {
        let matches = |c: &&Channel| c.present && c.display_name().to_lowercase() == name.to_lowercase();
        self.channels.values().find(matches)
    }
}

/// Reads the lists from a ZAPITDIR. Only a broken services.xml is an error, as without it nothing is left;
/// what is wrong with the other files goes into [`Lists::problems`].
pub fn load(dir: &Path) -> Result<Lists> {
    let mut problems = Vec::new();
    let services = match read(dir, "services.xml") {
        Err(Error::Io { path, source }) if source.kind() == ErrorKind::NotFound && dir.is_dir() => {
            problems.push(Error::Io { path, source });
            None
        }
        other => other?,
    };
    let mut optional = |name| match read(dir, name) {
        Ok(file) => file,
        // not every installation has all of them
        Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            problems.push(e);
            None
        }
    };
    let changes = optional("myservices.xml");
    let providers = optional("bouquets.xml");
    let favourites = optional("ubouquets.xml");

    let mut builder = Builder::default();
    for (file, broken_is_fatal) in [(services, true), (changes, false)] {
        match file.as_ref().map(File::parse).transpose() {
            Ok(Some(doc)) => builder.services(doc.root_element()),
            Ok(None) => {}
            Err(e) if broken_is_fatal => return Err(e),
            Err(e) => problems.push(e),
        }
    }
    for (file, kind) in [(providers, BouquetKind::Provider), (favourites, BouquetKind::User)] {
        match file.as_ref().map(File::parse).transpose() {
            Ok(Some(doc)) => builder.bouquets(doc.root_element(), kind),
            Ok(None) => {}
            Err(e) => problems.push(e),
        }
    }
    Ok(Lists { problems, ..builder.finish() })
}

struct File {
    path: std::path::PathBuf,
    text: String,
}

fn read(dir: &Path, name: &str) -> Result<Option<File>> {
    let path = dir.join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Some(File { path, text: without_comments(&decode(bytes)) })),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// Hand-written files are often Latin-1, whatever they declare.
fn decode(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| e.as_bytes().iter().map(|&b| char::from(b)).collect())
}

/// The old program takes a "--" inside a comment, the parser does not. Lines stay for its messages.
fn without_comments(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, comment)) = rest.split_once("<!--") {
        // one without an end is left for the parser to report
        let Some((inside, after)) = comment.split_once("-->") else { break };
        kept.push_str(before);
        kept.extend(inside.chars().filter(|&c| c == '\n'));
        rest = after;
    }
    kept + rest
}

impl File {
    fn parse(&self) -> Result<Document<'_>> {
        let options = ParsingOptions { allow_dtd: true, ..Default::default() };
        Document::parse_with_options(&self.text, options)
            .map_err(|source| Error::Xml { path: self.path.clone(), source })
    }
}

fn children<'a, 'i: 'a>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.has_tag_name(name))
}

/// An attribute as strtol reads it: base 0 goes by the prefix, garbage ends the number, none is 0.
fn number(node: Node, name: &str, base: u32) -> i64 {
    let text = node.attribute(name).unwrap_or("").trim_start();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    let (base, text) = match (base, hex) {
        (0 | 16, Some(digits)) => (16, digits),
        (0, None) if text.starts_with('0') => (8, text),
        (0, None) => (10, text),
        _ => (base, text),
    };
    let digits = text.chars().map_while(|c| c.to_digit(base));
    let value = digits.fold(0i64, |n, d| n.saturating_mul(base.into()).saturating_add(d.into()));
    if negative { -value } else { value }
}

/// Code rate, system and modulation of the oldest files, which put all three into one number.
fn split_fec(fec: u32) -> (System, u32, u32) {
    const QPSK: u32 = 0;
    const PSK_8: u32 = 9;
    const AUTO: u32 = 9;
    // 1/2 2/3 3/4 5/6 7/8 8/9 3/5 4/5 9/10
    const S2: [u32; 9] = [1, 2, 3, 5, 7, 8, 10, 4, 11];
    let s2 = |first: u32| S2.get((fec - first) as usize).copied().unwrap_or(AUTO);
    match fec {
        1..=8 => (System::Dvbs, QPSK, fec),
        0 | 9 => (System::Dvbs, QPSK, AUTO),
        10..=18 => (System::Dvbs2, QPSK, s2(10)),
        _ => (System::Dvbs2, PSK_8, s2(19)),
    }
}

fn satellite(ts: Node) -> Satellite {
    let value = |name| number(ts, name, 0) as u32;
    let (system, modulation, fec) = match ts.attribute("sys") {
        // 0 is DVB-S, 1 DVB-S2 and 12 DVB-S2X, which is DVB-S2 to the driver
        Some(_) if value("sys") == 0 => (System::Dvbs, value("mod"), value("fec")),
        Some(_) => (System::Dvbs2, value("mod"), value("fec")),
        None => split_fec(value("fec")),
    };
    // old files count in MHz and kilosymbols
    let frequency = match value("frq") {
        mhz @ ..20_000 => mhz * 1000,
        khz => (khz.saturating_add(500)) / 1000 * 1000,
    };
    let symbol_rate = match value("sr") {
        kilo @ ..50_000 => kilo * 1000,
        full => full,
    };
    let stream = (system == System::Dvbs2 && value("pli") != 0)
        .then(|| InputStream { id: value("pli"), scrambling_code: value("plc") })
        .filter(|stream| stream.id != u32::MAX);
    let (vertical, inversion) = (value("pol") & 1 == 1, value("inv"));
    Satellite { system, frequency, symbol_rate, vertical, modulation, fec, inversion, stream }
}

fn cable(ts: Node) -> Cable {
    let value = |name| number(ts, name, 0) as u32;
    let frequency = match value("frq") {
        hz @ 1_000_001.. => hz / 1000,
        khz => khz,
    };
    let [symbol_rate, modulation, fec, inversion] = ["sr", "mod", "fec", "inv"].map(value);
    Cable { frequency, symbol_rate, modulation, fec, inversion }
}

fn terrestrial(ts: Node) -> Terrestrial {
    /// The bit that stands for DVB-T2 in the old program.
    const DVB_T2: u32 = 5;
    let value = |name| number(ts, name, 0) as u32;
    let frequency = match value("frq") {
        khz @ ..1_000_000 => khz,
        hz => hz / 1000,
    };
    Terrestrial {
        second: value("sys") == DVB_T2,
        frequency,
        bandwidth: value("bw"),
        modulation: value("con"),
        transmission: value("tm"),
        fec_high: value("hp"),
        fec_low: value("lp"),
        guard: value("gi"),
        hierarchy: value("hi"),
        inversion: value("inv"),
        stream: value("pli"),
    }
}

/// A bouquet while it is read: hidden and missing entries still take part in the numbering.
struct Draft {
    name: String,
    kind: BouquetKind,
    hidden: bool,
    locked: bool,
    channels: Vec<ChannelId>,
}

#[derive(Default)]
struct Builder {
    lists: Lists,
    /// Positions of cable and terrestrial providers.
    providers: HashMap<String, i16>,
    terrestrials: i16,
    cables: i16,
    /// All channels with the same service, whatever their transponder.
    same_service: HashMap<u64, Vec<ChannelId>>,
    favourites: Vec<Draft>,
    provided: Vec<Draft>,
}

impl Builder {
    fn services(&mut self, root: Node) {
        for section in root.children().filter(Node::is_element) {
            let position = match section.tag_name().name() {
                "sat" => number(section, "position", 10) as i16,
                "cable" | "terrestrial" => self.provider_position(section),
                _ => continue,
            };
            for ts in children(section, "TS") {
                self.transponder(ts, position);
            }
        }
    }

    /// These have no orbital position, but the bouquets refer to them by one.
    fn provider_position(&mut self, section: Node) -> i16 {
        let name = section.attribute("name").unwrap_or("");
        if let Some(&known) = self.providers.get(name) {
            return known;
        }
        let (count, first) = match section.tag_name().name() {
            "cable" => (&mut self.cables, FIRST_CABLE),
            _ => (&mut self.terrestrials, FIRST_TERRESTRIAL),
        };
        let position = match number(section, "position", 10) as i16 {
            0 => {
                *count += 1;
                first + *count - 1
            }
            stated => stated,
        };
        self.providers.insert(name.to_owned(), position);
        position
    }

    fn transponder(&mut self, ts: Node, position: i16) {
        let (stream, network) = (number(ts, "id", 16) as u16, number(ts, "on", 16) as u16);
        let (tuning, freq_id) = match ts.parent().map(|p| p.tag_name().name()) {
            Some("cable") => {
                let cable = cable(ts);
                let freq_id = cable.frequency / 100;
                (Tuning::Cable(cable), freq_id)
            }
            Some("terrestrial") => {
                let terrestrial = terrestrial(ts);
                let freq_id = terrestrial.frequency / 1000;
                (Tuning::Terrestrial(terrestrial), freq_id)
            }
            _ => {
                let sat = satellite(ts);
                let freq_id = sat.frequency / 1000;
                (Tuning::Satellite(sat), freq_id)
            }
        };
        let id = TransponderId::new(freq_id as u16, position, network, stream);
        self.lists.transponders.entry(id).or_insert(Transponder { id, position, tuning });

        for s in children(ts, "S") {
            let service = number(s, "i", 16) as u16;
            let channel_id = ChannelId::new(service, network, stream, position, freq_id as u16);
            match s.attribute("action") {
                None | Some("add") => {}
                Some("remove") => {
                    self.remove(channel_id);
                    continue;
                }
                // a channel that is not there is not replaced either
                Some("replace") if self.remove(channel_id) => {}
                Some(_) => continue,
            }
            let flags = number(s, "f", 10);
            self.add(Channel {
                id: channel_id,
                transponder: Some(id),
                position,
                name: s.attribute("n").unwrap_or("").to_owned(),
                user_name: None,
                number: 0,
                service_type: number(s, "t", 16) as u8,
                scrambled: number(s, "s", 16) != 0,
                locked: false,
                url: None,
                present: flags == 0 || flags & PRESENT != 0,
            });
        }
    }

    /// The first entry of a channel counts.
    fn add(&mut self, channel: Channel) {
        if let std::collections::btree_map::Entry::Vacant(place) = self.lists.channels.entry(channel.id) {
            self.same_service.entry(channel.id.without_place()).or_default().push(channel.id);
            place.insert(channel);
        }
    }

    fn remove(&mut self, id: ChannelId) -> bool {
        if let Some(ids) = self.same_service.get_mut(&id.without_place()) {
            ids.retain(|&other| other != id);
        }
        self.lists.channels.remove(&id).is_some()
    }

    fn bouquets(&mut self, root: Node, kind: BouquetKind) {
        for node in children(root, "Bouquet") {
            let mut draft = Draft {
                name: node.attribute("name").unwrap_or("Unknown").to_owned(),
                kind,
                hidden: node.attribute("hidden") == Some("1"),
                locked: node.attribute("locked") == Some("1"),
                channels: Vec::new(),
            };
            let mut seen = HashSet::new();
            for s in children(node, "S") {
                if let Some(id) = self.bouquet_entry(s, kind).filter(|&id| seen.insert(id)) {
                    draft.channels.push(id);
                }
            }
            match kind {
                BouquetKind::User => self.favourites.push(draft),
                _ => self.provided.push(draft),
            }
        }
    }

    fn bouquet_entry(&mut self, s: Node, kind: BouquetKind) -> Option<ChannelId> {
        let position = number(s, "s", 10) as i16;
        let freq_id = match number(s, "frq", 10) as u16 {
            khz @ 20_001.. => khz / 1000,
            mhz => mhz,
        };
        let url = s.attribute("u");
        let id = match url {
            Some(url) => ChannelId::from_url(url),
            None => {
                let [service, network, stream] = ["i", "on", "t"].map(|name| number(s, name, 16) as u16);
                ChannelId::new(service, network, stream, position, freq_id)
            }
        };
        let user = kind == BouquetKind::User;
        let found = match self.lists.channels.contains_key(&id) {
            true => Some(id),
            false if url.is_none() && (user || self.cable_only()) => self.nearby(id, position, freq_id),
            false => None,
        };
        let id = match found {
            Some(id) => id,
            // the user's own entries keep their place and number until the channel is back
            None if user => {
                let radio = url.is_some() && number(s, "r", 10) != 0;
                self.add(Channel {
                    id,
                    transponder: None,
                    position: if url.is_some() { 0 } else { position },
                    name: s.attribute("n").unwrap_or("").to_owned(),
                    user_name: None,
                    number: 0,
                    service_type: if radio { RADIO } else { 1 },
                    scrambled: false,
                    locked: false,
                    url: url.map(str::to_owned),
                    present: url.is_some(),
                });
                id
            }
            None => return None,
        };
        let channel = self.lists.channels.get_mut(&id)?;
        channel.locked = number(s, "l", 10) != 0;
        if let Some(name) = s.attribute("un").filter(|name| user && !name.is_empty()) {
            channel.user_name = Some(name.to_owned());
        }
        Some(id)
    }

    fn cable_only(&self) -> bool {
        self.lists.transponders.values().all(|t| matches!(t.tuning, Tuning::Cable(_)))
    }

    /// The same service on a transponder that moved by up to 2 MHz, so that old favourites live on.
    /// Only satellites are told apart by position: there is hardly a second cable or terrestrial provider.
    fn nearby(&self, id: ChannelId, position: i16, freq_id: u16) -> Option<ChannelId> {
        let candidates = self.same_service.get(&id.without_place())?;
        let fits = |other: &ChannelId| {
            let Some(transponder) = self.lists.channels.get(other).and_then(|c| c.transponder) else { return false };
            let satellite = matches!(self.lists.transponders[&transponder].tuning, Tuning::Satellite(_));
            transponder.freq_id().abs_diff(freq_id) < 3
                && (!satellite || self.lists.transponders[&transponder].position == position)
        };
        candidates.iter().copied().filter(fits).min()
    }

    fn finish(mut self) -> Lists {
        let channels = &self.lists.channels;
        let key = |name: &str| name.to_ascii_lowercase().into_bytes();
        let by_name = |ids: &mut Vec<ChannelId>, name: fn(&Channel) -> &str| {
            ids.sort_by_cached_key(|id| key(name(&channels[id])));
        };

        for draft in &mut self.provided {
            // sorted before the favourites bring the user's own names in
            by_name(&mut draft.channels, |c| &c.name);
        }
        self.provided.sort_by_cached_key(|draft| key(&draft.name));

        let provided: HashSet<ChannelId> = self.provided.iter().flat_map(|draft| &draft.channels).copied().collect();
        let unused = |c: &&Channel| c.present && c.url.is_none() && !provided.contains(&c.id);
        let mut rest: Vec<ChannelId> = channels.values().filter(unused).map(|c| c.id).collect();
        by_name(&mut rest, Channel::display_name);

        let mut drafts = self.favourites;
        drafts.append(&mut self.provided);
        let name = if drafts.is_empty() { "All Channels" } else { "Other" }.to_owned();
        drafts.push(Draft { name, kind: BouquetKind::Rest, hidden: false, locked: false, channels: rest });

        let mut lists = self.lists;
        let (mut tv, mut radio) = (1, 1);
        for draft in drafts {
            for id in &draft.channels {
                let Some(channel) = lists.channels.get_mut(id) else { continue };
                if channel.number == 0 {
                    let next = if channel.is_radio() { &mut radio } else { &mut tv };
                    channel.number = *next;
                    *next += 1;
                }
                channel.locked |= draft.locked;
            }
            if draft.hidden {
                continue;
            }
            let shown = draft.channels.into_iter().filter(|id| lists.channels[id].present);
            let (radio, tv): (Vec<_>, Vec<_>) = shown.partition(|id| lists.channels[id].is_radio());
            for (list, channels) in [(&mut lists.tv, tv), (&mut lists.radio, radio)] {
                if !channels.is_empty() {
                    list.push(Bouquet { name: draft.name.clone(), kind: draft.kind, locked: draft.locked, channels });
                }
            }
        }
        lists
    }
}

#[cfg(test)]
pub(crate) mod tests;
