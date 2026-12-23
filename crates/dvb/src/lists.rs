//! The channel and bouquet lists of an existing installation, read only; see [`crate::edit`] for changes.

use crate::tuners::Delivery;
use crate::webchannels::{self, WebChannel, WebList};
use crate::{ChannelId, Error, Result, TransponderId};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;

/// First position given to a terrestrial or cable provider whose file states none.
pub(crate) const FIRST_TERRESTRIAL: i16 = 0xe11;
pub(crate) const FIRST_CABLE: i16 = 0xf01;

const RADIO: u8 = 2;

/// Of linux/dvb/frontend.h: what the driver finds out itself.
pub(crate) const FEC_AUTO: u32 = 9;
pub(crate) const QAM_AUTO: u32 = 6;
pub(crate) const INVERSION_AUTO: u32 = 2;

/// Values of the `f` attribute that mean the channel is on air: new or updated.
const NEW: i64 = 1;
const PRESENT: i64 = NEW | 4;

#[derive(Default, Debug)]
pub struct Lists {
    pub channels: BTreeMap<ChannelId, Channel>,
    pub transponders: BTreeMap<TransponderId, Transponder>,
    /// The names of the satellites and providers by position.
    pub sources: BTreeMap<i16, String>,
    /// What the channel list shows, in this order: favourites, providers, the rest, the web.
    pub tv: Vec<Bouquet>,
    pub radio: Vec<Bouquet>,
    /// The web channels of the lists. One that only a favourites file knows is not here.
    pub web: HashMap<ChannelId, WebChannel>,
    /// The addresses of the XMLTV guides the lists name.
    pub web_guides: Vec<String>,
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
    /// The last search found it for the first time.
    pub is_new: bool,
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
    /// From a list of web channels.
    Web,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bouquet {
    pub name: String,
    pub kind: BouquetKind,
    pub locked: bool,
    /// Marked for the guide scan.
    pub scanned: bool,
    pub channels: Vec<ChannelId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transponder {
    pub id: TransponderId,
    pub position: i16,
    pub tuning: Tuning,
}

impl Transponder {
    /// Likely the same one, whatever else is said about it: a scan reads only one of the two.
    pub fn is_near(&self, other: &Self) -> bool {
        self.position == other.position
            && match (&self.tuning, &other.tuning) {
                (Tuning::Satellite(a), Tuning::Satellite(b)) => {
                    a.vertical == b.vertical && a.frequency.abs_diff(b.frequency) <= 3000 && a.stream == b.stream
                }
                (Tuning::Cable(a), Tuning::Cable(b)) => a.frequency.abs_diff(b.frequency) <= 3000,
                (Tuning::Terrestrial(a), Tuning::Terrestrial(b)) => a.frequency == b.frequency && a.stream == b.stream,
                _ => false,
            }
    }

    /// Tuning to the other one would do the same.
    pub fn is_same(&self, other: &Self) -> bool {
        let fec = |a, b| a == b || a == FEC_AUTO || b == FEC_AUTO;
        let modulation = |a, b| a == b || a == QAM_AUTO || b == QAM_AUTO;
        self.is_near(other)
            && match (&self.tuning, &other.tuning) {
                (Tuning::Satellite(a), Tuning::Satellite(b)) => {
                    a.symbol_rate == b.symbol_rate
                        && a.system == b.system
                        && a.modulation == b.modulation
                        && fec(a.fec, b.fec)
                }
                (Tuning::Cable(a), Tuning::Cable(b)) => {
                    a.symbol_rate == b.symbol_rate && fec(a.fec, b.fec) && modulation(a.modulation, b.modulation)
                }
                (Tuning::Terrestrial(a), Tuning::Terrestrial(b)) => {
                    a.bandwidth == b.bandwidth
                        && fec(a.fec_high, b.fec_high)
                        && fec(a.fec_low, b.fec_low)
                        && modulation(a.modulation, b.modulation)
                }
                _ => false,
            }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tuning {
    Satellite(Satellite),
    Cable(Cable),
    Terrestrial(Terrestrial),
}

impl Tuning {
    /// The frequency as the ids have it: in MHz, for cable in steps of 100 kHz.
    pub fn freq_id(&self) -> u16 {
        let id = match self {
            // rounded, as the lists are read
            Self::Satellite(satellite) => satellite.frequency.saturating_add(500) / 1000,
            Self::Cable(cable) => cable.frequency / 100,
            Self::Terrestrial(terrestrial) => terrestrial.frequency / 1000,
        };
        id as u16
    }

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
    /// Or right-handed, if the polarisation is circular.
    pub vertical: bool,
    /// Received like the linear one with the same voltage.
    pub circular: bool,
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
    /// 0 root, 1 gold, 2 combo.
    pub mode: u32,
}

impl Bouquet {
    /// The favourites are known by their name; shown is one in the language of the viewer.
    pub fn is_favourites(&self) -> bool {
        self.kind == BouquetKind::User && self.name.eq_ignore_ascii_case(crate::edit::FAVOURITES)
    }
}

impl Lists {
    pub fn channel(&self, id: ChannelId) -> Option<&Channel> {
        self.channels.get(&id)
    }

    pub fn channels_of<'a>(&'a self, bouquet: &'a Bouquet) -> impl Iterator<Item = &'a Channel> {
        bouquet.channels.iter().filter_map(|id| self.channels.get(id))
    }

    /// The channel with a number, as entered on the remote control.
    pub fn by_number(&self, number: u32, radio: bool) -> Option<&Channel> {
        self.channels.values().find(|c| c.present && c.is_radio() == radio && c.number == number && number != 0)
    }

    /// Bouquets then go by service, as the positions of cable providers are not to be relied on.
    pub fn cable_only(&self) -> bool {
        self.transponders.values().all(|t| matches!(t.tuning, Tuning::Cable(_)))
    }

    /// By the shown name, without regard to case.
    pub fn find(&self, name: &str) -> Option<&Channel> {
        let matches = |c: &&Channel| c.present && c.display_name().to_lowercase() == name.to_lowercase();
        self.channels.values().find(matches)
    }
}

/// Reads the lists from a ZAPITDIR. Only a broken services.xml is an error, as without it nothing is left;
/// what is wrong with the other files goes into [`Lists::problems`].
///
/// The channels are numbered anew.
pub fn load(dir: &Path) -> Result<Lists> {
    load_with(dir, false, &[])
}

/// As [`load`]. With `keep_numbers`, the setting keep_channel_numbers, a stored number counts, and the others go
/// on behind the highest. Then [`crate::edit::Services::set_numbers`] and [`crate::edit::save_web_numbers`] have to
/// write them down.
///
/// `web` are the lists of web channels in the order of the bouquets.
pub fn load_with(dir: &Path, keep_numbers: bool, web: &[WebList]) -> Result<Lists> {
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
    let web_numbers = if keep_numbers { optional("webchannels.xml") } else { None };

    let mut builder = Builder { keep_numbers, ..Default::default() };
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
    for list in webchannels::told_apart(web) {
        builder.web(&list);
    }
    match web_numbers.as_ref().map(File::parse).transpose() {
        Ok(Some(doc)) => builder.web_numbers(doc.root_element()),
        Ok(None) => {}
        Err(e) => problems.push(e),
    }
    Ok(Lists { problems, ..builder.finish() })
}

pub(crate) struct File {
    path: std::path::PathBuf,
    text: String,
}

pub(crate) fn read(dir: &Path, name: &str) -> Result<Option<File>> {
    let path = dir.join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Some(File::new(&path, &decode(bytes)))),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// Hand-written files are often Latin-1, whatever they declare.
pub(crate) fn decode(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| e.as_bytes().iter().map(|&b| char::from(b)).collect())
}

/// The old program takes a "--" inside a comment, the parser does not. Lines stay for its messages.
pub(crate) fn without_comments(text: &str) -> String {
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
    pub fn new(path: &Path, text: &str) -> Self {
        Self { path: path.into(), text: without_comments(text) }
    }

    pub fn parse(&self) -> Result<Document<'_>> {
        let options = ParsingOptions { allow_dtd: true, ..Default::default() };
        Document::parse_with_options(&self.text, options)
            .map_err(|source| Error::Xml { path: self.path.clone(), source })
    }
}

pub(crate) fn children<'a, 'i: 'a>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.has_tag_name(name))
}

/// An attribute as strtol reads it: base 0 goes by the prefix, garbage ends the number, none is 0.
pub(crate) fn attribute_number(value: Option<&str>, base: u32) -> i64 {
    let text = value.unwrap_or("").trim_start();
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

fn number(node: Node, name: &str, base: u32) -> i64 {
    attribute_number(node.attribute(name), base)
}

/// Code rate, system and modulation of the oldest files, which put all three into one number.
fn split_fec(fec: u32) -> (System, u32, u32) {
    const QPSK: u32 = 0;
    const PSK_8: u32 = 9;
    // 1/2 2/3 3/4 5/6 7/8 8/9 3/5 4/5 9/10
    const S2: [u32; 9] = [1, 2, 3, 5, 7, 8, 10, 4, 11];
    let s2 = |first: u32| S2.get((fec - first) as usize).copied().unwrap_or(FEC_AUTO);
    match fec {
        1..=8 => (System::Dvbs, QPSK, fec),
        0 | 9 => (System::Dvbs, QPSK, FEC_AUTO),
        10..=18 => (System::Dvbs2, QPSK, s2(10)),
        _ => (System::Dvbs2, PSK_8, s2(19)),
    }
}

/// The files have 0 for a missing mode, which is gold then.
pub(crate) fn gold(mode: u32) -> u32 {
    if mode == 0 { 1 } else { mode }
}

fn satellite<'a>(ts: impl Fn(&str) -> Option<&'a str>) -> Satellite {
    let value = |name| attribute_number(ts(name), 0) as u32;
    let (system, modulation, fec) = match ts("sys") {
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
        .then(|| InputStream { id: value("pli"), scrambling_code: value("plc"), mode: gold(value("plm")) })
        .filter(|stream| stream.id != u32::MAX);
    let (vertical, circular, inversion) = (value("pol") & 1 != 0, value("pol") & 2 != 0, value("inv"));
    Satellite { system, frequency, symbol_rate, vertical, circular, modulation, fec, inversion, stream }
}

fn cable<'a>(ts: impl Fn(&str) -> Option<&'a str>) -> Cable {
    let value = |name| attribute_number(ts(name), 0) as u32;
    let frequency = match value("frq") {
        hz @ 1_000_001.. => hz / 1000,
        khz => khz,
    };
    let [symbol_rate, modulation, fec, inversion] = ["sr", "mod", "fec", "inv"].map(value);
    Cable { frequency, symbol_rate, modulation, fec, inversion }
}

fn terrestrial<'a>(ts: impl Fn(&str) -> Option<&'a str>) -> Terrestrial {
    /// The bit that stands for DVB-T2 in the old program.
    const DVB_T2: u32 = 5;
    let value = |name| attribute_number(ts(name), 0) as u32;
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

/// What a TS element says, for the section it is in.
pub(crate) fn tuning<'a>(section: &str, ts: impl Fn(&str) -> Option<&'a str>) -> Tuning {
    match section {
        "cable" => Tuning::Cable(cable(ts)),
        "terrestrial" => Tuning::Terrestrial(terrestrial(ts)),
        _ => Tuning::Satellite(satellite(ts)),
    }
}

