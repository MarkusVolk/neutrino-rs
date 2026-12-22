//! The tables that say what a network sends: NIT and SDT (EN 300 468).

use crate::lists::{Cable, FEC_AUTO, INVERSION_AUTO, QAM_AUTO, Satellite, System, Terrestrial, Tuning};
use crate::psi::{Filter, descriptors, section, sized};
use crate::sources::{code_rate, whole_mhz};
use crate::text::{self, Encodings, Hint};
use crate::{Error, Result};

const NIT_ACTUAL: u8 = 0x40;
const NIT_OTHER: u8 = 0x41;
const SDT_ACTUAL: u8 = 0x42;
const SDT_OTHER: u8 = 0x46;

/// The logical channel numbers are private to those who follow the EACEM.
const EACEM: u32 = 0x28;

impl Filter {
    /// The table of the network that is received, or that of one network, wherever it comes from.
    pub fn nit(network: Option<u16>) -> Self {
        let mask = if network.is_some() { 0xfe } else { 0xff };
        Self { mask, extension: network, ..Self::table(0x10, NIT_ACTUAL) }
    }

    /// The services of the transponder that is received.
    pub fn sdt() -> Self {
        Self::table(0x11, SDT_ACTUAL)
    }
}

/// One section of the network information table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nit {
    pub network: u16,
    /// The network that is received.
    pub actual: bool,
    pub version: u8,
    pub section: u8,
    pub last_section: u8,
    pub name: Option<String>,
    pub streams: Vec<NetworkStream>,
}

/// A transponder as a network describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkStream {
    pub stream: u16,
    pub network: u16,
    /// With the orbital position for a satellite. Terrestrial ones may use several frequencies.
    pub tunings: Vec<(Option<i16>, Tuning)>,
    /// Service and type.
    pub services: Vec<(u16, u8)>,
    /// Service and logical channel number, only visible ones; then those for receivers of HD.
    pub numbers: Vec<(u16, u16)>,
    pub hd_numbers: Vec<(u16, u16)>,
}

impl Nit {
    pub fn parse(data: &[u8]) -> Result<Self> {
        const BAD: Error = Error::Malformed("NIT");
        let section = section(data).filter(|s| matches!(s[0], NIT_ACTUAL | NIT_OTHER) && s.len() >= 16).ok_or(BAD)?;
        let (common, streams) = sized(&section[8..section.len() - 4]).ok_or(BAD)?;
        let (mut streams, _) = sized(streams).ok_or(BAD)?;
        let mut nit = Self {
            network: word(section, 3),
            actual: section[0] == NIT_ACTUAL,
            version: section[5] >> 1 & 0x1f,
            section: section[6],
            last_section: section[7],
            ..Self::default()
        };
        // who defined the private descriptors is said once for all that follow
        let mut private = 0;
        for (tag, content) in descriptors(common) {
            match tag {
                0x40 => nit.name = Some(text::decode(content, Hint::default())).filter(|name| !name.is_empty()),
                0x5f => private = specifier(content),
                _ => {}
            }
        }
        while streams.len() >= 6 {
            let (info, next) = sized(&streams[4..]).ok_or(BAD)?;
            let mut stream =
                NetworkStream { stream: word(streams, 0), network: word(streams, 2), ..Default::default() };
            for (tag, content) in descriptors(info) {
                if tag == 0x5f {
                    private = specifier(content);
                }
                stream.descriptor(tag, content, private == EACEM);
            }
            nit.streams.push(stream);
            streams = next;
        }
        Ok(nit)
    }
}

impl NetworkStream {
    fn descriptor(&mut self, tag: u8, content: &[u8], numbered: bool) {
        match tag {
            0x41 => {
                let (services, _) = content.as_chunks::<3>();
                self.services.extend(services.iter().map(|&[a, b, kind]| (u16::from_be_bytes([a, b]), kind)));
            }
            0x43 => self.tunings.extend(satellite(content)),
            0x44 => self.tunings.extend(cable(content).map(|tuning| (None, tuning))),
            0x5a => self.tunings.extend(terrestrial(content).map(|tuning| (None, tuning))),
            0x7f if content.first() == Some(&4) => {
                self.tunings.extend(second_terrestrial(&content[1..]).into_iter().map(|tuning| (None, tuning)));
            }
            0x83 if numbered => self.numbers.extend(numbers(content)),
            0x88 if numbered => self.hd_numbers.extend(numbers(content)),
            _ => {}
        }
    }
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

fn specifier(content: &[u8]) -> u32 {
    content.first_chunk().map_or(0, |bytes| u32::from_be_bytes(*bytes))
}

fn numbers(content: &[u8]) -> impl Iterator<Item = (u16, u16)> {
    let (entries, _) = content.as_chunks::<4>();
    let entry = |&[a, b, high, low]: &[u8; 4]| {
        let number = u16::from_be_bytes([high & 3, low]);
        (high & 0x80 != 0 && number != 0).then_some((u16::from_be_bytes([a, b]), number))
    };
    entries.iter().filter_map(entry)
}

/// Digits, two in a byte.
fn bcd(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |n, &b| n * 100 + u32::from(b >> 4) * 10 + u32::from(b & 0xf))
}

