//! Reads the tables of the transponder that is tuned.

use crate::names::{ProviderNames, tidy};
use crate::tuner::{Open, Sections};
use nn_dvb::edit::{Found, Pids};
use nn_dvb::psi::{Filter, PAT_TIMEOUT, PMT_TIMEOUT, Pat, Pmt, VideoCodec};
use nn_dvb::si::{Family, Nit, Sdt, Service, ServiceName};
use nn_dvb::text::Encodings;
use nn_dvb::{Cancel, Error, Result};
use std::collections::BTreeMap;
use std::time::Duration;

/// How long to wait for a section; the standard asks for one in 2 and in 10 seconds.
const SDT_WAIT: Duration = Duration::from_secs(10);
const NIT_WAIT: Duration = Duration::from_secs(10);
/// Then the sections that are still missing will not come either.
const REPEATS: u32 = 5;
const NO_PCR: u16 = 0x1fff;

/// What is said about a service, and by whom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub service: Service,
    /// Only the PAT has it.
    pub unlisted: bool,
}

/// The services of one transport stream. A cable frequency may have more than one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Services {
    pub stream: u16,
    pub network: u16,
    pub list: Vec<Listed>,
}

/// Which sections of tables were seen, each table by a key.
struct Sorter<K, T>(BTreeMap<K, (u8, Seen<T>)>);

/// By number: how often it came, and what it was at first.
type Seen<T> = BTreeMap<u8, (u32, T)>;

impl<K: Ord + Copy, T> Sorter<K, T> {
    /// Whether a section came so often that there is no use in waiting.
    fn add(&mut self, key: K, number: u8, last: u8, section: T) -> bool {
        let (end, seen) = self.0.entry(key).or_insert_with(|| (last, BTreeMap::new()));
        *end = last;
        let (count, _) = seen.entry(number).and_modify(|(count, _)| *count += 1).or_insert((1, section));
        *count >= REPEATS
    }

    fn is_complete(&self, key: K) -> bool {
        self.0.get(&key).is_some_and(|(last, seen)| (0..=*last).all(|number| seen.contains_key(&number)))
    }

    fn finish(self) -> impl Iterator<Item = (K, Vec<T>)> {
        self.0.into_iter().map(|(key, (_, seen))| (key, seen.into_values().map(|(_, section)| section).collect()))
    }
}

pub struct Reader<'a, S: Open + ?Sized> {
    pub source: &'a mut S,
    pub cancel: &'a Cancel,
    pub encodings: &'a Encodings,
    /// Services count that only the PAT has.
    pub unlisted: bool,
    pub pids: bool,
}

