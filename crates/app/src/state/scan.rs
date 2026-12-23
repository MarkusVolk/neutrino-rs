//! The channel search: its pages, and the window while it runs. scan.conf and zapit.conf hold what is set here.

use super::away::Later;
use super::live::Sides;
use super::quick::Order;
use super::setup::{self, Does, Form, Line, Takes};
use super::{Content, Effect, State};
use nn_config::table;
use nn_dvb::frontend::Signal;
use nn_dvb::lists::{InputStream, System, Transponder, Tuning};
use nn_dvb::sources::{self, Kind, Source};
use nn_dvb::text::Encodings;
use nn_dvb::tuners::{Delivery, FrontendConfig};
use nn_dvb::{Options, Tuners};
use nn_scan::{Aim, Counts, End, Merge, Message, ProviderNames, Request, Settings, Target};
use nn_ui::{Action, Colour, Fact, FactsScreen, MenuItem, Shortcut};
use std::path::{Path, PathBuf};
use std::time::Duration;

const KINDS: [Kind; 3] = [Kind::Satellite, Kind::Cable, Kind::Terrestrial];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Main,
    Auto(Kind),
    /// Several satellites, and which.
    Several,
    Marked,
    Manual(Kind),
    /// With the numbers of the provider.
    Cable,
}

/// Where a value is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Services,
    Merge,
    WriteNames,
    Timeout,
    Retries,
    NoSame,
    Network,
    NetworkByHand,
    FreeOnly,
    Pids,
    ResetNumbers,
    Logical,
    LogicalHd,
    CableNetwork,
    /// The satellite at this position is one of several.
    Marked(i16),
    /// The place among those offered.
    Source(Kind),
    /// The place among the known ones.
    Transponder(Kind),
    Frequency(Kind),
    Rate(Kind),
    Modulation(Kind),
    Fec(Kind),
    /// Of terrestrial television.
    FecLow,
    System(Kind),
    Polarisation,
    Stream(Kind),
    ScramblingMode,
    ScramblingCode,
    Bandwidth,
    Transmission,
    Guard,
    Hierarchy,
}

/// What a scan goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Auto(Kind),
    Several,
    Manual(Kind),
    Cable,
}

/// For the program, which has the tuners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanOrder {
    /// What was changed on the pages is to be kept.
    Save,
    /// See `scan_request`.
    Start,
    /// It says itself when it is over.
    Abort,
    /// Measure the signal of `watched`.
    Watch,
    /// While it is watched.
    Aim(Aim),
    /// No longer.
    Leave,
}

/// Everything the pages are about.
pub struct Setup {
    pub settings: Settings,
    pub options: Options,
    pub tuners: Tuners,
    sources: Vec<Source>,
}

/// To be written, as far as it is different.
pub struct Changed {
    pub options: Options,
    pub tuners: Tuners,
    /// What is on has to be tuned again.
    pub antenna: bool,
    /// The bouquets get or lose the names of their channels.
    pub names: bool,
}

/// The search or the test of a signal that has the tuners.
pub(crate) struct Scanning {
    what: What,
    /// The transponders that can be tested, by frequency, and the one that is.
    test: Option<(Vec<Transponder>, Transponder)>,
    over: bool,
    later: Option<Later>,
    satellite: String,
    numbers: (u32, u32),
    frequency: String,
    /// The dish turns for so long.
    turning: Option<Duration>,
    provider: String,
    channel: String,
    counts: Counts,
    signal: Signal,
    /// The satellite finder.
    pub(super) dish: Option<super::dish::Dish>,
    /// What was left out.
    notes: Vec<String>,
}

impl Scanning {
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// It has the tuners until it says that it is over.
    pub fn is_search(&self) -> bool {
        self.test.is_none() && !self.over
    }
}

impl From<Page> for Form {
    fn from(page: Page) -> Self {
        Self::Scan(page)
    }
}

impl From<Place> for setup::Place {
    fn from(place: Place) -> Self {
        Self::Scan(place)
    }
}

// --- the values ---

const SERVICES: [(i64, &str); 4] =
    [(3, "zapit.scantype.tvradio"), (1, "zapit.scantype.tv"), (2, "zapit.scantype.radio"), (7, "zapit.scantype.all")];
const MERGE: [(i64, &str); 3] =
    [(1, "scants.bouquet_erase"), (2, "scants.bouquet_leave"), (3, "scants.bouquet_update")];
const WRITE_NAMES: [(i64, &str); 4] = [
    (0, "scants.bouquet_writenames_never"),
    (1, "scants.bouquet_writenames_ubouquets"),
    (2, "scants.bouquet_writenames_bouquets"),
    (3, "scants.bouquet_writenames_ever"),
];
/// Here and below the numbers of linux/dvb/frontend.h.
const FEC: [(i64, &str); 12] = [
    (1, "extra.fec_1_2"),
    (2, "extra.fec_2_3"),
    (3, "extra.fec_3_4"),
    (5, "extra.fec_5_6"),
    (6, "extra.fec_6_7"),
    (7, "extra.fec_7_8"),
    (12, "extra.fec_2_5"),
    (10, "extra.fec_3_5"),
    (4, "extra.fec_4_5"),
    (8, "extra.fec_8_9"),
    (11, "extra.fec_9_10"),
    (9, "extra.fec_auto"),
];
const SATELLITE_MODULATION: [(i64, &str); 5] = [
    (0, "extra.tp_mod_4"),
    (9, "extra.tp_mod_8"),
    (10, "extra.tp_mod_16a"),
    (11, "extra.tp_mod_32a"),
    (6, "extra.tp_mod_auto"),
];
const MODULATION: [(i64, &str); 7] = [
    (0, "extra.tp_mod_4"),
    (1, "extra.tp_mod_16"),
    (2, "extra.tp_mod_32"),
    (3, "extra.tp_mod_64"),
    (4, "extra.tp_mod_128"),
    (5, "extra.tp_mod_256"),
    (6, "extra.tp_mod_auto"),
];
const POLARISATION: [(i64, &str); 4] =
    [(0, "extra.tp_pol_h"), (1, "extra.tp_pol_v"), (2, "extra.tp_pol_l"), (3, "extra.tp_pol_r")];