/// The id service 0 of a TS element would have.
pub(crate) fn channel_base<'a>(section: &str, position: i16, ts: impl Fn(&str) -> Option<&'a str>) -> ChannelId {
    let [stream, network] = ["id", "on"].map(|name| attribute_number(ts(name), 16) as u16);
    ChannelId::new(0, network, stream, position, tuning(section, ts).freq_id())
}

/// Positions of the sections of services.xml, asked for in the order of the file.
#[derive(Default)]
pub(crate) struct Places {
    providers: HashMap<String, i16>,
    terrestrials: i16,
    cables: i16,
}

impl Places {
    /// None for an element that is no section. Cable and terrestrial providers have no orbital position, but
    /// the bouquets refer to them by one.
    pub fn position<'a>(&mut self, section: &str, attribute: impl Fn(&str) -> Option<&'a str>) -> Option<i16> {
        let stated = attribute_number(attribute("position"), 10) as i16;
        let (count, first) = match section {
            "sat" => return Some(stated),
            "cable" => (&mut self.cables, FIRST_CABLE),
            "terrestrial" => (&mut self.terrestrials, FIRST_TERRESTRIAL),
            _ => return None,
        };
        let name = attribute("name").unwrap_or("");
        if let Some(&known) = self.providers.get(name) {
            return Some(known);
        }
        let position = match stated {
            0 => {
                *count += 1;
                first + *count - 1
            }
            stated => stated,
        };
        self.providers.insert(name.to_owned(), position);
        Some(position)
    }
}

