//! scan.conf: what the user last set for a scan. Format: docs/contracts/files.md, section 1.3. What belongs to the
//! fast scan and to bouquets of the network, both not built any more, stays in the file as it is.

use crate::names::ProviderNames;
use crate::save::Merge;
use crate::scan::{Request, Target, Wanted};
use nn_config::KeyValues;
use nn_dvb::lists::{Cable, InputStream, Satellite, System, Terrestrial, Tuning};
use nn_dvb::sources::{Kind, Source};
use nn_dvb::text::Encodings;
use nn_dvb::{Error, Options, Result, Tuners};
use std::path::{Path, PathBuf};

const TV: i64 = 0x20;
const RADIO: i64 = 0x40;
const DATA: i64 = 0x80;

/// Numbers the old program has for delivery systems.
const DVB_S: i64 = 1;
const DVB_S2: i64 = 2;
const DVB_C: i64 = 4;
const DVB_T: i64 = 0x10;
const DVB_T2: i64 = 0x20;
const DVB_S2X: i64 = 0x1000;

const INVERSION_AUTO: u32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    file: KeyValues,
    pub merge: Merge,
    pub wanted: Wanted,
    /// Whether networks may name more transponders; by hand has a setting of its own.
    pub network: bool,
    pub network_by_hand: bool,
    pub reset_numbers: bool,
    pub logical_numbers: bool,
    pub logical_hd: bool,
    /// The names of what was chosen last, and the transponder by hand.
    pub satellite: String,
    pub satellite_tuning: Satellite,
    pub cable: String,
    pub cable_tuning: Cable,
    /// 0 for any.
    pub cable_network: u16,
    pub terrestrial: String,
    pub terrestrial_tuning: Terrestrial,
}

impl Default for Settings {
    fn default() -> Self {
        Self::read(KeyValues::default())
    }
}

fn integer(text: &str) -> i64 {
    let text = text.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let value: i64 = digits[..end].parse().unwrap_or(0);
    if digits.len() < text.len() { -value } else { value }
}

impl Settings {
    /// The defaults without the file.
    pub fn load(path: &Path) -> Result<Self> {
        let file = KeyValues::load(path).map_err(|source| Error::Io { path: path.to_owned(), source })?;
        Ok(Self::read(file.unwrap_or_default()))
    }