const SCRAMBLING: [(i64, &str); 3] = [(0, "extra.tp_plm_root"), (1, "extra.tp_plm_gold"), (2, "extra.tp_plm_combo")];
const BANDWIDTH: [(i64, &str); 7] = [
    (0, "extra.tp_bandwidth_8mhz"),
    (1, "extra.tp_bandwidth_7mhz"),
    (2, "extra.tp_bandwidth_6mhz"),
    (4, "extra.tp_bandwidth_5mhz"),
    (5, "extra.tp_bandwidth_10mhz"),
    (6, "extra.tp_bandwidth_1_712mhz"),
    (3, "extra.tp_bandwidth_auto"),
];
const TRANSMISSION: [(i64, &str); 7] = [
    (4, "extra.tp_transmit_mode_1k"),
    (0, "extra.tp_transmit_mode_2k"),
    (3, "extra.tp_transmit_mode_4k"),
    (1, "extra.tp_transmit_mode_8k"),
    (5, "extra.tp_transmit_mode_16k"),
    (6, "extra.tp_transmit_mode_32k"),
    (2, "extra.tp_transmit_mode_auto"),
];
const GUARD: [(i64, &str); 8] = [
    (3, "extra.tp_gi_1_4"),
    (2, "extra.tp_gi_1_8"),
    (1, "extra.tp_gi_1_16"),
    (0, "extra.tp_gi_1_32"),
    (5, "extra.tp_gi_1_128"),
    (6, "extra.tp_gi_19_128"),
    (7, "extra.tp_gi_19_256"),
    (4, "extra.tp_gi_auto"),
];
const HIERARCHY: [(i64, &str); 5] = [
    (0, "extra.tp_hierarchy_none"),
    (1, "extra.tp_hierarchy_1"),
    (2, "extra.tp_hierarchy_2"),
    (3, "extra.tp_hierarchy_4"),
    (4, "extra.tp_hierarchy_auto"),
];

fn deliveries(kind: Kind) -> [Delivery; 2] {
    match kind {
        Kind::Satellite => [Delivery::Dvbs, Delivery::Dvbs2],
        Kind::Cable => [Delivery::Cable; 2],
        Kind::Terrestrial => [Delivery::Terrestrial, Delivery::Terrestrial2],
    }
}

pub(super) fn frequency(tuning: &Tuning) -> u32 {
    match tuning {
        Tuning::Satellite(t) => t.frequency,
        Tuning::Cable(t) => t.frequency,
        Tuning::Terrestrial(t) => t.frequency,
    }
}

/// A transponder in a few words.
pub(super) fn describe(tuning: &Tuning) -> String {
    let mhz = frequency(tuning) / 1000;
    match tuning {
        Tuning::Satellite(t) => {
            let polarisation = ["H", "V", "L", "R"][usize::from(t.vertical) + 2 * usize::from(t.circular)];
            let system = if t.system == System::Dvbs { "DVB-S" } else { "DVB-S2" };
            let stream = t.stream.map_or(String::new(), |stream| format!(" ({})", stream.id));
            format!("{mhz} {polarisation} {} {system}{stream}", t.symbol_rate / 1000)
        }
        Tuning::Cable(t) => format!("{mhz} MHz {}", t.symbol_rate / 1000),
        Tuning::Terrestrial(t) => format!("{mhz} MHz {}", if t.second { "DVB-T2" } else { "DVB-T" }),
    }
}

impl Setup {
    /// `config` is the CONFIGDIR.
    pub fn load(config: &Path, tuners: Tuners) -> nn_dvb::Result<Self> {
        let files = [sources::SATELLITES, sources::CABLES, sources::TERRESTRIAL];
        let mut all = Vec::new();
        for (kind, file) in KINDS.into_iter().zip(files) {
            all.extend(sources::load(&config.join(file), kind)?);
        }
        let options = Options::load(&config.join("zapit"))?;
        Ok(Self { settings: Settings::load(&config.join("scan.conf"))?, options, tuners, sources: all })
    }

    pub(super) fn has(&self, kind: Kind) -> bool {
        self.tuners.list.iter().any(|tuner| deliveries(kind).iter().any(|d| tuner.deliveries.contains(*d)))
    }

    /// All there are.
    pub(super) fn satellites(&self) -> impl Iterator<Item = &Source> {
        self.sources.iter().filter(|source| source.kind == Kind::Satellite)
    }

    /// All a tuner is set up for.
    fn offered(&self, kind: Kind) -> impl Iterator<Item = &Source> {
        let is_set_up = |position| {
            let mut setups = self.tuners.list.iter().filter_map(move |tuner| tuner.config.satellites.get(&position));
            setups.any(|setup| setup.configured)
        };
        let all = self.sources.iter().filter(move |source| source.kind == kind);
        all.filter(move |source| kind != Kind::Satellite || is_set_up(source.position))
    }

    pub(super) fn chosen(&self, kind: Kind) -> Option<&Source> {
        self.offered(kind).find(|source| source.name == self.settings.name(kind))
    }

    fn choose(&mut self, kind: Kind, at: usize) {
        let source = self.offered(kind).nth(at).cloned();
        if let Some(source) = source {
            self.settings.choose(&source);
        }
    }

    /// The channel that is on is where a search by hand begins, and what is gone gives way to the first.
    fn begin_with(&mut self, on: Option<&Transponder>) {
        if let Some(transponder) = on {
            let kind = transponder.tuning.kind();
            self.settings.take_tuning(&transponder.tuning);
            let at = self.offered(kind).position(|source| source.position == transponder.position);
            if let Some(at) = at {
                self.choose(kind, at);
            }
        }
        for kind in KINDS {
            if self.chosen(kind).is_none() {
                self.choose(kind, 0);
            }
        }
    }

    fn is_marked(&self, position: i16) -> bool {
        let mut setups = self.tuners.list.iter().filter_map(|tuner| tuner.config.satellites.get(&position));
        setups.any(|setup| setup.in_scan != 0)
    }
}