/// The symbol rate and, in the last four bits, the code rate.
fn rates(&[a, b, c, d]: &[u8; 4]) -> (u32, u32) {
    (bcd(&[a, b, c, d & 0xf0]) * 10, u32::from(d & 0xf))
}

fn satellite(content: &[u8]) -> Option<(Option<i16>, Tuning)> {
    let &[a, b, c, d, high, low, flags, ref symbols @ ..] = content.first_chunk::<11>()?;
    let degrees = bcd(&[high, low]) as i16;
    // counted eastwards once around, by some
    let position = match flags & 0x80 != 0 {
        _ if degrees > 1800 => degrees - 3600,
        true => degrees,
        false => -degrees,
    };
    let (symbol_rate, fec) = rates(symbols);
    // some forget the bit for DVB-S2, but 8PSK is only there
    let second = flags & 4 != 0 || flags & 3 == 2;
    let satellite = Satellite {
        system: if second { System::Dvbs2 } else { System::Dvbs },
        frequency: whole_mhz(bcd(&[a, b, c, d]) * 10),
        symbol_rate,
        vertical: flags & 0x20 != 0,
        circular: flags & 0x40 != 0,
        modulation: [QAM_AUTO, 0, 9, 1][usize::from(flags & 3)],
        fec: code_rate(fec, second),
        inversion: INVERSION_AUTO,
        stream: None,
    };
    Some((Some(position), Tuning::Satellite(satellite)))
}

fn cable(content: &[u8]) -> Option<Tuning> {
    let &[a, b, c, d, _, _, modulation, ref symbols @ ..] = content.first_chunk::<11>()?;
    let (symbol_rate, fec) = rates(symbols);
    Some(Tuning::Cable(Cable {
        frequency: bcd(&[a, b, c, d]) / 10,
        symbol_rate,
        modulation: if (1..=5).contains(&modulation) { modulation.into() } else { QAM_AUTO },
        fec: code_rate(fec, false),
        inversion: INVERSION_AUTO,
    }))
}

/// Codes of linux/dvb/frontend.h for what both terrestrial descriptors call the same.
const BANDWIDTHS: [u32; 4] = [0, 1, 2, 4];
const TRANSMISSIONS: [u32; 6] = [0, 1, 3, 4, 5, 6];
const BANDWIDTH_AUTO: u32 = 3;
const GUARD_AUTO: u32 = 4;
const HIERARCHY_AUTO: u32 = 4;
const TRANSMISSION_AUTO: u32 = 2;

fn code(table: &[u32], index: u8, auto: u32) -> u32 {
    table.get(usize::from(index)).copied().unwrap_or(auto)
}

fn terrestrial(content: &[u8]) -> Option<Tuning> {
    let &[a, b, c, d, bandwidth, first, second] = content.first_chunk::<7>()?;
    // counted from 1/2, unlike elsewhere
    let fec = |sent| code(&[1, 2, 3, 5, 7], sent, FEC_AUTO);
    Some(Tuning::Terrestrial(Terrestrial {
        second: false,
        frequency: hertz([a, b, c, d]) / 1000,
        bandwidth: code(&BANDWIDTHS, bandwidth >> 5, BANDWIDTH_AUTO),
        modulation: code(&[0, 1, 3], first >> 6, QAM_AUTO),
        transmission: code(&TRANSMISSIONS[..3], second >> 1 & 3, TRANSMISSION_AUTO),
        fec_high: fec(first & 7),
        fec_low: fec(second >> 5),
        guard: u32::from(second >> 3 & 3),
        // the third bit is about interleaving
        hierarchy: u32::from(first >> 3 & 3),
        inversion: INVERSION_AUTO,
        stream: 0,
    }))
}

fn hertz(sent: [u8; 4]) -> u32 {
    u32::from_be_bytes(sent).saturating_mul(10)
}

