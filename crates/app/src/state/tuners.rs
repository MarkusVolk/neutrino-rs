//! The setup of the tuners: how each is connected, the switches and motors of the dish, and the LNBs.

use super::setup::{Does, Form, Line, Place, Takes};
use super::{Effect, State};
use nn_dvb::sources::Kind;
use nn_dvb::tuners::{Diseqc, FrontendConfig, Mode, SatelliteSetup, Tuner, TunerId};
use nn_ui::{Colour, MenuItem, Shortcut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    All,
    /// Where the dish stands.
    Site,
    One(TunerId),
    Satellites(TunerId),
    /// The satellites that were chosen.
    Lnbs(TunerId),
    Satellite(TunerId, i16),
    Unicable(TunerId),
    Motor(TunerId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SitePlace {
    /// 1 is north.
    LatitudeSide,
    Latitude,
    /// 1 is west.
    LongitudeSide,
    Longitude,
    Repeats,
}

/// A value of one tuner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TunerPlace {
    Mode,
    /// The tuner it is linked to, by number.
    Master,
    Only,
    Powered,
    Diseqc,
    Repeats,
    CommittedFirst,
    Slot,
    UserBand,
    Pin,
    Speed,
    HighVoltage,
    Usals,
    Swap,
    Satellite(i16, SatellitePlace),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SatellitePlace {
    Configured,
    Input,
    /// The input of a cable that several share.
    Bank,
    Committed,
    Uncommitted,
    Motor,
    Usals,
    Low,
    High,
    Switch,
}

const MODES: [(i64, &str); 5] = [
    (0, "satsetup.fe_mode_unused"),
    (1, "satsetup.fe_mode_independent"),
    (2, "satsetup.fe_mode_master"),
    (3, "satsetup.fe_mode_link_loop"),
    (4, "satsetup.fe_mode_link_twin"),
];
const DISEQC: [(Diseqc, &str); 7] = [
    (Diseqc::None, "satsetup.nodiseqc"),
    (Diseqc::Mini, "satsetup.minidiseqc"),
    (Diseqc::V1_0, "satsetup.diseqc10"),
    (Diseqc::V1_1, "satsetup.diseqc11"),
    (Diseqc::Advanced, "satsetup.diseqc_advanced"),
    (Diseqc::Unicable, "satsetup.unicable"),
    (Diseqc::Unicable2, "satsetup.unicable2"),
];
/// Millionths of a degree.
const DEGREE: f64 = 1_000_000.0;

fn mode_number(mode: Mode) -> i64 {
    match mode {
        Mode::Unused => 0,
        Mode::Own => 1,
        Mode::Master => 2,
        Mode::Loop(_) => 3,
        Mode::Twin(_) => 4,
    }
}

impl State {
    pub(super) fn show_tuners(&mut self) -> Vec<Effect> {
        match self.load_setup() {
            Ok(()) => self.show_form(Page::All),
            Err(effects) => effects,
        }
    }

    fn set_up_tuner(&self, id: TunerId) -> Option<&Tuner> {
        self.setup.as_ref()?.tuners.get(id)
    }

    /// Those this one could be linked to.
    fn masters(&self, tuner: &Tuner) -> Vec<TunerId> {
        let all = self.setup.iter().flat_map(|setup| &setup.tuners.list);
        let fits = |other: &&Tuner| {
            other.id != tuner.id && other.deliveries == tuner.deliveries && other.config.mode == Mode::Master
        };
        all.filter(fits).map(|other| other.id).collect()
    }

    fn has_links(&self, id: TunerId) -> bool {
        let links = |mode| matches!(mode, Mode::Loop(master) | Mode::Twin(master) if master == id.number);
        self.setup.iter().flat_map(|setup| &setup.tuners.list).any(|other| links(other.config.mode))
    }

    fn tuner_name(&self, id: TunerId) -> String {
        let known = self.schedule.as_ref().and_then(|schedule| schedule.reach().name(id));
        let place = self.setup.iter().flat_map(|setup| &setup.tuners.list).position(|tuner| tuner.id == id);
        let number = place.map_or(id.number as usize, |at| at + 1);
        let tuner = self.text("satsetup.fe_tuner");
        known.map_or_else(|| format!("{tuner} {number}"), |name| format!("{tuner} {number}: {name}"))
    }

    pub(super) fn tuner_title(&self, page: Page) -> String {
        match page {
            Page::All => self.text("satsetup.fe_setup").to_owned(),
            Page::Site | Page::Motor(_) => self.text("satsetup.extended_motor").to_owned(),
            Page::One(id) => self.tuner_name(id),
            Page::Satellites(_) => self.text("satsetup.select_sat").to_owned(),
            Page::Lnbs(_) => self.text("satsetup.sat_setup").to_owned(),
            Page::Satellite(_, position) => self.satellite_name(position),
            Page::Unicable(_) => self.text("satsetup.uni_settings").to_owned(),
        }
    }

    fn satellite_name(&self, position: i16) -> String {
        let source = self.setup.as_ref().and_then(|setup| setup.satellites().find(|s| s.position == position));
        source.map_or_else(|| format!("{:.1}°", f32::from(position) / 10.0), |source| source.name.clone())
    }

    pub(super) fn tuner_lines(&self, page: Page) -> Vec<Line> {
        let tuner = |id, lines: fn(&Self, &Tuner) -> Vec<Line>| {
            self.set_up_tuner(id).map(|t| lines(self, t)).unwrap_or_default()
        };
        match page {
            Page::All => self.all_tuners(),
            Page::Site => self.site_lines(),
            Page::One(id) => tuner(id, Self::one_tuner),
            Page::Satellites(id) => tuner(id, Self::satellite_choice),
            Page::Lnbs(id) => tuner(id, Self::lnb_list),
            Page::Satellite(id, position) => {
                self.set_up_tuner(id).map(|tuner| self.satellite_lines(tuner, position)).unwrap_or_default()
            }
            Page::Unicable(id) => tuner(id, Self::unicable_lines),
            Page::Motor(id) => tuner(id, Self::motor_lines),
        }
    }

    fn all_tuners(&self) -> Vec<Line> {
        let Some(setup) = &self.setup else { return Vec::new() };
        let mut colours = [Colour::Red, Colour::Green, Colour::Yellow, Colour::Blue].into_iter();
        let one = |tuner: &Tuner| {
            let mode = MODES[mode_number(tuner.config.mode) as usize].1;
            let item = MenuItem {
                value: self.text(mode).to_owned(),
                hint: self.text("menu.hint_scan_setup_fe").to_owned(),
                key: colours.next().map(Shortcut::Colour),
                disabled: self.is_taken(),
                ..MenuItem::entry(self.tuner_name(tuner.id))
            };
            (item, Does::Open(Page::One(tuner.id).into()))
        };
        let mut lines: Vec<Line> = setup.tuners.list.iter().map(one).collect();
        let busy = self.schedule.iter().flat_map(|schedule| schedule.reach().busy());
        lines.extend(busy.map(|id| {
            let hint = self.text("satsetup.fe_busy_hint").to_owned();
            let value = self.text("satsetup.fe_busy").to_owned();
            (MenuItem { value, hint, ..MenuItem::entry(self.tuner_name(*id)) }, Does::Nothing)
        }));
        lines.push((MenuItem::separator(), Does::Nothing));
        lines.extend(self.option_lines());
        if setup.has(Kind::Satellite) {
            let motor = self.named("satsetup.extended_motor", "menu.hint_scan_usals");
            lines.push((motor, Does::Open(Page::Site.into())));
        }
        lines
    }

    fn site_lines(&self) -> Vec<Line> {
        let line = |name, hint, place, takes| self.value_line(self.named(name, hint), Place::Site(place), takes);
        let (north, east) = ([(0, "extra.south"), (1, "extra.north")], [(0, "extra.east"), (1, "extra.west")]);
        let latitude = Takes::Degrees(90);
        vec![
            line("extra.ladirection", "menu.hint_scan_ladirection", SitePlace::LatitudeSide, self.one_of(&north)),
            line("extra.latitude", "menu.hint_scan_latitude", SitePlace::Latitude, latitude),
            line("extra.lodirection", "menu.hint_scan_lodirection", SitePlace::LongitudeSide, self.one_of(&east)),
            line("extra.longitude", "menu.hint_scan_longitude", SitePlace::Longitude, Takes::Degrees(180)),
            line("satsetup.usals_repeat", "menu.hint_scan_usals_repeat", SitePlace::Repeats, self.or_off(0, 10, 0)),
        ]
    }

    /// The numbers from `off` on, which is none, shown with this added.
    fn or_off(&self, off: i64, last: i64, add: i64) -> Takes {
        let first = (off, self.text("options.off").to_owned());
        Takes::One(std::iter::once(first).chain((off + 1..=last).map(|n| (n, (n + add).to_string()))).collect())
    }

    /// A value that may be out of question now.
    fn tuner_line(&self, id: TunerId, item: MenuItem, active: bool, place: TunerPlace, takes: Takes) -> Line {
        self.value_line(MenuItem { disabled: !active, ..item }, Place::Tuner(id, place), takes)
    }

    fn one_tuner(&self, tuner: &Tuner) -> Vec<Line> {
        let (id, config) = (tuner.id, &tuner.config);
        let is_only = self.setup.as_ref().is_some_and(|setup| setup.tuners.list.len() == 1);
        let masters = self.masters(tuner);
        let satellite = tuner.deliveries.satellite();
        let modes = match (satellite, masters.is_empty()) {
            (false, _) => &MODES[..2],
            (true, true) => &MODES[..3],
            (true, false) => &MODES[..],
        };
        let mode = MenuItem {
            key: Some(Shortcut::Colour(Colour::Red)),
            ..self.named("satsetup.fe_mode", "menu.hint_scan_femode")
        };
        let mut lines =
            vec![self.tuner_line(id, mode, !is_only && !self.has_links(id), TunerPlace::Mode, self.one_of(modes))];
        if tuner.deliveries.hybrid() {
            let mut kinds = vec![(0, "tunersetup.hybrid")];
            kinds.extend(tuner.deliveries.cable().then_some((1, "tunersetup.cable")));
            kinds.extend(tuner.deliveries.terrestrial().then_some((2, "tunersetup.terr")));
            kinds.extend(satellite.then_some((3, "tunersetup.sat")));
            let item = self.named("tunersetup.mode", "menu.hint_scan_femode");
            lines.push(self.tuner_line(id, item, true, TunerPlace::Only, self.one_of(&kinds)));
        }
        if tuner.deliveries.terrestrial() {
            let item = self.named("tunersetup.power", "menu.hint_scan_femode");
            let active = matches!(config.only, 0 | 2);
            lines.push(self.tuner_line(id, item, active, TunerPlace::Powered, self.on_off()));
        }
        if satellite {
            lines.extend(self.dish_lines(tuner, &masters, is_only));
        }
        lines
    }

    fn dish_lines(&self, tuner: &Tuner, masters: &[TunerId], is_only: bool) -> Vec<Line> {
        let (id, config) = (tuner.id, &tuner.config);
        let (linked, diseqc) = (config.mode.is_linked(), config.diseqc);
        let own = !linked && config.mode != Mode::Unused;
        let mut lines = Vec::new();
        if !is_only {
            let item = MenuItem {
                key: Some(Shortcut::Colour(Colour::Green)),
                ..self.named("satsetup.fe_mode_master", "menu.hint_scan_felink")
            };
            let names = masters.iter().map(|master| (i64::from(master.number), self.tuner_name(*master))).collect();
            lines.push(self.tuner_line(id, item, linked, TunerPlace::Master, Takes::One(names)));
        }
        let of_master = match config.mode {
            Mode::Twin(number) => {
                masters.iter().find(|master| master.number == number).and_then(|id| self.set_up_tuner(*id))
            }
            _ => None,
        };
        // a twin may have a cable that several share while its master has none
        let fits = |kind: Diseqc| of_master.is_none_or(|m| kind == m.config.diseqc || kind == Diseqc::Unicable);
        let kinds: Vec<_> =
            DISEQC.iter().filter(|(kind, _)| fits(*kind)).map(|(kind, key)| (*kind as i64, *key)).collect();
        let item = self.named("satsetup.diseqc", "menu.hint_scan_diseqctype");
        let active = own || matches!(config.mode, Mode::Twin(_));
        lines.push(self.tuner_line(id, item, active, TunerPlace::Diseqc, self.one_of(&kinds)));
        let item = self.named("satsetup.diseqcrepeat", "menu.hint_scan_diseqcrepeat");
        let active = own && diseqc != Diseqc::None && !diseqc.is_unicable();
        let repeats = Takes::One((0..=2).map(|n| (n, n.to_string())).collect());
        lines.push(self.tuner_line(id, item, active, TunerPlace::Repeats, repeats));
        let item = self.named("satsetup.diseqc_order", "menu.hint_scan_diseqcorder");
        let active = own && matches!(diseqc, Diseqc::V1_1 | Diseqc::Advanced);
        let orders = [(1, "satsetup.diseqc_com_uncom"), (0, "satsetup.diseqc_uncom_com")];
        lines.push(self.tuner_line(id, item, active, TunerPlace::CommittedFirst, self.one_of(&orders)));

        let open = |name, hint, disabled, page: Page| {
            (MenuItem { disabled, ..self.named(name, hint) }, Does::Open(page.into()))
        };
        let chosen = config.satellites.values().filter(|setup| setup.configured).count();
        let all = self.setup.as_ref().map_or(0, |setup| setup.satellites().count());
        let mut select = open("satsetup.select_sat", "menu.hint_scan_satadd", !own, Page::Satellites(id));
        select.0.value = format!("{chosen}/{all}");
        lines.push(select);
        lines.push(open("satsetup.sat_setup", "menu.hint_scan_satsetup", !own || chosen == 0, Page::Lnbs(id)));
        let unicable = config.mode != Mode::Unused && diseqc.is_unicable();
        lines.push(open("satsetup.uni_settings", "menu.hint_uni_setup", !unicable, Page::Unicable(id)));
        let mut motor = open("satsetup.extended_motor", "menu.hint_scan_motor", !own, Page::Motor(id));
        motor.0.key = Some(Shortcut::Colour(Colour::Blue));
        lines.push(motor);
        lines
    }

    fn satellite_choice(&self, tuner: &Tuner) -> Vec<Line> {
        let line = |source: &nn_dvb::sources::Source| {
            let hint = self.text("menu.hint_scan_satadd").to_owned();
            let item = MenuItem { hint, ..MenuItem::entry(source.name.clone()) };
            let place = TunerPlace::Satellite(source.position, SatellitePlace::Configured);
            self.tuner_line(tuner.id, item, true, place, self.on_off())
        };
        self.setup.iter().flat_map(|setup| setup.satellites()).map(line).collect()
    }

    fn lnb_list(&self, tuner: &Tuner) -> Vec<Line> {
        let unicable = tuner.config.diseqc.is_unicable();
        let line = |(position, setup): (&i16, &SatelliteSetup)| {
            let input = i32::from(setup.input.unwrap_or(0));
            let value = match (unicable, setup.input, setup.motor) {
                (true, ..) => format!("{} {input}", self.text("unicable.lnb")),
                (false, None, motor) => format!("DiSEqC - / Rotor {motor}"),
                (false, Some(_), motor) => format!("DiSEqC {} / Rotor {motor}", input + 1),
            };
            let hint = self.text("menu.hint_scan_lnbconfig").to_owned();
            let item = MenuItem { value, hint, ..MenuItem::entry(self.satellite_name(*position)) };
            (item, Does::Open(Page::Satellite(tuner.id, *position).into()))
        };
        tuner.config.satellites.iter().filter(|(_, setup)| setup.configured).map(line).collect()
    }

    fn satellite_lines(&self, tuner: &Tuner, position: i16) -> Vec<Line> {
        let diseqc = tuner.config.diseqc;
        let line = |name, hint, active, place, takes| {
            let item = MenuItem { hint: self.hint(hint), ..MenuItem::entry(self.text(name)) };
            self.tuner_line(tuner.id, item, active, TunerPlace::Satellite(position, place), takes)
        };
        let mhz = || Takes::Number(0, 99_999);
        let mut lines = if diseqc.is_unicable() {
            let last = if diseqc == Diseqc::Unicable { 1 } else { 3 };
            let banks = Takes::One((0..=last).map(|n| (n, n.to_string())).collect());
            vec![line("unicable.lnb", "", true, SatellitePlace::Bank, banks)]
        } else {
            let (advanced, input) = (diseqc == Diseqc::Advanced, || self.or_off(-1, 15, 1));
            let one = !advanced && diseqc != Diseqc::None;
            vec![
                line("satsetup.diseqc_input", "menu.hint_scan_diseqc", one, SatellitePlace::Input, input()),
                line("satsetup.comm_input", "menu.hint_scan_commited", advanced, SatellitePlace::Committed, input()),
                line(
                    "satsetup.uncomm_input",
                    "menu.hint_scan_uncommited",
                    advanced,
                    SatellitePlace::Uncommitted,
                    input(),
                ),
                line(
                    "satsetup.motor_pos",
                    "menu.hint_scan_motorpos",
                    true,
                    SatellitePlace::Motor,
                    self.or_off(0, 64, 0),
                ),
                line("extra.use_gotoxx", "menu.hint_scan_useusals", true, SatellitePlace::Usals, self.on_off()),
            ]
        };
        lines.extend([
            line("satsetup.lofl", "menu.hint_scan_lofl", true, SatellitePlace::Low, mhz()),
            line("satsetup.lofh", "menu.hint_scan_lofh", true, SatellitePlace::High, mhz()),
            line("satsetup.lofs", "menu.hint_scan_lofs", true, SatellitePlace::Switch, mhz()),
        ]);
        lines
    }

    fn hint(&self, key: &str) -> String {
        if key.is_empty() { String::new() } else { self.text(key).to_owned() }
    }

    fn unicable_lines(&self, tuner: &Tuner) -> Vec<Line> {
        let line = |name, hint, place, takes| {
            let item = MenuItem { hint: self.hint(hint), ..MenuItem::entry(self.text(name)) };
            self.tuner_line(tuner.id, item, true, place, takes)
        };
        let last = if tuner.config.diseqc == Diseqc::Unicable { 7 } else { 31 };
        let slots = Takes::One((0..=last).map(|n| (n, n.to_string())).collect());
        vec![
            line("unicable.scr", "", TunerPlace::Slot, slots),
            line("unicable.freq", "", TunerPlace::UserBand, Takes::Number(0, 9999)),
            line("unicable.pin", "unicable.pin_hint", TunerPlace::Pin, Takes::Number(0, 255)),
        ]
    }

    fn motor_lines(&self, tuner: &Tuner) -> Vec<Line> {
        let line = |name, hint, place, takes| self.tuner_line(tuner.id, self.named(name, hint), true, place, takes);
        let (point, second) = (self.text("unit.decimal"), self.text("unit.short.second"));
        let speed = |n: i64| (n, format!("{}{point}{}°/{second}", n / 10, n % 10));
        let speeds = Takes::One((0..=64).map(speed).collect());
        vec![
            line("extra.zapit_motor_speed", "menu.hint_scan_motor_speed", TunerPlace::Speed, speeds),
            line("extra.zapit_hvoltage", "menu.hint_scan_motor_18v", TunerPlace::HighVoltage, self.on_off()),
            line("satsetup.use_usals", "menu.hint_scan_usalsall", TunerPlace::Usals, self.on_off()),
            line("extra.rotor_swap", "menu.hint_rotor_swap", TunerPlace::Swap, self.on_off()),
            (MenuItem::separator(), Does::Nothing),
            self.finder_line(self.has_no_satellite(), Some(Colour::Blue)),
        ]
    }

    // --- the values ---

    pub(super) fn site_number(&self, place: SitePlace) -> i64 {
        let Some(setup) = &self.setup else { return 0 };
        let site = &setup.options.site;
        let millionths = |degrees: f64| (degrees.abs() * DEGREE).round() as i64;
        match place {
            // the side counts for 0 degrees, too
            SitePlace::LatitudeSide => site.latitude.is_sign_positive().into(),
            SitePlace::Latitude => millionths(site.latitude),
            SitePlace::LongitudeSide => site.longitude.is_sign_negative().into(),
            SitePlace::Longitude => millionths(site.longitude),
            SitePlace::Repeats => site.repeats.into(),
        }
    }

    pub(super) fn set_site_number(&mut self, place: SitePlace, value: i64) {
        let Some(setup) = &mut self.setup else { return };
        let site = &mut setup.options.site;
        let side = |degrees: f64, positive: bool| if positive { degrees.abs() } else { -degrees.abs() };
        match place {
            SitePlace::LatitudeSide => site.latitude = side(site.latitude, value != 0),
            SitePlace::Latitude => site.latitude = (value as f64 / DEGREE).copysign(site.latitude),
            SitePlace::LongitudeSide => site.longitude = side(site.longitude, value == 0),
            SitePlace::Longitude => site.longitude = (value as f64 / DEGREE).copysign(site.longitude),
            SitePlace::Repeats => site.repeats = value as u32,
        }
        let site = *site;
        setup.tuners.list.iter_mut().for_each(|tuner| tuner.config.site = site);
    }

    pub(super) fn tuner_number(&self, id: TunerId, place: TunerPlace) -> i64 {
        let Some(config) = self.set_up_tuner(id).map(|tuner| &tuner.config) else { return 0 };
        let FrontendConfig { mode, diseqc, unicable, satellites, .. } = config;
        match place {
            TunerPlace::Mode => mode_number(*mode),
            TunerPlace::Master => match mode {
                Mode::Loop(master) | Mode::Twin(master) => (*master).into(),
                _ => -1,
            },
            TunerPlace::Only => config.only.into(),
            TunerPlace::Powered => config.powered.into(),
            TunerPlace::Diseqc => *diseqc as i64,
            TunerPlace::Repeats => config.repeats.into(),
            TunerPlace::CommittedFirst => config.committed_first.into(),
            TunerPlace::Slot => unicable.slot.into(),
            TunerPlace::UserBand => unicable.frequency.into(),
            TunerPlace::Pin => unicable.pin.into(),
            TunerPlace::Speed => config.motor_speed.into(),
            TunerPlace::HighVoltage => config.high_voltage.into(),
            TunerPlace::Usals => config.usals.into(),
            TunerPlace::Swap => config.rotor_swap.into(),
            TunerPlace::Satellite(position, place) => {
                let setup = satellites.get(&position).copied().unwrap_or_default();
                let input = |input: Option<u8>| input.map_or(-1, i64::from);
                match place {
                    SatellitePlace::Configured => setup.configured.into(),
                    SatellitePlace::Input => input(setup.input),
                    SatellitePlace::Bank => setup.input.unwrap_or(0).into(),
                    SatellitePlace::Committed => input(setup.committed),
                    SatellitePlace::Uncommitted => input(setup.uncommitted),
                    SatellitePlace::Motor => setup.motor.into(),
                    SatellitePlace::Usals => setup.usals.into(),
                    SatellitePlace::Low => setup.lnb.low.into(),
                    SatellitePlace::High => setup.lnb.high.into(),
                    SatellitePlace::Switch => setup.lnb.switch.into(),
                }
            }
        }
    }

    pub(super) fn set_tuner_number(&mut self, id: TunerId, place: TunerPlace, value: i64) {
        let master = self.set_up_tuner(id).and_then(|tuner| self.masters(tuner).first().map(|master| master.number));
        let Some(setup) = &mut self.setup else { return };
        let Some(config) = setup.tuners.get_mut(id).map(|tuner| &mut tuner.config) else { return };
        let (number, on) = (u32::try_from(value).unwrap_or(0), value != 0);
        let byte = number.min(255) as u8;
        match place {
            TunerPlace::Mode => {
                config.mode = match (value, master) {
                    (0, _) => Mode::Unused,
                    (2, _) => Mode::Master,
                    (3, Some(master)) => Mode::Loop(master),
                    (4, Some(master)) => Mode::Twin(master),
                    _ => Mode::Own,
                };
            }
            TunerPlace::Master => {
                config.mode = match config.mode {
                    Mode::Loop(_) => Mode::Loop(number),
                    Mode::Twin(_) => Mode::Twin(number),
                    other => other,
                };
            }
            TunerPlace::Only => config.only = number,
            TunerPlace::Powered => config.powered = on,
            TunerPlace::Diseqc => {
                let kind = DISEQC.iter().find(|(kind, _)| *kind as i64 == value);
                config.diseqc = kind.map_or(Diseqc::None, |(kind, _)| *kind);
            }
            TunerPlace::Repeats => config.repeats = byte,
            TunerPlace::CommittedFirst => config.committed_first = on,
            TunerPlace::Slot => config.unicable.slot = byte,
            TunerPlace::UserBand => config.unicable.frequency = number,
            TunerPlace::Pin => config.unicable.pin = byte,
            TunerPlace::Speed => config.motor_speed = number,
            TunerPlace::HighVoltage => config.high_voltage = on,
            TunerPlace::Usals => config.usals = on,
            TunerPlace::Swap => config.rotor_swap = on,
            TunerPlace::Satellite(position, place) => {
                let satellite = config.satellites.entry(position).or_default();
                let input = u8::try_from(value).ok();
                match place {
                    SatellitePlace::Configured => satellite.configured = on,
                    SatellitePlace::Input | SatellitePlace::Bank => satellite.input = input,
                    SatellitePlace::Committed => satellite.committed = input,
                    SatellitePlace::Uncommitted => satellite.uncommitted = input,
                    SatellitePlace::Motor => satellite.motor = byte,
                    SatellitePlace::Usals => satellite.usals = on,
                    SatellitePlace::Low => satellite.lnb.low = number,
                    SatellitePlace::High => satellite.lnb.high = number,
                    SatellitePlace::Switch => satellite.lnb.switch = number,
                }
            }
        }
        setup.tuners.follow_masters();
    }
}

impl From<Page> for Form {
    fn from(page: Page) -> Self {
        Self::Tuner(page)
    }
}
