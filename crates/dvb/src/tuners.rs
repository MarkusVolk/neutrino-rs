//! The tuners of the box: what each can receive, and how frontend.conf sets it up.

use crate::options::Site;
use crate::{Error, Result};
use nn_config::KeyValues;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const FILE: &str = "frontend.conf";

/// First position of the numbers that stand for a cable or terrestrial provider.
const TERRESTRIAL: i16 = 0xe00;
const CABLE: i16 = 0xf00;

/// Adapter and number of a frontend. The order is that in which tuners are given away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TunerId {
    pub adapter: u32,
    pub number: u32,
}

impl TunerId {
    /// The demux of its own that everything but live TV reads from.
    pub fn demux(self) -> u32 {
        self.number + 1
    }
}

/// How a signal is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Dvbs,
    Dvbs2,
    Cable,
    Terrestrial,
    Terrestrial2,
}

/// What a tuner can receive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deliveries(u8);

impl Deliveries {
    pub const SATELLITE: Self = Self(1 << Delivery::Dvbs as u8 | 1 << Delivery::Dvbs2 as u8);

    pub fn contains(self, delivery: Delivery) -> bool {
        self.0 & 1 << delivery as u8 != 0
    }

    pub fn satellite(self) -> bool {
        self.0 & Self::SATELLITE.0 != 0
    }

    fn cable(self) -> bool {
        self.contains(Delivery::Cable)
    }

    fn terrestrial(self) -> bool {
        self.contains(Delivery::Terrestrial) || self.contains(Delivery::Terrestrial2)
    }

    /// More than one kind of signal, of which the user may allow only one.
    pub fn hybrid(self) -> bool {
        [self.satellite(), self.cable(), self.terrestrial()].into_iter().filter(|&has| has).count() > 1
    }
}

impl FromIterator<Delivery> for Deliveries {
    fn from_iter<I: IntoIterator<Item = Delivery>>(list: I) -> Self {
        Self(list.into_iter().fold(0, |bits, delivery| bits | 1 << delivery as u8))
    }
}

/// Oscillators and the border between the bands, in MHz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lnb {
    pub low: u32,
    pub high: u32,
    pub switch: u32,
}

impl Default for Lnb {
    fn default() -> Self {
        Self { low: 9750, high: 10600, switch: 11700 }
    }
}

impl Lnb {
    pub fn high_band(self, frequency: u32) -> bool {
        frequency >= self.switch * 1000
    }

    /// Intermediate frequency in kHz, and whether it takes the high band.
    pub(crate) fn convert(self, frequency: u32) -> (u32, bool) {
        let high = self.high_band(frequency);
        let oscillator = if high { self.high } else { self.low };
        (frequency.abs_diff(oscillator * 1000), high)
    }
}

/// The switch between dish and tuner, numbered as in frontend.conf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Diseqc {
    #[default]
    None,
    Mini,
    Smatv,
    V1_0,
    V1_1,
    V1_2,
    /// Both kinds of switches, in an order that can be set.
    Advanced,
    Unicable,
    /// Also called JESS.
    Unicable2,
}

impl Diseqc {
    const ALL: [Self; 9] = [
        Self::None,
        Self::Mini,
        Self::Smatv,
        Self::V1_0,
        Self::V1_1,
        Self::V1_2,
        Self::Advanced,
        Self::Unicable,
        Self::Unicable2,
    ];

    pub fn is_unicable(self) -> bool {
        matches!(self, Self::Unicable | Self::Unicable2)
    }
}

/// How the tuner is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Unused,
    /// On a cable of its own, with nobody behind it.
    #[default]
    Own,
    /// As `Own`, but others are linked to it.
    Master,
    /// Its signal is looped through the tuner with this number, so both share polarisation and band.
    Loop(u32),
    /// On a cable of its own to the dish of the tuner with this number.
    Twin(u32),
}

impl Mode {
    pub fn is_linked(self) -> bool {
        matches!(self, Self::Loop(_) | Self::Twin(_))
    }
}

/// The settings of one satellite at one tuner. Switch inputs count from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SatelliteSetup {
    pub configured: bool,
    /// The input for all kinds of switches but the two below; the bank for unicable.
    pub input: Option<u8>,
    pub committed: Option<u8>,
    pub uncommitted: Option<u8>,
    /// Where the motor has stored the position; 0 is none.
    pub motor: u8,
    pub usals: bool,
    pub lnb: Lnb,
    pub in_scan: i32,
    /// Kept for the old program, which does not use it either.
    pub order: i32,
}

