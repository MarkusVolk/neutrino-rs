//! satellites.xml, cables.xml and terrestrial.xml: what is known to be sent where, before any scan.
//! Format: docs/contracts/files.md, section 2.4.

use crate::lists::{self, Cable, FEC_AUTO, FIRST_CABLE, FIRST_TERRESTRIAL, INVERSION_AUTO, InputStream, QAM_AUTO};
use crate::lists::{Satellite, System, Terrestrial, Transponder, Tuning, attribute_number, gold};
use crate::{Error, Result, TransponderId};
use roxmltree::Node;
use std::io::ErrorKind;
use std::path::Path;

/// The files, by what they hold; they may also lie elsewhere.
pub const SATELLITES: &str = "satellites.xml";
pub const CABLES: &str = "cables.xml";
pub const TERRESTRIAL: &str = "terrestrial.xml";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Satellite,
    Cable,
    Terrestrial,
}

impl Kind {
    /// The name of its element in the files.
    pub fn element(self) -> &'static str {
        match self {
            Self::Satellite => "sat",
            Self::Cable => "cable",
            Self::Terrestrial => "terrestrial",
        }
    }
}

impl Tuning {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Satellite(_) => Kind::Satellite,
            Self::Cable(_) => Kind::Cable,
            Self::Terrestrial(_) => Kind::Terrestrial,
        }
    }
}

/// A satellite, or a provider of cable or terrestrial television.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub kind: Kind,
    pub name: String,
    /// Orbital, or a number that stands for it, given in the order of the file.
    pub position: i16,
    /// The network of a cable provider, 0 if not stated: its network table is the only one to read.
    pub network: u16,
    /// Network and stream in their ids are only counted: a scan finds out the real ones.
    pub transponders: Vec<Transponder>,
}

/// Reads one of the files; a missing one is empty.
pub fn load(path: &Path, kind: Kind) -> Result<Vec<Source>> {
    let (dir, name) = (path.parent().unwrap_or(Path::new("")), path.file_name().unwrap_or_default());
    let file = match lists::read(dir, &name.to_string_lossy()) {
        Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => None,
        other => other?,
    };
    let Some(file) = file else { return Ok(Vec::new()) };
    let document = file.parse()?;
    let mut sources = Vec::new();
    for section in lists::children(document.root_element(), kind.element()) {
        let number = |name| attribute_number(section.attribute(name), 0);
        let count = sources.len() as i16;
        let position = match kind {
            Kind::Satellite => attribute_number(section.attribute("position"), 10) as i16,
            Kind::Cable => FIRST_CABLE + count,
            Kind::Terrestrial => FIRST_TERRESTRIAL + count,
        };
        let transponders = lists::children(section, "transponder").filter_map(|node| tuning(node, kind));
        let transponders = transponders.zip(0..).map(|(tuning, count)| Transponder {
            id: TransponderId::new(tuning.freq_id(), position, count, count),
            position,
            tuning,
        });
        sources.push(Source {
            kind,
            name: section.attribute("name").unwrap_or_default().to_owned(),
            position,
            network: if kind == Kind::Cable { number("nid") as u16 } else { 0 },
            transponders: transponders.collect(),
        });
    }
    Ok(sources)
}

/// None for a system no tuner here receives.
fn tuning(node: Node, kind: Kind) -> Option<Tuning> {
    let given = |name| node.attribute(name).map(|value| attribute_number(Some(value), 0) as u32);
    let value = |name| given(name).unwrap_or(0);
    let frequency = given("frequency").or_else(|| given("centre_frequency")).unwrap_or(0);
    let system = given("system");
    Some(match kind {
        Kind::Satellite => {
            let system = match system {
                None | Some(0) => System::Dvbs,
                Some(1) => System::Dvbs2,
                _ => return None,
            };
            let stream = (system == System::Dvbs2 && value("is_id") != 0).then(|| InputStream {
                id: value("is_id"),
                scrambling_code: value("pls_code"),
                mode: gold(value("pls_mode")),
            });
            Tuning::Satellite(Satellite {
                system,
                frequency: whole_mhz(frequency),
                symbol_rate: value("symbol_rate"),
                vertical: value("polarization") & 1 != 0,
                circular: value("polarization") & 2 != 0,
                modulation: match value("modulation") {
                    1 => 0,
                    2 => 9,
                    4 => 10,
                    5 => 11,
                    _ => QAM_AUTO,
                },
                fec: code_rate(value("fec_inner"), system == System::Dvbs2),
                inversion: INVERSION_AUTO,
                stream,
            })
        }
        Kind::Cable if matches!(system, None | Some(0)) => Tuning::Cable(Cable {
            frequency: if frequency > 1_000_000 { frequency / 1000 } else { frequency },
            symbol_rate: value("symbol_rate"),
            modulation: value("modulation"),
            fec: value("fec_inner"),
            inversion: INVERSION_AUTO,
        }),
        Kind::Terrestrial if matches!(system, None | Some(0 | 1)) => Tuning::Terrestrial(Terrestrial {
            // a file that says nothing means the newer one
            second: system != Some(0),
            frequency: if frequency < 1_000_000 { frequency } else { frequency / 1000 },
            bandwidth: value("bandwidth"),
            modulation: value("constellation"),
            transmission: value("transmission_mode"),
            fec_high: value("code_rate_HP"),
            fec_low: value("code_rate_LP"),
            guard: value("guard_interval"),
            hierarchy: value("hierarchy"),
            inversion: INVERSION_AUTO,
            stream: value("plp_id"),
        }),
        _ => return None,
    })
}