// --- the pages ---

impl State {
    /// The CONFIGDIR, where the pages find what they are about.
    pub fn set_config_dir(&mut self, config: PathBuf) {
        self.config = Some(config);
    }

    /// Has what the pages are about, or says why not.
    pub(super) fn load_setup(&mut self) -> Result<(), Vec<Effect>> {
        let tuners = self.schedule.as_ref().map(|schedule| schedule.reach().setup().clone()).unwrap_or_default();
        let loaded = Setup::load(self.config.as_deref().unwrap_or(Path::new("")), tuners);
        let mut setup = loaded.map_err(|e| self.tell(&e.to_string()))?;
        let channel = self.current().and_then(|id| self.lists.channel(id));
        let on = channel.and_then(|channel| self.lists.transponders.get(&channel.transponder?));
        setup.begin_with(on);
        self.setup = Some(Box::new(setup));
        Ok(())
    }

    pub(super) fn show_scan(&mut self) -> Vec<Effect> {
        match self.load_setup() {
            Ok(()) => self.show_form(Page::Main),
            Err(effects) => effects,
        }
    }

    /// What the pages have changed. scan.conf is written here, the rest is for who has the tuners.
    pub fn save_scan(&mut self) -> nn_dvb::Result<Option<Changed>> {
        let (Some(config), Some(setup)) = (&self.config, &mut self.setup) else { return Ok(None) };
        setup.settings.save(&config.join("scan.conf"))?;
        let before = Options::load(&config.join("zapit"))?;
        let known = self.schedule.as_ref().map(|schedule| schedule.reach().setup());
        // where the motor stands is no setting, and what a scan goes through is nothing to the antenna
        let parts = |tuners: &Tuners, marks: bool| -> Vec<FrontendConfig> {
            let mut configs: Vec<_> = tuners.list.iter().map(|tuner| tuner.config.clone()).collect();
            for config in &mut configs {
                config.rotor_position = 0;
                config.satellites.values_mut().filter(|_| !marks).for_each(|satellite| satellite.in_scan = 0);
            }
            configs
        };
        let same = |marks| known.is_some_and(|known| parts(known, marks) == parts(&setup.tuners, marks));
        Ok((before != setup.options || !same(true)).then(|| Changed {
            options: setup.options,
            tuners: setup.tuners.clone(),
            antenna: !same(false),
            names: before.write_names != setup.options.write_names,
        }))
    }

    pub(super) fn scan_title(&self, page: Page) -> String {
        let auto = |kind| self.text("satsetup.auto_scan").replace("%s", self.source_label(kind));
        match page {
            Page::Main => self.text("servicemenu.scants").to_owned(),
            Page::Auto(kind) => auto(kind),
            Page::Several => self.text("satsetup.auto_scan_all").to_owned(),
            Page::Marked => self.text("satsetup.select_sat").to_owned(),
            Page::Manual(_) => self.text("satsetup.manual_scan").to_owned(),
            Page::Cable => self.text("satsetup.cable").to_owned(),
        }
    }

    /// What the scan goes by is called.
    fn source_label(&self, kind: Kind) -> &str {
        self.text(match kind {
            Kind::Satellite => "satsetup.satellite",
            Kind::Cable => "cablesetup.provider",
            Kind::Terrestrial => "terrestrialsetup.provider",
        })
    }

    pub(super) fn scan_lines(&self, page: Page) -> Vec<Line> {
        let Some(setup) = &self.setup else { return Vec::new() };
        match page {
            Page::Main => self.main_lines(setup),
            Page::Auto(kind) => {
                let mut lines = vec![self.source_line(setup, kind)];
                if kind == Kind::Cable {
                    lines.push(self.network_line());
                }
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.extend(self.flag_lines(Place::Network));
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.push(self.start_line(What::Auto(kind), setup.chosen(kind).is_some()));
                lines
            }
            Page::Several => {
                let select = self.named("satsetup.select_sat", "menu.hint_scan_autoall_select");
                let key = Some(Shortcut::Colour(Colour::Red));
                let mut lines = vec![(MenuItem { key, ..select }, Does::Open(Page::Marked.into()))];
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.extend(self.flag_lines(Place::Network));
                lines.push((MenuItem::separator(), Does::Nothing));
                let any = setup.offered(Kind::Satellite).any(|source| setup.is_marked(source.position));
                lines.push(self.start_line(What::Several, any));
                lines
            }
            Page::Marked => {
                let line = |source: &Source| {
                    let hint = self.text("menu.hint_scan_satenable").to_owned();
                    let item = MenuItem { hint, ..MenuItem::entry(source.name.clone()) };
                    self.value_line(item, Place::Marked(source.position), self.on_off())
                };
                setup.offered(Kind::Satellite).map(line).collect()
            }
            Page::Manual(kind) => {
                let mut lines = vec![self.source_line(setup, kind), self.transponder_line(setup, kind)];
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.extend(self.tuning_lines(setup, kind));
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.extend(self.flag_lines(Place::NetworkByHand));
                lines.push((MenuItem::separator(), Does::Nothing));
                let is_known = setup.chosen(kind).is_some();
                let test = self.named("scants.test", "menu.hint_scan_test");
                let (key, disabled) = (Some(Shortcut::Colour(Colour::Yellow)), !is_known || self.is_taken());
                lines.push((MenuItem { key, disabled, ..test }, Does::Do(Order::TestSignal(kind))));
                if kind == Kind::Satellite {
                    lines.push(self.finder_line(!is_known, None));
                }
                lines.push(self.start_line(What::Manual(kind), is_known));
                lines
            }
            Page::Cable => {
                let kind = Kind::Cable;
                let mut lines =
                    vec![self.source_line(setup, kind), self.network_line(), self.transponder_line(setup, kind)];
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.extend(self.tuning_lines(setup, kind));
                lines.push((MenuItem::separator(), Does::Nothing));
                let keeps = self.settings.get(table::KEEP_CHANNEL_NUMBERS);
                let mut logical = self.named("satsetup.logical_numbers", "menu.hint_scan_logical");
                logical.disabled = !keeps;
                lines.push(self.value_line(logical, Place::Logical, self.on_off()));
                let mut hd = self.named("satsetup.logical_hd", "menu.hint_scan_logical_hd");
                hd.disabled = !keeps || !setup.settings.logical_numbers;
                lines.push(self.value_line(hd, Place::LogicalHd, self.on_off()));
                lines.push((MenuItem::separator(), Does::Nothing));
                lines.push(self.start_line(What::Cable, setup.chosen(kind).is_some()));
                lines
            }
        }
    }