/// The channel an entry of a bouquet names, whether it exists or not.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub id: ChannelId,
    position: i16,
    freq_id: u16,
}

impl Place {
    pub fn of<'a>(entry: impl Fn(&str) -> Option<&'a str>) -> Self {
        let position = attribute_number(entry("s"), 10) as i16;
        let freq_id = match attribute_number(entry("frq"), 10) as u16 {
            khz @ 20_001.. => khz / 1000,
            mhz => mhz,
        };
        let id = match entry("u") {
            Some(url) => ChannelId::from_url(url),
            None => {
                let [service, network, stream] = ["i", "on", "t"].map(|name| attribute_number(entry(name), 16) as u16);
                ChannelId::new(service, network, stream, position, freq_id)
            }
        };
        Self { id, position, freq_id }
    }
}

/// The same service on a transponder that moved by up to 2 MHz, so that old favourites live on.
/// Only satellites are told apart by position: there is hardly a second cable or terrestrial provider.
pub(crate) fn nearby(lists: &Lists, same: impl Iterator<Item = ChannelId>, place: Place) -> Option<ChannelId> {
    let fits = |other: &ChannelId| {
        let Some(transponder) = lists.channels.get(other).and_then(|c| c.transponder) else { return false };
        let satellite = matches!(lists.transponders[&transponder].tuning, Tuning::Satellite(_));
        transponder.freq_id().abs_diff(place.freq_id) < 3
            && (!satellite || lists.transponders[&transponder].position == place.position)
    };
    same.filter(fits).min()
}