impl SatelliteSetup {
    /// Of the twelve numbers in the file; fewer do not count.
    fn parse(text: &str) -> Option<Self> {
        let values: Vec<i32> = text.split(',').map(integer).collect();
        let [_, input, committed, uncommitted, motor, order, low, high, switch, in_scan, usals, configured, ..] =
            values[..]
        else {
            return None;
        };
        let input_of = |value| u8::try_from(value).ok();
        let mhz = |value| u32::try_from(value).unwrap_or(0).min(100_000);
        Some(Self {
            configured: configured != 0,
            input: input_of(input),
            committed: input_of(committed),
            uncommitted: input_of(uncommitted),
            motor: input_of(motor).unwrap_or(0),
            usals: usals != 0,
            lnb: Lnb { low: mhz(low), high: mhz(high), switch: mhz(switch) },
            in_scan,
            order,
        })
    }

    fn to_text(self, position: i16) -> String {
        let input = |value: Option<u8>| value.map_or(-1, i32::from);
        let Lnb { low, high, switch } = self.lnb;
        let list = [input(self.input), input(self.committed), input(self.uncommitted), self.motor.into(), self.order];
        let [diseqc, committed, uncommitted, motor, order] = list;
        let (in_scan, usals, configured) = (self.in_scan, i32::from(self.usals), i32::from(self.configured));
        format!(
            "{position},{diseqc},{committed},{uncommitted},{motor},{order},{low},{high},{switch},{in_scan},{usals},{configured}"
        )
    }
}

/// The place of a tuner on a cable that several share.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unicable {
    /// Counted from 0.
    pub slot: u8,
    /// Its frequency in MHz.
    pub frequency: u32,
    /// 0 is none.
    pub pin: u8,
}

/// What frontend.conf says about one tuner, and where the box stands for the motor.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontendConfig {
    pub mode: Mode,
    pub diseqc: Diseqc,
    /// How often a switch command is sent again.
    pub repeats: u8,
    pub unicable: Unicable,
    /// The committed switch gets its command before the uncommitted one.
    pub committed_first: bool,
    /// All satellites by USALS.
    pub usals: bool,
    pub rotor_swap: bool,
    /// The motor gets 18 V, whatever the channel needs.
    pub high_voltage: bool,
    /// Tenths of a degree in a second; 0 does not wait for the motor.
    pub motor_speed: u32,
    /// Where the motor stands.
    pub rotor_position: i16,
    /// A tuner for several kinds of signals: 1 only cable, 2 only terrestrial, 3 only satellite.
    pub only: u32,
    /// Feeds the terrestrial antenna.
    pub powered: bool,
    /// By orbital position; the others have a universal LNB and no switch.
    pub satellites: BTreeMap<i16, SatelliteSetup>,
    pub site: Site,
}

impl Default for FrontendConfig {
    fn default() -> Self {
        Self {
            mode: Mode::Own,
            diseqc: Diseqc::None,
            repeats: 0,
            unicable: Unicable::default(),
            committed_first: false,
            usals: false,
            rotor_swap: false,
            high_voltage: false,
            motor_speed: 18,
            rotor_position: 0,
            only: 0,
            powered: false,
            satellites: BTreeMap::new(),
            site: Site::default(),
        }
    }
}

impl FrontendConfig {
    /// Reads frontend.conf and zapit.conf in the ZAPITDIR; the defaults without the files.
    pub fn load(dir: &Path, adapter: u32, number: u32) -> Result<Self> {
        let mut config = Self::read(&read(dir)?.unwrap_or_default(), TunerId { adapter, number });
        config.site = crate::options::Options::load(dir)?.site;
        Ok(config)
    }

    fn read(file: &KeyValues, id: TunerId) -> Self {
        let [old, new] = prefixes(id);
        // the key without the adapter is the older one and gives way
        let text = |name: &str| file.get(&format!("{new}{name}")).or_else(|| file.get(&format!("{old}{name}")));
        let value = |name: &str| text(name).map_or(0, integer);
        let positive = |name: &str| u32::try_from(value(name)).unwrap_or(0);
        let defaults = Self::default();
        let mut config = Self {
            mode: match (text("mode").map(integer), positive("master")) {
                (Some(0), _) => Mode::Unused,
                (Some(2), _) => Mode::Master,
                (Some(3), master) => Mode::Loop(master),
                (Some(4), master) => Mode::Twin(master),
                _ => Mode::Own,
            },
            diseqc: Diseqc::ALL.get(positive("diseqcType") as usize).copied().unwrap_or_default(),
            repeats: positive("diseqcRepeats").min(10) as u8,
            unicable: Unicable {
                slot: positive("uni_scr").min(255) as u8,
                frequency: positive("uni_freq").min(10_000),
                pin: u8::try_from(value("uni_pin")).unwrap_or(0),
            },
            committed_first: value("diseqc_order") == 1,
            usals: value("use_usals") != 0,
            rotor_swap: value("rotor_swap") != 0,
            high_voltage: value("highVoltage") != 0,
            motor_speed: text("motorRotationSpeed").map_or(defaults.motor_speed, |_| positive("motorRotationSpeed")),
            rotor_position: value("lastSatellitePosition") as i16,
            only: positive("force_mode"),
            powered: value("powered") != 0,
            ..defaults
        };
        for prefix in [old, new] {
            let prefix = format!("{prefix}position_");
            for key in file.keys() {
                let Some(position) = key.strip_prefix(&prefix).and_then(|p| p.parse().ok()) else { continue };
                if let Some(setup) = file.get(key).and_then(SatelliteSetup::parse) {
                    config.satellites.insert(position, setup);
                }
            }
        }
        config
    }