    fn main_lines(&self, setup: &Setup) -> Vec<Line> {
        let heading =
            |key: &str| (MenuItem { name: self.text(key).to_owned(), ..MenuItem::separator() }, Does::Nothing);
        let mut colours = [Colour::Red, Colour::Green, Colour::Yellow].into_iter();
        let mut open = |page, hint: &str| {
            let name = self.scan_title(page);
            let key = colours.next().map(Shortcut::Colour);
            (MenuItem { hint: self.text(hint).to_owned(), key, ..MenuItem::entry(name) }, Does::Open(page.into()))
        };
        let mut lines = Vec::new();
        for kind in KINDS.into_iter().filter(|kind| setup.has(*kind)) {
            lines.push(heading(match kind {
                Kind::Satellite => "tunersetup.sat",
                Kind::Cable => "tunersetup.cable",
                Kind::Terrestrial => "tunersetup.terr",
            }));
            lines.push(open(Page::Auto(kind), "menu.hint_scan_auto"));
            if kind == Kind::Satellite {
                lines.push(open(Page::Several, "menu.hint_scan_autoall"));
            }
            lines.push(open(Page::Manual(kind), "menu.hint_scan_manual"));
            if kind == Kind::Cable {
                lines.push(open(Page::Cable, "menu.hint_scan_cable_simple"));
            }
        }
        lines.push(heading("scants.preferences_receiving_system"));
        let line = |name, hint, place, takes| self.value_line(self.named(name, hint), place, takes);
        lines.extend([
            line("zapit.scantype", "menu.hint_scan_scantype", Place::Services, self.one_of(&SERVICES)),
            line("scants.bouquet", "menu.hint_scan_bouquet", Place::Merge, self.one_of(&MERGE)),
            line(
                "scants.bouquet_writenames",
                "menu.hint_scan_bouquet_writenames",
                Place::WriteNames,
                self.one_of(&WRITE_NAMES),
            ),
        ]);
        // with more tuners these are where the tuners are set up
        if setup.tuners.list.len() == 1 && !setup.has(Kind::Satellite) {
            lines.extend(self.option_lines());
        }
        lines
    }

    /// What goes for all tuners.
    pub(super) fn option_lines(&self) -> [Line; 3] {
        let line = |name, hint, place, takes| self.value_line(self.named(name, hint), place, takes);
        [
            line("extra.zapit_fe_timeout", "menu.hint_scan_fetimeout", Place::Timeout, Takes::Number(6, 100)),
            line("extra.zapit_fe_retries", "menu.hint_scan_feretries", Place::Retries, Takes::Number(0, 9)),
            line("extra.zapit_fe_no_same", "menu.hint_scan_fenosame", Place::NoSame, self.on_off()),
        ]
    }

    fn source_line(&self, setup: &Setup, kind: Kind) -> Line {
        let names = setup.offered(kind).zip(0..).map(|(source, at)| (at, source.name.clone())).collect();
        let hint = if kind == Kind::Satellite { "menu.hint_scan_satellite" } else { "menu.hint_scan_cable" };
        let item = MenuItem {
            hint: self.text(hint).to_owned(),
            key: Some(Shortcut::Colour(Colour::Red)),
            disabled: setup.offered(kind).next().is_none(),
            ..MenuItem::entry(self.source_label(kind))
        };
        self.value_line(item, Place::Source(kind), Takes::One(names))
    }

    fn network_line(&self) -> Line {
        let item = self.named("satsetup.cable_nid", "menu.hint_scan_nid");
        self.value_line(item, Place::CableNetwork, Takes::Number(0, u16::MAX.into()))
    }

    fn transponder_line(&self, setup: &Setup, kind: Kind) -> Line {
        let known = self.known(setup, kind);
        let mut item = self.named("scants.select_tp", "menu.hint_scan_tpselect");
        (item.key, item.disabled) = (Some(Shortcut::Colour(Colour::Blue)), known.is_empty());
        let texts = known.iter().zip(0..).map(|(transponder, at)| (at, describe(&transponder.tuning))).collect();
        self.value_line(item, Place::Transponder(kind), Takes::One(texts))
    }

    /// The transponders of what is chosen, by frequency.
    fn known(&self, setup: &Setup, kind: Kind) -> Vec<Transponder> {
        let Some(source) = setup.chosen(kind) else { return Vec::new() };
        let mut known = nn_scan::known(source, source.position, &self.lists);
        known.sort_by_key(|transponder| frequency(&transponder.tuning));
        known
    }

    fn flag_lines(&self, network: Place) -> [Line; 4] {
        let line = |name, hint, place| self.value_line(self.named(name, hint), place, self.on_off());
        [
            line("satsetup.use_nit", "menu.hint_scan_nit", network),
            line("satsetup.use_fta_flag", "menu.hint_scan_fta", Place::FreeOnly),
            line("extra.zapit_scanpids", "menu.hint_scan_pids", Place::Pids),
            line("satsetup.reset_numbers", "menu.hint_scan_reset_numbers", Place::ResetNumbers),
        ]
    }