/// A bouquet while it is read: hidden and missing entries still take part in the numbering.
struct Draft {
    name: String,
    kind: BouquetKind,
    hidden: bool,
    locked: bool,
    scanned: bool,
    channels: Vec<ChannelId>,
}

#[derive(Default)]
struct Builder {
    lists: Lists,
    places: Places,
    /// Whether the numbers in the files count, and those taken so far, television and radio apart.
    keep_numbers: bool,
    taken: [BTreeSet<u32>; 2],
    /// All channels with the same service, whatever their transponder.
    same_service: HashMap<u64, Vec<ChannelId>>,
    favourites: Vec<Draft>,
    provided: Vec<Draft>,
    web: Vec<Draft>,
}

impl Builder {
    fn services(&mut self, root: Node) {
        for section in root.children().filter(Node::is_element) {
            let name = section.tag_name().name();
            let Some(position) = self.places.position(name, |name| section.attribute(name)) else { continue };
            if let Some(source) = section.attribute("name") {
                self.lists.sources.entry(position).or_insert_with(|| source.to_owned());
            }
            for ts in children(section, "TS") {
                self.transponder(ts, name, position);
            }
        }
    }

    fn transponder(&mut self, ts: Node, section: &str, position: i16) {
        let (stream, network) = (number(ts, "id", 16) as u16, number(ts, "on", 16) as u16);
        let tuning = tuning(section, |name| ts.attribute(name));
        let freq_id = tuning.freq_id();
        let id = TransponderId::new(freq_id, position, network, stream);
        self.lists.transponders.entry(id).or_insert(Transponder { id, position, tuning });

        for s in children(ts, "S") {
            let service = number(s, "i", 16) as u16;
            let channel_id = ChannelId::new(service, network, stream, position, freq_id);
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
            let service_type = number(s, "t", 16) as u8;
            let kept_number = self.take_number(s, service_type == RADIO);
            self.add(Channel {
                id: channel_id,
                transponder: Some(id),
                position,
                name: s.attribute("n").unwrap_or("").to_owned(),
                user_name: None,
                number: kept_number,
                service_type,
                scrambled: number(s, "s", 16) != 0,
                locked: false,
                url: None,
                present: flags == 0 || flags & PRESENT != 0,
                is_new: flags & NEW != 0,
            });
        }
    }