impl<S: Open + ?Sized> Reader<'_, S> {
    /// The services of a transponder, whose SDT is opened already. `network` is the one that is assumed without one.
    pub fn services(
        &mut self,
        mut sdt: Box<dyn Sections>,
        cable: bool,
        network: u16,
    ) -> Result<(Vec<Services>, Vec<Pat>)> {
        let streams = self.sdt(&mut *sdt, cable);
        drop(sdt);
        let mut streams = match streams {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) if !self.unlisted => return Err(e),
            result => result.unwrap_or_default(),
        };
        let mut pat = Vec::new();
        // comes ten times a second
        if self.unlisted || self.pids {
            let mut sections = self.source.open(&Filter::table(0, 0))?;
            pat = self.pat(&mut *sections)?;
        }
        if self.unlisted {
            self.add_unlisted(&mut streams, &pat, network)?;
        }
        if streams.is_empty() { Err(Error::NotFound("SDT")) } else { Ok((streams, pat)) }
    }

    fn sdt(&mut self, sections: &mut dyn Sections, cable: bool) -> Result<Vec<Services>> {
        let mut tables = Sorter(BTreeMap::new());
        let mut first = None;
        while let Some(data) = sections.next(SDT_WAIT, self.cancel)? {
            let Ok(sdt) = Sdt::parse(data, self.encodings) else { continue };
            let key = (sdt.stream, sdt.network);
            let (number, last) = (sdt.section, sdt.last_section);
            let again = first == Some(key) && tables.is_complete(key);
            let stuck = tables.add(key, number, last, sdt);
            let first = *first.get_or_insert(key);
            // some cable networks send the tables of several streams on one frequency, in turn: wait until the
            // first one comes again
            let round = cable && last == 0 && !again;
            if stuck || tables.is_complete(first) && !round {
                break;
            }
        }
        if !first.is_some_and(|key| tables.is_complete(key)) && !tables.0.values().any(|(_, seen)| is_stuck(seen)) {
            return Err(Error::Timeout("SDT"));
        }
        let list = |sections: Vec<Sdt>| {
            let services = sections.into_iter().flat_map(|sdt| sdt.services);
            // one without a name is no channel, or not a finished one
            let named = services.filter(|service| service.about.is_some());
            named.map(|service| Listed { service, unlisted: false }).collect()
        };
        let services = |((stream, network), sections)| Services { stream, network, list: list(sections) };
        Ok(tables.finish().map(services).collect())
    }

    fn pat(&mut self, sections: &mut dyn Sections) -> Result<Vec<Pat>> {
        let mut tables = Sorter(BTreeMap::new());
        while let Some(data) = sections.next(PAT_TIMEOUT, self.cancel)? {
            let Ok(pat) = Pat::parse(data) else { continue };
            let key = pat.stream_id;
            if tables.add(key, pat.section, pat.last_section, pat) || tables.is_complete(key) {
                break;
            }
        }
        Ok(tables.finish().flat_map(|(_, sections)| sections).collect())
    }

    /// Adds what is in the PAT alone, if it really sends something.
    fn add_unlisted(&mut self, streams: &mut Vec<Services>, pat: &[Pat], network: u16) -> Result<()> {
        let Some(stream) = pat.first().map(|pat| pat.stream_id) else { return Ok(()) };
        let new = streams.is_empty() && stream > 1;
        if new {
            streams.push(Services { stream, network, list: Vec::new() });
        }
        let Some(at) = streams.iter().position(|services| services.stream == stream) else { return Ok(()) };
        for &(id, pid) in pat.iter().flat_map(|pat| &pat.programs) {
            let known = streams[at].list.iter().any(|listed| listed.service.id == id);
            if known || pid == 0 || self.pmt(id, pid)?.is_none_or(|pmt| pmt.pcr == NO_PCR) {
                continue;
            }
            streams[at].list.push(Listed { service: Service { id, scrambled: true, about: None }, unlisted: true });
        }
        streams.retain(|services| !new || !services.list.is_empty());
        Ok(())
    }

    fn pmt(&mut self, service: u16, pid: u16) -> Result<Option<Pmt>> {
        let filter = Filter { extension: Some(service), ..Filter::table(pid, 2) };
        let mut sections = self.source.open(&filter)?;
        let data = sections.next(PMT_TIMEOUT, self.cancel)?;
        Ok(data.and_then(|data| Pmt::parse(data).ok()))
    }

    /// Asks the PMT, which knows better than the SDT whether a service is scrambled.
    pub fn look_closer(&mut self, found: &mut Found, pat: &[Pat], pids: bool) -> Result<()> {
        let programs = pat.iter().flat_map(|pat| &pat.programs);
        let Some(&(_, pid)) = programs.into_iter().find(|&&(id, _)| id == found.service) else { return Ok(()) };
        let Some(pmt) = self.pmt(found.service, pid)? else { return Ok(()) };
        found.scrambled = pmt.is_scrambled();
        if pids {
            let (video, format) = match pmt.video {
                Some((pid, VideoCodec::Mpeg2)) => (pid, 0),
                Some((pid, VideoCodec::H264)) => (pid, 1),
                Some((pid, VideoCodec::Hevc)) => (pid, 6),
                None => (0, 0),
            };
            found.pids = Some(Pids {
                video,
                audio: pmt.audio.first().map_or(0, |audio| audio.pid),
                pcr: pmt.pcr,
                pmt: pid,
                teletext: pmt.teletext.unwrap_or(0),
                format,
            });
        }
        Ok(())
    }

    /// The whole network table, or what came of it.
    pub fn nit(&mut self, sections: &mut dyn Sections) -> Result<Vec<Nit>> {
        let mut tables = Sorter(BTreeMap::new());
        while let Some(data) = sections.next(NIT_WAIT, self.cancel)? {
            let Ok(nit) = Nit::parse(data) else { continue };
            let key = nit.network;
            if tables.add(key, nit.section, nit.last_section, nit) || tables.is_complete(key) {
                break;
            }
        }
        Ok(tables.finish().flat_map(|(_, sections)| sections).collect())
    }
}

fn is_stuck<T>(seen: &Seen<T>) -> bool {
    seen.values().any(|(count, _)| *count >= REPEATS)
}

/// Gives services the names they are stored with.
#[derive(Debug)]
pub struct Namer<'a> {
    pub providers: &'a ProviderNames,
    /// The last provider on this transponder: some name it once for all.
    last: Option<String>,
}

impl<'a> Namer<'a> {
    pub fn new(providers: &'a ProviderNames) -> Self {
        Self { providers, last: None }
    }

    /// The family counts, the type is stored. Provider and channel.
    pub fn name(&mut self, listed: &Listed, stream: u16, network: u16) -> (String, Found) {
        let Service { id, scrambled, about } = &listed.service;
        let about = about.clone().unwrap_or(ServiceName { kind: 1, ..Default::default() });
        let mut name = tidy(&about.name);
        if name.is_empty() || name == "." {
            let word = if listed.unlisted { "UNK" } else { "unknown" };
            name = format!("{word} (0x{stream:04X}_0x{id:04X})");
        }
        let provider = match tidy(&about.provider) {
            empty if empty.is_empty() => self.last.clone().unwrap_or_else(|| "Unknown Provider".into()),
            provider => self.last.insert(self.providers.replace(provider, stream, network)).clone(),
        };
        // radio with a better codec is radio
        let kind = if Family::of(about.kind) == Family::Radio { 2 } else { about.kind };
        (provider, Found { service: *id, name, kind, scrambled: *scrambled, pids: None })
    }
}