    fn write(&self, file: &mut KeyValues, id: TunerId) {
        let (mode, master) = match self.mode {
            Mode::Unused => (0, None),
            Mode::Own => (1, None),
            Mode::Master => (2, None),
            Mode::Loop(master) => (3, Some(master)),
            Mode::Twin(master) => (4, Some(master)),
        };
        let configured = self.satellites.iter().filter(|(_, setup)| setup.configured);
        let positions: Vec<String> = configured.map(|(position, _)| position.to_string()).collect();
        let mut values: Vec<(String, String)> = [
            ("diseqcType", self.diseqc as i64),
            ("diseqcRepeats", self.repeats.into()),
            ("motorRotationSpeed", self.motor_speed.into()),
            ("highVoltage", self.high_voltage.into()),
            ("uni_scr", self.unicable.slot.into()),
            ("uni_freq", self.unicable.frequency.into()),
            ("uni_pin", self.unicable.pin.into()),
            ("diseqc_order", self.committed_first.into()),
            ("use_usals", self.usals.into()),
            ("rotor_swap", self.rotor_swap.into()),
            ("lastSatellitePosition", self.rotor_position.into()),
            ("mode", mode),
            ("force_mode", self.only.into()),
            ("powered", self.powered.into()),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_string()))
        .into();
        // the number stays in the file while the tuner is not linked
        values.extend(master.map(|master| ("master".to_owned(), master.to_string())));
        values.push(("satellites".to_owned(), positions.join(",")));
        for (&position, setup) in &self.satellites {
            values.push((format!("position_{position}"), setup.to_text(position)));
        }
        for prefix in prefixes(id) {
            for (name, value) in &values {
                file.set(&format!("{prefix}{name}"), value);
            }
        }
    }

    /// Takes over what a linked tuner shares with its master: the dish and all that hangs on it.
    fn follow(&mut self, master: &Self) {
        if !self.diseqc.is_unicable() || matches!(self.mode, Mode::Loop(_)) {
            self.diseqc = master.diseqc;
        }
        self.repeats = master.repeats;
        self.motor_speed = master.motor_speed;
        self.high_voltage = master.high_voltage;
        self.satellites = master.satellites.clone();
    }

    /// Whether everything behind this tuner sees one satellite at a time.
    pub(crate) fn has_rotor(&self) -> bool {
        self.usals || self.satellites.values().any(|setup| setup.configured && (setup.motor != 0 || setup.usals))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tuner {
    pub id: TunerId,
    pub deliveries: Deliveries,
    pub config: FrontendConfig,
}

impl Tuner {
    /// Whether it could receive this at all: the kind of signal, and the satellite is set up.
    pub fn can_receive(&self, delivery: Delivery, position: i16) -> bool {
        let forced = self.deliveries.hybrid()
            && match self.config.only {
                1 => delivery != Delivery::Cable,
                2 => !matches!(delivery, Delivery::Terrestrial | Delivery::Terrestrial2),
                3 => !Deliveries::SATELLITE.contains(delivery),
                _ => false,
            };
        let of_provider = position > 0 && matches!(position & CABLE, TERRESTRIAL | CABLE);
        let set_up = || self.config.satellites.get(&position).is_some_and(|setup| setup.configured);
        self.deliveries.contains(delivery) && !forced && (!self.deliveries.satellite() || of_provider || set_up())
    }
}

/// All tuners of the box, in the order of adapter and number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tuners {
    pub list: Vec<Tuner>,
    /// Never two channels on one tuner, even of the same transponder; a setting in zapit.conf.
    pub one_channel_each: bool,
}