    /// Leaves the file alone if nothing is different.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        let mut file = self.file.clone();
        let mut changed = false;
        for (key, value) in self.values() {
            changed |= file.set(key, &value);
        }
        if changed || !path.exists() {
            file.save(path).map_err(|source| Error::Io { path: path.to_owned(), source })?;
        }
        self.file = file;
        Ok(())
    }

    fn read(file: KeyValues) -> Self {
        let number = |key: &str, default: i64| file.get(key).map_or(default, integer);
        let value = |key: &str, default: i64| u32::try_from(number(key, default)).unwrap_or(0);
        let is_on = |key: &str, default: bool| number(key, default.into()) != 0;
        let name = |key: &str, default: &str| file.get(key).unwrap_or(default).to_owned();
        let types = number("scanType", TV | RADIO);
        let system = match number("sat_TP_delsys", DVB_S) {
            DVB_S2 | DVB_S2X => System::Dvbs2,
            _ => System::Dvbs,
        };
        let polarisation = number("sat_TP_pol", 0);
        let stream = (system == System::Dvbs2 && value("sat_TP_pli", 0) != 0).then(|| InputStream {
            id: value("sat_TP_pli", 0),
            scrambling_code: value("sat_TP_plc", 0),
            // the file has 0 for none, which means gold
            mode: value("sat_TP_plm", 0).max(1),
        });
        Self {
            merge: match number("bouquetMode", 3) {
                1 => Merge::Replace,
                // 0 once made new ones and does nothing any more
                0 | 2 => Merge::Keep,
                4 => Merge::Satellite,
                _ => Merge::Update,
            },
            wanted: Wanted {
                tv: types & TV != 0,
                radio: types & RADIO != 0,
                data: types & DATA != 0,
                free_only: is_on("scan_fta_flag", false),
            },
            network: is_on("scan_nit", true),
            network_by_hand: is_on("scan_nit_manual", false),
            reset_numbers: is_on("scan_reset_numbers", false),
            logical_numbers: is_on("scan_logical_numbers", false),
            logical_hd: is_on("scan_logical_hd", true),
            satellite: name("satName", "none"),
            satellite_tuning: Satellite {
                system,
                frequency: value("sat_TP_freq", 10_700_000),
                symbol_rate: value("sat_TP_rate", 27_500_000),
                vertical: polarisation & 1 != 0,
                circular: polarisation & 2 != 0,
                modulation: value("sat_TP_mod", 0),
                // 4/5 is only there with DVB-S2; old files mean 5/6 by it
                fec: match value("sat_TP_fec", 1) {
                    4 if system == System::Dvbs => 5,
                    fec => fec,
                },
                inversion: INVERSION_AUTO,
                stream,
            },
            cable: name("cableName", "none"),
            cable_tuning: Cable {
                frequency: kilohertz(value("cable_TP_freq", 369_000)),
                symbol_rate: value("cable_TP_rate", 6_875_000),
                modulation: value("cable_TP_mod", 3),
                fec: value("cable_TP_fec", 1),
                inversion: INVERSION_AUTO,
            },
            cable_network: number("cable_nid", 0) as u16,
            terrestrial: name("terrestrialName", ""),
            terrestrial_tuning: Terrestrial {
                second: number("terrestrial_TP_delsys", DVB_T) == DVB_T2,
                frequency: kilohertz(value("terrestrial_TP_freq", 369_000)),
                bandwidth: value("terrestrial_TP_bw", 3),
                modulation: value("terrestrial_TP_constel", 6),
                transmission: value("terrestrial_TP_transmit_mode", 2),
                fec_high: value("terrestrial_TP_coderate_HP", 9),
                fec_low: value("terrestrial_TP_coderate_LP", 9),
                guard: value("terrestrial_TP_guard", 4),
                hierarchy: value("terrestrial_TP_hierarchy", 4),
                inversion: INVERSION_AUTO,
                stream: value("terrestrial_TP_pli", 0),
            },
            file,
        }
    }

    fn values(&self) -> Vec<(&'static str, String)> {
        let on = |on: bool| i64::from(on);
        let Wanted { tv, radio, data, free_only } = self.wanted;
        let (sat, cable, antenna) = (&self.satellite_tuning, &self.cable_tuning, &self.terrestrial_tuning);
        let stream = sat.stream.unwrap_or(InputStream { id: 0, scrambling_code: 0, mode: 0 });
        let merge = match self.merge {
            Merge::Replace => 1,
            Merge::Keep => 2,
            Merge::Update => 3,
            Merge::Satellite => 4,
        };
        let system = match (sat.system, sat.stream) {
            (System::Dvbs, _) => DVB_S,
            (System::Dvbs2, None) => DVB_S2,
            (System::Dvbs2, Some(_)) => DVB_S2X,
        };
        let numbers: [(&'static str, i64); 33] = [
            ("bouquetMode", merge),
            ("scanType", on(tv) * TV + on(radio) * RADIO + on(data) * DATA),
            ("scan_fta_flag", on(free_only)),
            ("scan_nit", on(self.network)),
            ("scan_nit_manual", on(self.network_by_hand)),
            ("scan_reset_numbers", on(self.reset_numbers)),
            ("scan_logical_numbers", on(self.logical_numbers)),
            ("scan_logical_hd", on(self.logical_hd)),
            ("sat_TP_delsys", system),
            ("sat_TP_freq", sat.frequency.into()),
            ("sat_TP_rate", sat.symbol_rate.into()),
            ("sat_TP_pol", on(sat.vertical) | on(sat.circular) << 1),
            ("sat_TP_mod", sat.modulation.into()),
            ("sat_TP_fec", sat.fec.into()),
            ("sat_TP_pli", stream.id.into()),
            ("sat_TP_plc", stream.scrambling_code.into()),
            ("sat_TP_plm", stream.mode.into()),
            ("cable_TP_delsys", DVB_C),
            ("cable_TP_freq", cable.frequency.into()),
            ("cable_TP_rate", cable.symbol_rate.into()),
            ("cable_TP_mod", cable.modulation.into()),
            ("cable_TP_fec", cable.fec.into()),
            ("cable_nid", self.cable_network.into()),
            ("terrestrial_TP_delsys", if antenna.second { DVB_T2 } else { DVB_T }),
            // in Hz, as the old program needs it for the ids of the channels
            ("terrestrial_TP_freq", i64::from(antenna.frequency) * 1000),
            ("terrestrial_TP_bw", antenna.bandwidth.into()),
            ("terrestrial_TP_constel", antenna.modulation.into()),
            ("terrestrial_TP_transmit_mode", antenna.transmission.into()),
            ("terrestrial_TP_coderate_HP", antenna.fec_high.into()),
            ("terrestrial_TP_coderate_LP", antenna.fec_low.into()),
            ("terrestrial_TP_guard", antenna.guard.into()),
            ("terrestrial_TP_hierarchy", antenna.hierarchy.into()),
            ("terrestrial_TP_pli", antenna.stream.into()),
        ];
        let names = [("satName", &self.satellite), ("cableName", &self.cable), ("terrestrialName", &self.terrestrial)];
        let numbers = numbers.into_iter().map(|(key, value)| (key, value.to_string()));
        numbers.chain(names.into_iter().map(|(key, name)| (key, name.clone()))).collect()
    }

    /// The name chosen for this kind of signal.
    pub fn name(&self, kind: Kind) -> &str {
        match kind {
            Kind::Satellite => &self.satellite,
            Kind::Cable => &self.cable,
            Kind::Terrestrial => &self.terrestrial,
        }
    }

    /// Another satellite or provider. That of cable may say which network it has.
    pub fn choose(&mut self, source: &Source) {
        let name = match source.kind {
            Kind::Satellite => &mut self.satellite,
            Kind::Cable => &mut self.cable,
            Kind::Terrestrial => &mut self.terrestrial,
        };
        name.clone_from(&source.name);
        if source.network != 0 {
            self.cable_network = source.network;
        }
    }

    /// The transponder by hand becomes this one, for example that of the channel that is on.
    pub fn take_tuning(&mut self, tuning: &Tuning) {
        match tuning.clone() {
            Tuning::Satellite(satellite) => self.satellite_tuning = satellite,
            Tuning::Cable(cable) => self.cable_tuning = cable,
            Tuning::Terrestrial(terrestrial) => self.terrestrial_tuning = terrestrial,
        }
    }

    pub fn tuning(&self, kind: Kind) -> Tuning {
        match kind {
            Kind::Satellite => {
                Tuning::Satellite(Satellite { inversion: INVERSION_AUTO, ..self.satellite_tuning.clone() })
            }
            Kind::Cable => Tuning::Cable(Cable { inversion: INVERSION_AUTO, ..self.cable_tuning.clone() }),
            Kind::Terrestrial => {
                Tuning::Terrestrial(Terrestrial { inversion: INVERSION_AUTO, ..self.terrestrial_tuning.clone() })
            }
        }
    }

    /// What was chosen, all of it or the transponder by hand. None if the files do not know it.
    pub fn target(&self, kind: Kind, sources: &[Source], by_hand: bool) -> Option<Target> {
        let source = sources.iter().find(|source| source.kind == kind && source.name == self.name(kind))?.clone();
        Some(Target { source, only: by_hand.then(|| self.tuning(kind)) })
    }

    /// `lists` is the ZAPITDIR; `keep_numbers` is a setting of the program.
    pub fn request(
        &self,
        targets: Vec<Target>,
        options: &Options,
        keep_numbers: bool,
        lists: PathBuf,
        encodings: Encodings,
        providers: ProviderNames,
    ) -> Request {
        let by_hand = targets.iter().any(|target| target.only.is_some());
        Request {
            targets,
            wanted: self.wanted,
            network: if by_hand { self.network_by_hand } else { self.network },
            cable_network: (self.cable_network != 0).then_some(self.cable_network),
            logical_numbers: self.logical_numbers.then_some(self.logical_hd),
            merge: self.merge,
            reset_numbers: self.reset_numbers,
            keep_numbers,
            unlisted_services: options.unlisted_services,
            pids: options.scan_pids,
            lists,
            web: Vec::new(),
            encodings,
            providers,
        }
    }
}