    fn tuning_lines(&self, setup: &Setup, kind: Kind) -> Vec<Line> {
        let line = |name, hint, place, takes| self.value_line(self.named(name, hint), place, takes);
        let one = |list: &[(i64, &str)]| self.one_of(list);
        let frequency =
            |max| line("extra.tp_freq", "menu.hint_scan_freq", Place::Frequency(kind), Takes::Number(0, max));
        let system = |list: &[(i64, &str)]| {
            line("extra.tp_delsys", "menu.hint_scan_delsys", Place::System(kind), self.one_of(list))
        };
        let rate = || line("extra.tp_rate", "menu.hint_scan_rate", Place::Rate(kind), Takes::Number(0, 99_999_999));
        let modulation =
            |name, list: &[(i64, &str)]| line(name, "menu.hint_scan_mod", Place::Modulation(kind), self.one_of(list));
        let stream = |max| (self.named("extra.tp_pli", ""), Place::Stream(kind), Takes::Number(0, max));
        match kind {
            Kind::Satellite => {
                let tuning = &setup.settings.satellite_tuning;
                // several streams are a matter of DVB-S2 only
                let of_stream = |(mut item, place, takes): (MenuItem, Place, Takes), is_there: bool| {
                    item.disabled = !is_there;
                    self.value_line(item, place, takes)
                };
                let (second, streams) = (tuning.system == System::Dvbs2, tuning.stream.is_some());
                let code = Takes::Number(0, 262_143);
                vec![
                    system(&[(0, "extra.tp_delsys_dvbs"), (1, "extra.tp_delsys_dvbs2")]),
                    frequency(99_999_999),
                    rate(),
                    line("extra.tp_pol", "menu.hint_scan_pol", Place::Polarisation, one(&POLARISATION)),
                    modulation("extra.tp_mod", &SATELLITE_MODULATION),
                    line("extra.tp_fec", "menu.hint_scan_fec", Place::Fec(kind), one(&FEC)),
                    of_stream(stream(255), second),
                    of_stream((self.named("extra.tp_plm", ""), Place::ScramblingMode, one(&SCRAMBLING)), streams),
                    of_stream((self.named("extra.tp_plc", ""), Place::ScramblingCode, code), streams),
                ]
            }
            Kind::Cable => vec![
                frequency(999_999),
                rate(),
                modulation("extra.tp_mod", &MODULATION[1..]),
                line("extra.tp_fec", "menu.hint_scan_fec", Place::Fec(kind), one(&FEC)),
            ],
            Kind::Terrestrial => {
                let (item, place, takes) = stream(255);
                let second = setup.settings.terrestrial_tuning.second;
                vec![
                    system(&[(0, "extra.tp_delsys_dvbt"), (1, "extra.tp_delsys_dvbt2")]),
                    frequency(999_999),
                    line("extra.tp_bandwidth", "menu.hint_scan_bw", Place::Bandwidth, one(&BANDWIDTH)),
                    modulation("extra.tp_constellation", &MODULATION),
                    line("extra.tp_coderate_hp", "menu.hint_scan_fec", Place::Fec(kind), one(&FEC)),
                    line("extra.tp_coderate_lp", "menu.hint_scan_fec", Place::FecLow, one(&FEC)),
                    line(
                        "extra.tp_transmit_mode",
                        "menu.hint_scan_transmit_mode",
                        Place::Transmission,
                        one(&TRANSMISSION),
                    ),
                    line("extra.tp_gi", "menu.hint_scan_gi", Place::Guard, one(&GUARD)),
                    line("extra.tp_hierarchy", "menu.hint_scan_hierarchy", Place::Hierarchy, one(&HIERARCHY)),
                    self.value_line(MenuItem { disabled: !second, ..item }, place, takes),
                ]
            }
        }
    }

    fn start_line(&self, what: What, possible: bool) -> Line {
        let mut item = self.named("scants.startnow", "menu.hint_scan_start");
        (item.key, item.disabled) = (Some(Shortcut::Colour(Colour::Green)), !possible || self.is_taken());
        (item, Does::Do(Order::StartScan(what)))
    }

    /// A recording has a tuner.
    pub(super) fn is_taken(&self) -> bool {
        self.schedule.as_ref().is_some_and(|schedule| !schedule.recorded_now().is_empty())
    }

    // --- the values ---

    pub(super) fn scan_number(&self, place: Place) -> i64 {
        let Some(setup) = &self.setup else { return 0 };
        let (s, o) = (&setup.settings, &setup.options);
        let (sat, cable, terr) = (&s.satellite_tuning, &s.cable_tuning, &s.terrestrial_tuning);
        let by_kind = |kind, numbers: [u32; 3]| i64::from(numbers[kind as usize]);
        match place {
            Place::Services => i64::from(s.wanted.tv) | i64::from(s.wanted.radio) << 1 | i64::from(s.wanted.data) << 2,
            Place::Merge => match s.merge {
                Merge::Replace => 1,
                Merge::Keep => 2,
                Merge::Update => 3,
                Merge::Satellite => 4,
            },
            Place::WriteNames => o.write_names.into(),
            Place::Timeout => (o.lock_timeout.as_millis() / 100) as i64,
            Place::Retries => o.retries.into(),
            Place::NoSame => o.one_channel_per_tuner.into(),
            Place::Network => s.network.into(),
            Place::NetworkByHand => s.network_by_hand.into(),
            Place::FreeOnly => s.wanted.free_only.into(),
            Place::Pids => o.scan_pids.into(),
            Place::ResetNumbers => s.reset_numbers.into(),
            Place::Logical => s.logical_numbers.into(),
            Place::LogicalHd => s.logical_hd.into(),
            Place::CableNetwork => s.cable_network.into(),
            Place::Marked(position) => setup.is_marked(position).into(),
            Place::Source(kind) => {
                setup.offered(kind).position(|source| source.name == s.name(kind)).map_or(-1, |at| at as i64)
            }
            Place::Transponder(kind) => {
                let known = self.known(setup, kind);
                let Some(position) = known.first().map(|transponder| transponder.position) else { return -1 };
                let own = nn_scan::by_hand(s.tuning(kind), position);
                known.iter().position(|transponder| transponder.is_near(&own)).map_or(-1, |at| at as i64)
            }
            Place::Frequency(kind) => by_kind(kind, [sat.frequency, cable.frequency, terr.frequency]),
            Place::Rate(kind) => by_kind(kind, [sat.symbol_rate, cable.symbol_rate, 0]),
            Place::Modulation(kind) => by_kind(kind, [sat.modulation, cable.modulation, terr.modulation]),
            Place::Fec(kind) => by_kind(kind, [sat.fec, cable.fec, terr.fec_high]),
            Place::FecLow => terr.fec_low.into(),
            Place::System(kind) => by_kind(kind, [u32::from(sat.system == System::Dvbs2), 0, terr.second.into()]),
            Place::Polarisation => i64::from(sat.vertical) | i64::from(sat.circular) << 1,
            Place::Stream(kind) => by_kind(kind, [sat.stream.map_or(0, |stream| stream.id), 0, terr.stream]),
            Place::ScramblingMode => sat.stream.map_or(1, |stream| stream.mode).into(),
            Place::ScramblingCode => sat.stream.map_or(0, |stream| stream.scrambling_code).into(),
            Place::Bandwidth => terr.bandwidth.into(),
            Place::Transmission => terr.transmission.into(),
            Place::Guard => terr.guard.into(),
            Place::Hierarchy => terr.hierarchy.into(),
        }
    }