impl Tuners {
    /// `found` are the tuners that are there. Without a file none of them can receive a satellite.
    pub fn load(dir: &Path, found: &[(TunerId, Deliveries)]) -> Result<Self> {
        let file = read(dir)?.unwrap_or_default();
        let options = crate::options::Options::load(dir)?;
        let mut list: Vec<Tuner> = found
            .iter()
            .map(|&(id, deliveries)| {
                let mut config = FrontendConfig { site: options.site, ..FrontendConfig::read(&file, id) };
                if !deliveries.satellite() {
                    config.diseqc = Diseqc::None;
                }
                Tuner { id, deliveries, config }
            })
            .collect();
        list.sort_by_key(|tuner| tuner.id);
        let mut tuners = Self { list, one_channel_each: options.one_channel_per_tuner };
        tuners.follow_masters();
        Ok(tuners)
    }

    /// To be called when the settings of a master or a link were changed.
    pub fn follow_masters(&mut self) {
        for at in 0..self.list.len() {
            let (Mode::Loop(master) | Mode::Twin(master)) = self.list[at].config.mode else { continue };
            let found = self.list.iter().position(|t| t.id.number == master && t.config.mode == Mode::Master);
            if let Some(master) = found {
                let config = self.list[master].config.clone();
                self.list[at].config.follow(&config);
            }
        }
    }

    pub fn get(&self, id: TunerId) -> Option<&Tuner> {
        self.list.iter().find(|tuner| tuner.id == id)
    }

    pub fn get_mut(&mut self, id: TunerId) -> Option<&mut Tuner> {
        self.list.iter_mut().find(|tuner| tuner.id == id)
    }

    /// How many are switched on.
    pub fn enabled(&self) -> usize {
        self.list.iter().filter(|tuner| tuner.config.mode != Mode::Unused).count()
    }

    /// The first demux that neither live TV nor a tuner needs, for picture in picture.
    pub fn pip_demux(&self, demuxes: u32) -> Option<u32> {
        let used = self.list.iter().filter(|tuner| tuner.config.mode != Mode::Unused);
        let used: BTreeSet<u32> = used.map(|tuner| tuner.id.demux()).chain([0]).collect();
        (0..demuxes).find(|demux| !used.contains(demux))
    }

    /// Writes frontend.conf. False if it was left alone: a tuner the file knows is neither here nor in `busy`,
    /// which are those held by another program, or its last satellite would go. Both look like a fault, not a wish.
    pub fn save(&self, dir: &Path, busy: &[TunerId]) -> Result<bool> {
        let old = read(dir)?;
        let mut file = old.clone().unwrap_or_default();
        let present: Vec<TunerId> = self.list.iter().map(|tuner| tuner.id).chain(busy.iter().copied()).collect();
        let has_satellite = |file: &KeyValues| {
            file.keys().any(|key| key.ends_with("_satellites") && file.get(key).is_some_and(|list| !list.is_empty()))
        };
        for tuner in &self.list {
            tuner.config.write(&mut file, tuner.id);
        }
        if let Some(old) = old {
            let missing = old.keys().filter_map(owner).any(|(adapter, number)| {
                !present.iter().any(|id| id.number == number && adapter.is_none_or(|adapter| adapter == id.adapter))
            });
            if self.list.is_empty() || missing || has_satellite(&old) && !has_satellite(&file) {
                return Ok(false);
            }
            if file == old {
                return Ok(true);
            }
        }
        let path = dir.join(FILE);
        file.save(&path).map_err(|e| Error::io(path, e))?;
        Ok(true)
    }
}

fn read(dir: &Path) -> Result<Option<KeyValues>> {
    let path = dir.join(FILE);
    KeyValues::load(&path).map_err(|e| Error::io(path, e))
}

/// The older key names the frontend alone.
fn prefixes(id: TunerId) -> [String; 2] {
    [format!("fe{}_", id.number), format!("fe{}_{}_", id.adapter, id.number)]
}

/// Which tuner a key is about; the adapter only in the newer ones.
fn owner(key: &str) -> Option<(Option<u32>, u32)> {
    let (first, rest) = key.strip_prefix("fe")?.split_once('_')?;
    let first = first.parse().ok()?;
    match rest.split_once('_').and_then(|(number, _)| number.parse().ok()) {
        Some(number) => Some((Some(first), number)),
        None => Some((None, first)),
    }
}

/// As the old program reads one: what follows the digits does not matter, and nothing is 0.
pub(crate) fn integer(text: &str) -> i32 {
    let text = text.trim();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let value = digits[..end].bytes().fold(0i64, |n, d| (n * 10 + i64::from(d - b'0')).min(i64::from(i32::MAX)));
    if text.starts_with('-') { -value as i32 } else { value as i32 }
}

#[cfg(test)]
mod tests;