/// All satellites that are marked for it at one of the tuners.
pub fn marked(satellites: &[Source], tuners: &Tuners) -> Vec<Target> {
    let is_marked = |source: &&Source| {
        let mut setups = tuners.list.iter().filter_map(|tuner| tuner.config.satellites.get(&source.position));
        setups.any(|setup| setup.in_scan != 0)
    };
    satellites.iter().filter(is_marked).map(|source| Target { source: source.clone(), only: None }).collect()
}

/// Both units are in use.
fn kilohertz(frequency: u32) -> u32 {
    if frequency > 1_000_000 { frequency / 1000 } else { frequency }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nn_dvb::tuners::{SatelliteSetup, Tuner};
    use nn_dvb::{FrontendConfig, TunerId};

    #[test]
    fn the_file_of_the_old_program() {
        let text = include_bytes!("../../../tests/data/files/scan.conf");
        let settings = Settings::read(KeyValues::parse(text));
        assert_eq!((settings.satellite.as_str(), settings.satellite_tuning.fec), ("Testsat 19.2E", 5));
        assert_eq!(settings.satellite_tuning.stream, None);
        let values = settings.values();
        let value = |name| values.iter().find(|(key, _)| *key == name).unwrap().1.as_str();
        assert_eq!([value("sat_TP_fec"), value("sat_TP_plc"), value("sat_TP_plm")], ["5", "0", "0"]);
    }

    #[test]
    fn defaults() {
        let settings = Settings::default();
        assert_eq!((settings.merge, settings.wanted), (Merge::Update, Wanted::default()));
        assert!(settings.network && !settings.network_by_hand && !settings.logical_numbers && settings.logical_hd);
        assert_eq!((settings.cable.as_str(), settings.cable_tuning.frequency), ("none", 369_000));
        assert_eq!((settings.terrestrial_tuning.bandwidth, settings.terrestrial_tuning.second), (3, false));
    }

    #[test]
    fn saved_and_read_again() {
        let path = std::env::temp_dir().join(format!("nn-scan-settings-{}", std::process::id()));
        std::fs::write(&path, "fast_op=3\nsat_TP_pilot=1\nscan_bat=1\nother=x\nbouquetMode=1\n").unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert_eq!(settings.merge, Merge::Replace);
        settings.wanted = Wanted { tv: false, radio: true, data: true, free_only: true };
        settings.merge = Merge::Satellite;
        settings.satellite_tuning.system = System::Dvbs2;
        settings.satellite_tuning.circular = true;
        settings.satellite_tuning.stream = Some(InputStream { id: 5, scrambling_code: 8, mode: 1 });
        settings.terrestrial_tuning.second = true;
        settings.save(&path).unwrap();
        let read = Settings::load(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read, settings);
        let wanted = [
            "fast_op=3",
            "other=x",
            "sat_TP_pilot=1",
            "scan_bat=1",
            "scanType=192",
            "sat_TP_delsys=4096",
            "sat_TP_pol=2",
            "terrestrial_TP_freq=369000000",
        ];
        for line in wanted {
            assert!(text.lines().any(|other| other == line), "{line} in {text}");
        }
    }

    #[test]
    fn what_to_scan() {
        let source = |kind, name: &str, position, network| Source {
            kind,
            name: name.into(),
            position,
            network,
            transponders: Vec::new(),
        };
        let sources = [source(Kind::Satellite, "East", 192, 0), source(Kind::Satellite, "West", -300, 0)];
        let mut settings = Settings::default();
        assert_eq!(settings.target(Kind::Satellite, &sources, false), None);
        settings.choose(&sources[1]);
        settings.choose(&source(Kind::Cable, "Net", 0xf01, 7));
        settings.network_by_hand = true;
        settings.network = false;
        let target = settings.target(Kind::Satellite, &sources, true).unwrap();
        assert_eq!((target.source.position, target.only.is_some()), (-300, true));
        let request = |targets| {
            let (names, encodings) = (ProviderNames::default(), Encodings::default());
            settings.request(targets, &Options::default(), false, PathBuf::new(), encodings, names)
        };
        assert_eq!((request(vec![target]).network, request(vec![]).network), (true, false));
        assert_eq!((request(vec![]).cable_network, request(vec![]).logical_numbers), (Some(7), None));

        let setup = |in_scan| SatelliteSetup { in_scan, configured: true, ..Default::default() };
        let config = FrontendConfig { satellites: [(192, setup(1)), (-300, setup(0))].into(), ..Default::default() };
        let tuner = Tuner { id: TunerId::default(), deliveries: Default::default(), config };
        let tuners = Tuners { list: vec![tuner], one_channel_each: false };
        let names: Vec<String> = marked(&sources, &tuners).into_iter().map(|target| target.source.name).collect();
        assert_eq!(names, ["East"]);
    }
}