    pub(super) fn set_scan_number(&mut self, place: Place, value: i64) {
        if let Place::Transponder(kind) = place {
            let known = self.setup.as_ref().map(|setup| self.known(setup, kind)).unwrap_or_default();
            if let (Some(transponder), Some(setup)) = (known.get(value as usize), &mut self.setup) {
                setup.settings.take_tuning(&transponder.tuning);
            }
            return;
        }
        let Some(setup) = &mut self.setup else { return };
        let (number, on) = (u32::try_from(value).unwrap_or(0), value != 0);
        let (s, o) = (&mut setup.settings, &mut setup.options);
        let (sat, cable, terr) = (&mut s.satellite_tuning, &mut s.cable_tuning, &mut s.terrestrial_tuning);
        let one_of = |kind, [a, b, c]: [&mut u32; 3]| {
            *match kind {
                Kind::Satellite => a,
                Kind::Cable => b,
                Kind::Terrestrial => c,
            } = number;
        };
        match place {
            Place::Services => {
                (s.wanted.tv, s.wanted.radio, s.wanted.data) = (value & 1 != 0, value & 2 != 0, value & 4 != 0);
            }
            Place::Merge => {
                s.merge = match value {
                    1 => Merge::Replace,
                    2 => Merge::Keep,
                    _ => Merge::Update,
                };
            }
            Place::WriteNames => o.write_names = number,
            Place::Timeout => o.lock_timeout = Duration::from_millis(u64::from(number) * 100),
            Place::Retries => o.retries = number,
            Place::NoSame => o.one_channel_per_tuner = on,
            Place::Network => s.network = on,
            Place::NetworkByHand => s.network_by_hand = on,
            Place::FreeOnly => s.wanted.free_only = on,
            Place::Pids => o.scan_pids = on,
            Place::ResetNumbers => s.reset_numbers = on,
            Place::Logical => s.logical_numbers = on,
            Place::LogicalHd => s.logical_hd = on,
            Place::CableNetwork => s.cable_network = number as u16,
            Place::Marked(position) => {
                for tuner in &mut setup.tuners.list {
                    if let Some(satellite) = tuner.config.satellites.get_mut(&position) {
                        satellite.in_scan = on.into();
                    }
                }
            }
            Place::Source(kind) => setup.choose(kind, value as usize),
            Place::Transponder(_) => {}
            Place::Frequency(kind) => {
                one_of(kind, [&mut sat.frequency, &mut cable.frequency, &mut terr.frequency]);
            }
            Place::Rate(kind) => one_of(kind, [&mut sat.symbol_rate, &mut cable.symbol_rate, &mut 0]),
            Place::Modulation(kind) => {
                one_of(kind, [&mut sat.modulation, &mut cable.modulation, &mut terr.modulation]);
            }
            Place::Fec(kind) => one_of(kind, [&mut sat.fec, &mut cable.fec, &mut terr.fec_high]),
            Place::FecLow => terr.fec_low = number,
            Place::System(Kind::Satellite) => {
                sat.system = if on { System::Dvbs2 } else { System::Dvbs };
                sat.stream.take_if(|_| !on);
            }
            Place::System(_) => terr.second = on,
            Place::Polarisation => (sat.vertical, sat.circular) = (value & 1 != 0, value & 2 != 0),
            Place::Stream(Kind::Satellite) => {
                let old = sat.stream.unwrap_or(InputStream { id: 0, scrambling_code: 0, mode: 1 });
                sat.stream = on.then_some(InputStream { id: number, ..old });
            }
            Place::Stream(_) => terr.stream = number,
            Place::ScramblingMode => sat.stream.iter_mut().for_each(|stream| stream.mode = number),
            Place::ScramblingCode => sat.stream.iter_mut().for_each(|stream| stream.scrambling_code = number),
            Place::Bandwidth => terr.bandwidth = number,
            Place::Transmission => terr.transmission = number,
            Place::Guard => terr.guard = number,
            Place::Hierarchy => terr.hierarchy = number,
        }
    }

    /// Whether TV may be interrupted for other settings of the tuners.
    pub fn may_tune_again(&self) -> bool {
        self.scanning.is_none() && !self.is_taken() && !self.is_playing() && !self.is_in_standby()
    }

    pub fn tune_again(&mut self) -> Vec<Effect> {
        self.tune_in_again()
    }

    // --- the search itself ---

    /// The tuners are needed for a search or a test.
    pub fn is_scanning(&self) -> bool {
        self.scanning.as_ref().is_some_and(|scanning| !scanning.over)
    }

    /// It has a script that begins and one that ends it. Not for a single transponder.
    pub fn is_whole_scan(&self) -> bool {
        self.scanning.as_ref().is_some_and(|scan| matches!(scan.what, What::Auto(_) | What::Several))
    }