/// Senders and lists differ by some kHz, and the ids go by MHz.
pub(crate) fn whole_mhz(frequency: u32) -> u32 {
    frequency.saturating_add(500) / 1000 * 1000
}

/// From the number in descriptors and satellites.xml to that of linux/dvb/frontend.h.
pub(crate) fn code_rate(sent: u32, second: bool) -> u32 {
    match (sent, second) {
        (1..=3, _) => sent,
        (4, _) => 5,
        (5, _) => 7,
        (6, true) => 8,
        (7, true) => 10,
        (8, true) => 4,
        (9, true) => 11,
        (10, false) => 6,
        (11, true) => 12,
        (15, false) => 0,
        _ => FEC_AUTO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, kind: Kind) -> Vec<Source> {
        load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/files").join(name), kind).unwrap()
    }

    #[test]
    fn satellites() {
        let [sat] = &read(SATELLITES, Kind::Satellite)[..] else { panic!("one satellite") };
        assert_eq!((sat.name.as_str(), sat.position, sat.network), ("Wöst", -8, 0));
        let tunings: Vec<&Satellite> = sat
            .transponders
            .iter()
            .map(|t| if let Tuning::Satellite(sat) = &t.tuning { sat } else { panic!("no satellite") })
            .collect();
        let first = Satellite {
            system: System::Dvbs2,
            frequency: 11_493_000,
            symbol_rate: 22_000_000,
            vertical: false,
            circular: false,
            modulation: 9,
            fec: 3,
            inversion: 2,
            stream: None,
        };
        let rest = Satellite { symbol_rate: 27_500_000, vertical: true, fec: 9, ..first.clone() };
        let second = Satellite { system: System::Dvbs, frequency: 12_000_000, modulation: QAM_AUTO, ..rest.clone() };
        let stream = Some(InputStream { id: 5, scrambling_code: 8, mode: 1 });
        let third = Satellite { frequency: 12_564_000, modulation: 0, stream, ..rest };
        assert_eq!(tunings, [&first, &second, &third]);
        assert_eq!(sat.transponders[2].id, TransponderId::new(12_564, -8, 2, 2));
    }

    #[test]
    fn cable_and_terrestrial() {
        let [cable] = &read(CABLES, Kind::Cable)[..] else { panic!("one provider") };
        assert_eq!((cable.name.as_str(), cable.position, cable.network), ("K", 0xf01, 0xf001));
        let ids: Vec<u16> = cable.transponders.iter().map(|t| t.id.freq_id()).collect();
        assert_eq!(ids, [3460, 3540]);

        let [antenna] = &read(TERRESTRIAL, Kind::Terrestrial)[..] else { panic!("one provider") };
        assert_eq!((antenna.name.as_str(), antenna.position), ("T", 0xe11));
        let seen: Vec<(bool, u32)> = antenna
            .transponders
            .iter()
            .map(|t| if let Tuning::Terrestrial(t) = &t.tuning { (t.second, t.frequency) } else { panic!() })
            .collect();
        assert_eq!(seen, [(true, 490_000), (false, 506_000)]);
    }

    #[test]
    fn missing_and_broken() {
        assert_eq!(load(Path::new("/nowhere/satellites.xml"), Kind::Satellite).unwrap(), []);
        let dir = lists::tests::Dir::new("sources", &[("cables.xml", "<cables><cable")]);
        assert!(matches!(load(&dir.0.join("cables.xml"), Kind::Cable), Err(Error::Xml { .. })));
    }
}