/// One for each frequency of its cells. Without cells, the sender leaves the frequency out.
fn second_terrestrial(content: &[u8]) -> Vec<Tuning> {
    let &[stream, _, _, ref more @ ..] = content else { return Vec::new() };
    let &[first, second, ref cells @ ..] = more else { return Vec::new() };
    let tuning = |frequency| {
        Tuning::Terrestrial(Terrestrial {
            second: true,
            frequency: frequency / 1000,
            bandwidth: code(&BANDWIDTHS, first >> 2 & 0xf, BANDWIDTH_AUTO),
            modulation: QAM_AUTO,
            transmission: code(&TRANSMISSIONS, second >> 2 & 7, TRANSMISSION_AUTO),
            fec_high: FEC_AUTO,
            fec_low: FEC_AUTO,
            guard: code(&[0, 1, 2, 3, 5, 6, 7], second >> 5, GUARD_AUTO),
            hierarchy: HIERARCHY_AUTO,
            inversion: INVERSION_AUTO,
            stream: stream.into(),
        })
    };
    let (several, mut cells) = (second & 1 != 0, cells);
    let mut tunings = Vec::new();
    // the number of the cell, its frequencies, and transposers with theirs
    while let [_, _, rest @ ..] = cells {
        let length = match rest {
            [length, ..] if several => usize::from(*length),
            _ => 4,
        };
        let rest = rest.get(usize::from(several)..).unwrap_or_default();
        let Some((centres, rest)) = rest.split_at_checked(length) else { break };
        tunings.extend(centres.as_chunks::<4>().0.iter().map(|&sent| tuning(hertz(sent))));
        let [transposers, rest @ ..] = rest else { break };
        let Some(rest) = rest.get(usize::from(*transposers)..) else { break };
        cells = rest;
    }
    tunings
}

/// One section of the service description table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sdt {
    pub stream: u16,
    pub network: u16,
    /// Of the transponder that is received.
    pub actual: bool,
    pub version: u8,
    pub section: u8,
    pub last_section: u8,
    pub services: Vec<Service>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Service {
    pub id: u16,
    pub scrambled: bool,
    /// None if the table has the service without saying what it is.
    pub about: Option<ServiceName>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceName {
    pub kind: u8,
    pub provider: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Tv,
    Radio,
    Data,
}

impl Family {
    /// Of a service type. Beside the standard ones there are some in use that senders made up.
    pub fn of(kind: u8) -> Self {
        match kind {
            0x01 | 0x11 | 0x16 | 0x19 | 0x1f | 0x82 | 0x86 | 0x87 | 0x9a | 0xc3 | 0xc5 | 0xc6 | 0xd3 => Self::Tv,
            0x02 | 0x0a => Self::Radio,
            _ => Self::Data,
        }
    }
}

impl Sdt {
    pub fn parse(data: &[u8], encodings: &Encodings) -> Result<Self> {
        const BAD: Error = Error::Malformed("SDT");
        let section = section(data).filter(|s| matches!(s[0], SDT_ACTUAL | SDT_OTHER) && s.len() >= 15).ok_or(BAD)?;
        let (stream, network) = (word(section, 3), word(section, 8));
        let hint = encodings.hint(stream, network, "");
        let mut entries = &section[11..section.len() - 4];
        let mut services = Vec::new();
        while entries.len() >= 5 {
            let (info, next) = sized(&entries[3..]).ok_or(BAD)?;
            services.push(Service {
                id: word(entries, 0),
                scrambled: entries[3] & 0x10 != 0,
                about: descriptors(info)
                    .find_map(|(tag, content)| (tag == 0x48).then(|| ServiceName::parse(content, hint)).flatten()),
            });
            entries = next;
        }
        let (version, actual) = (section[5] >> 1 & 0x1f, section[0] == SDT_ACTUAL);
        Ok(Self { stream, network, actual, version, section: section[6], last_section: section[7], services })
    }
}

impl ServiceName {
    fn parse(content: &[u8], hint: Hint) -> Option<Self> {
        let [kind, length, rest @ ..] = content else { return None };
        let (provider, rest) = rest.split_at_checked(usize::from(*length))?;
        let [length, rest @ ..] = rest else { return None };
        // a name that was cut is better than none
        let name = rest.get(..usize::from(*length)).unwrap_or(rest);
        Some(Self { kind: *kind, provider: text::decode(provider, hint), name: text::decode(name, hint) })
    }
}

#[cfg(test)]
mod tests;