    fn targets(&self, what: What) -> Vec<Target> {
        let Some(setup) = &self.setup else { return Vec::new() };
        let target = |kind, by_hand| setup.settings.target(kind, &setup.sources, by_hand).into_iter().collect();
        match what {
            What::Auto(kind) => target(kind, false),
            What::Manual(kind) => target(kind, true),
            What::Cable => target(Kind::Cable, true),
            What::Several => {
                let satellites: Vec<_> = setup.offered(Kind::Satellite).cloned().collect();
                nn_scan::settings::marked(&satellites, &setup.tuners)
            }
        }
    }

    /// What was asked for last.
    pub fn scan_request(&self) -> nn_dvb::Result<Option<Request>> {
        let (Some(scanning), Some(setup), Some(config)) = (&self.scanning, &self.setup, &self.config) else {
            return Ok(None);
        };
        let mut settings = setup.settings.clone();
        if scanning.what == What::Cable {
            // one transponder names all others there
            (settings.network_by_hand, settings.reset_numbers, settings.wanted.free_only) = (true, false, false);
        }
        let keeps = self.settings.get(table::KEEP_CHANNEL_NUMBERS);
        settings.logical_numbers &= scanning.what == What::Cable && keeps;
        let encodings = Encodings::parse(&std::fs::read(config.join("encoding.conf")).unwrap_or_default());
        let providers = ProviderNames::load(&config.join("providermap.xml"))?;
        let (targets, lists) = (self.targets(scanning.what), config.join("zapit"));
        Ok(Some(settings.request(targets, &setup.options, keeps, lists, encodings, providers)))
    }

    /// The transponder whose signal is tested.
    pub fn watched(&self) -> Option<Transponder> {
        Some(self.scanning.as_ref()?.test.as_ref()?.1.clone())
    }

    pub(super) fn start_scan(&mut self, what: What) -> Vec<Effect> {
        if self.is_taken() || self.scanning.is_some() || self.targets(what).is_empty() {
            return Vec::new();
        }
        self.begin(what, None, ScanOrder::Start)
    }

    pub(super) fn test_signal(&mut self, kind: Kind) -> Vec<Effect> {
        let Some(setup) = self.setup.as_ref().filter(|_| !self.is_taken() && self.scanning.is_none()) else {
            return Vec::new();
        };
        let Some(source) = setup.chosen(kind) else { return Vec::new() };
        let now = nn_scan::by_hand(setup.settings.tuning(kind), source.position);
        let known = self.known(setup, kind);
        self.begin(What::Manual(kind), Some((known, now)), ScanOrder::Watch)
    }

    fn begin(&mut self, what: What, test: Option<(Vec<Transponder>, Transponder)>, order: ScanOrder) -> Vec<Effect> {
        let satellite = match (&test, &self.setup) {
            (Some((_, now)), Some(setup)) => setup.settings.name(now.tuning.kind()).to_owned(),
            _ => String::new(),
        };
        let title = self.label(if test.is_some() { "scants.test" } else { "scants.head" });
        let mut effects = self.end_all("a channel search was started");
        self.scanning = Some(Box::new(Scanning {
            what,
            frequency: test.as_ref().map(|(_, now)| describe(&now.tuning)).unwrap_or_default(),
            test,
            over: false,
            later: None,
            satellite,
            numbers: (0, 0),
            turning: None,
            provider: String::new(),
            channel: String::new(),
            counts: Counts::default(),
            signal: Signal::default(),
            dish: None,
            notes: Vec::new(),
        }));
        let mut screen = FactsScreen::new(self.skin.clone(), self.profile.clone(), self.size, title);
        screen.set_clock(self.clock());
        screen.set(self.scan_facts());
        effects.extend([Effect::Scan(ScanOrder::Save), Effect::LeaveLive]);
        effects.extend(self.push(Content::Scanning(Box::new(screen))));
        effects.push(Effect::Scan(order));
        effects
    }

    fn scan_facts(&self) -> Vec<Fact> {
        let Some(scan) = &self.scanning else { return Vec::new() };
        let kind = match scan.what {
            What::Auto(kind) | What::Manual(kind) => kind,
            What::Several => Kind::Satellite,
            What::Cable => Kind::Cable,
        };
        let line = |key: &str, value: String| Fact::Line(self.label(key), value);
        let source = match kind {
            Kind::Satellite => "scants.actsatellite",
            Kind::Cable => "scants.actcable",
            Kind::Terrestrial => "scants.actterrestrial",
        };
        let mut facts = vec![line(source, scan.satellite.clone())];
        if scan.test.is_none() {
            facts.push(line("scants.transponders", format!("{}/{}", scan.numbers.0, scan.numbers.1)));
        }
        let turning = scan.turning.map(|time| self.text("scan.turning").replace("%s", &time.as_secs().to_string()));
        facts.push(line("scants.freqdata", turning.unwrap_or_else(|| scan.frequency.clone())));
        if scan.test.is_none() {
            let Counts { tv, radio, data, .. } = scan.counts;
            facts.extend([
                line("scants.provider", scan.provider.clone()),
                line("scants.channel", scan.channel.clone()),
                Fact::Gap,
                line("scants.numberoftvservices", tv.to_string()),
                line("scants.numberofradioservices", radio.to_string()),
                line("scants.numberofdataservices", data.to_string()),
                line("scants.numberoftotalservices", scan.counts.channels().to_string()),
            ]);
        }
        let level = |key: &str, value: u16, text: Option<String>| {
            let share = (u32::from(value) * 1000 / u32::from(u16::MAX)) as u16;
            Fact::Level(self.label(key), text.unwrap_or_else(|| format!("{} %", (share + 5) / 10)), share)
        };
        let decibel = scan.signal.snr_db.map(|db| format!("{db:.1} dB").replace('.', self.text("unit.decimal")));
        // not every driver measures it
        let unknown = (scan.signal.locked && scan.signal.strength == 0).then(|| "-".to_owned());
        let locked = if scan.signal.locked { "scan.locked" } else { "scan.no_signal" };
        facts.extend([
            Fact::Gap,
            Fact::Line(self.label("scan.signal"), self.text(locked).to_owned()),
            level("scan.strength", scan.signal.strength, unknown),
            level("scan.quality", scan.signal.snr, decibel),
        ]);
        if let Some(dish) = &scan.dish {
            facts.extend(self.dish_facts(dish));
        }
        if !scan.notes.is_empty() {
            facts.push(Fact::Gap);
            facts.extend(scan.notes.iter().cloned().map(Fact::Text));
        }
        facts
    }