    /// The number in the file. 0 if it is of no use: numbers are given anew, or another channel has it.
    fn take_number(&mut self, entry: Node, radio: bool) -> u32 {
        let number = u32::try_from(number(entry, "num", 10)).unwrap_or(0);
        let free = self.keep_numbers && number != 0 && self.taken[usize::from(radio)].insert(number);
        if free { number } else { 0 }
    }

    fn web_numbers(&mut self, root: Node) {
        // after a scan the channels of the tuner come first
        let scanned = self.lists.channels.values().any(|c| c.transponder.is_some());
        if scanned && self.taken.iter().all(BTreeSet::is_empty) {
            return;
        }
        for entry in root.children().filter(Node::is_element) {
            let id = entry.attribute("id").and_then(|id| id.trim().parse().ok()).filter(|id: &ChannelId| id.is_web());
            let Some(radio) = id.and_then(|id| self.lists.channel(id)).map(Channel::is_radio) else { continue };
            let number = self.take_number(entry, radio);
            if let Some(channel) = id.and_then(|id| self.lists.channels.get_mut(&id)).filter(|_| number != 0) {
                channel.number = number;
            }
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
                scanned: node.attribute("epg") == Some("1"),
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
        let place = Place::of(|name| s.attribute(name));
        let (id, url) = (place.id, s.attribute("u"));
        let user = kind == BouquetKind::User;
        let found = match self.lists.channels.contains_key(&id) {
            true => Some(id),
            false if url.is_none() && (user || self.lists.cable_only()) => self.nearby(place),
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
                    position: if url.is_some() { 0 } else { place.position },
                    name: s.attribute("n").unwrap_or("").to_owned(),
                    user_name: None,
                    number: 0,
                    service_type: if radio { RADIO } else { 1 },
                    scrambled: false,
                    locked: false,
                    url: url.map(str::to_owned),
                    present: url.is_some(),
                    is_new: false,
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

    fn web(&mut self, list: &WebList) {
        self.lists.web_guides.extend(list.guides.iter().cloned());
        for entry in &list.entries {
            let id = ChannelId::from_url(&entry.url);
            let more = entry.resolved(&self.lists);
            let service_type = if list.radio { RADIO } else { 1 };
            match self.lists.channels.get_mut(&id) {
                // a favourite
                Some(known) if known.url.as_ref() == Some(&entry.url) => {
                    known.name.clone_from(&entry.name);
                    known.service_type = service_type;
                }
                Some(_) => continue,
                None => self.add(Channel {
                    id,
                    transponder: None,
                    position: 0,
                    name: entry.name.clone(),
                    user_name: None,
                    number: 0,
                    service_type,
                    scrambled: false,
                    locked: false,
                    url: Some(entry.url.clone()),
                    present: true,
                    is_new: false,
                }),
            }
            self.lists.web.entry(id).or_insert(more);
            let at = self.web.iter().position(|draft| draft.name == entry.bouquet).unwrap_or_else(|| {
                let (name, kind) = (entry.bouquet.clone(), BouquetKind::Web);
                self.web.push(Draft { name, kind, hidden: false, locked: false, scanned: false, channels: Vec::new() });
                self.web.len() - 1
            });
            if !self.web[at].channels.contains(&id) {
                self.web[at].channels.push(id);
            }
        }
    }

    fn nearby(&self, place: Place) -> Option<ChannelId> {
        nearby(&self.lists, self.same_service.get(&place.id.without_place())?.iter().copied(), place)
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
        drafts.push(Draft {
            name,
            kind: BouquetKind::Rest,
            hidden: false,
            locked: false,
            scanned: false,
            channels: rest,
        });
        drafts.append(&mut self.web);

        let mut lists = self.lists;
        let [mut tv, mut radio] = self.taken.map(|taken| taken.last().map_or(1, |last| last.saturating_add(1)));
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
                    list.push(Bouquet {
                        name: draft.name.clone(),
                        kind: draft.kind,
                        locked: draft.locked,
                        scanned: draft.scanned,
                        channels,
                    });
                }
            }
        }
        lists
    }
}

#[cfg(test)]
pub(crate) mod tests;