    pub(super) fn update_scan_window(&mut self) -> Vec<Effect> {
        let facts = self.scan_facts();
        let window = self.layers.iter_mut().find_map(|layer| match &mut layer.content {
            Content::Scanning(screen) => Some(screen),
            _ => None,
        });
        window.map(|screen| screen.set(facts)).map(|()| Effect::Draw).into_iter().collect()
    }

    /// How it goes.
    pub fn scan_message(&mut self, message: Message) -> Vec<Effect> {
        let no_tuner = |state: &Self, name: &str| state.text("scan.no_tuner").replace("%s", name);
        let note = match &message {
            Message::NoTuner { name, error } => {
                let name = if name.is_empty() { self.scanning.as_ref().map_or("", |s| &s.satellite) } else { name };
                let why = error.as_ref().map_or(String::new(), |e| format!(" ({e})"));
                Some(no_tuner(self, name) + &why)
            }
            _ => None,
        };
        let Some(scan) = self.scanning.as_mut().filter(|scan| !scan.over) else { return Vec::new() };
        scan.notes.extend(note);
        match message {
            Message::Satellite { name, .. } => scan.satellite = name,
            Message::Transponder { number, of, transponder } => {
                (scan.numbers, scan.frequency) = ((number, of), describe(&transponder.tuning));
            }
            Message::Turning(time) => scan.turning = Some(time),
            Message::Signal(signal) => (scan.signal, scan.turning) = (signal, None),
            Message::Channel { provider, name, counts, .. } => {
                (scan.provider, scan.channel, scan.counts) = (provider, name, counts);
            }
            Message::Network { name, position } => {
                if let Some(dish) = &mut scan.dish {
                    dish.found(name, position);
                }
            }
            Message::Best => {
                if let Some(dish) = &mut scan.dish {
                    dish.stopped();
                }
            }
            Message::NoTuner { .. } => {}
            Message::Failed { .. } | Message::Dish { .. } => return Vec::new(),
            Message::Finished { end, counts } => {
                scan.counts = counts;
                return self.scan_over(&end);
            }
        }
        self.update_scan_window()
    }

    fn scan_over(&mut self, end: &End) -> Vec<Effect> {
        let Some(scan) = &mut self.scanning else { return Vec::new() };
        (scan.over, scan.turning) = (true, None);
        let title = match end {
            End::Saved => "scants.finished",
            End::Aborted => "scants.canceled",
            End::Nothing | End::Failed(_) => "scants.failed",
        };
        if let End::Failed(e) = end {
            scan.notes.push(e.to_string());
        }
        let later = scan.later.take();
        // nothing is left to be asked
        self.layers.retain(|layer| !matches!(&layer.content, Content::Ask { order: Order::AbortScan, .. }));
        self.rearranged = true;
        let title = self.text(title).to_owned();
        for layer in &mut self.layers {
            if let Content::Scanning(screen) = &mut layer.content {
                screen.set_title(title.clone());
            }
        }
        let mut effects = self.start_waiting();
        match later {
            Some(later) => {
                self.close_scan_window();
                effects.extend(self.do_later(later));
            }
            None => effects.extend(self.update_scan_window()),
        }
        effects
    }

    pub(super) fn close_scan_window(&mut self) {
        if self.scanning.take().is_some() {
            self.layers.retain(|layer| !matches!(layer.content, Content::Scanning(_)));
            self.rearranged = true;
        }
    }

    /// Back to the pages and to what was on before.
    pub(super) fn leave_scan(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.is_scanning() {
            effects.push(Effect::Scan(ScanOrder::Leave));
        }
        self.close_scan_window();
        self.renew_forms(false);
        effects.extend(self.refresh());
        effects.extend(self.tune_in_again());
        effects
    }

    /// Has the search end. A test ends at once.
    pub(super) fn end_scan(&mut self, later: Option<Later>) -> Vec<Effect> {
        let Some(scan) = self.scanning.as_mut().filter(|scan| !scan.over) else { return Vec::new() };
        if scan.test.is_none() {
            scan.later = later.or(scan.later);
            return vec![Effect::Scan(ScanOrder::Abort)];
        }
        self.close_scan_window();
        let mut effects = vec![Effect::Scan(ScanOrder::Leave)];
        effects.extend(self.refresh());
        effects.extend(match later {
            Some(later) => self.do_later(later),
            None => self.tune_in_again(),
        });
        effects
    }

    /// Keys in the window.
    pub(super) fn act_on_scan(&mut self, action: Action) -> Vec<Effect> {
        let Some(scan) = &mut self.scanning else { return self.pop() };
        if matches!(action, Action::VolumeUp | Action::VolumeDown | Action::Mute) {
            return self.act_on_sound(action);
        }
        if scan.over {
            return self.leave_scan();
        }
        if scan.dish.is_some() {
            return self.act_on_dish(action);
        }
        let Some((known, now)) = &mut scan.test else {
            return match action {
                Action::Back => {
                    let text = self.text("scants.abort_body").to_owned();
                    self.ask(&text, false, Order::AbortScan)
                }
                Action::Left | Action::Right if self.viewing.sides == Sides::Volume => {
                    self.change_volume(action == Action::Right)
                }
                _ => Vec::new(),
            };
        };
        let at = frequency(&now.tuning);
        let next = match action {
            Action::Up | Action::Right => known.iter().find(|other| frequency(&other.tuning) > at),
            Action::Down | Action::Left => known.iter().rfind(|other| frequency(&other.tuning) < at),
            _ => return self.leave_scan(),
        };
        let Some(next) = next.cloned() else { return Vec::new() };
        (scan.frequency, scan.signal, *now) = (describe(&next.tuning), Signal::default(), next);
        let mut effects = self.update_scan_window();
        effects.push(Effect::Scan(ScanOrder::Watch));
        effects
    }
}
