//! The services of the transponder that is on may change without any scan.

use crate::names::ProviderNames;
use crate::read::{Namer, Reader};
use crate::tuner::Open;
use nn_dvb::edit::Services;
use nn_dvb::psi::Filter;
use nn_dvb::si::Family;
use nn_dvb::sources::Kind;
use nn_dvb::text::Encodings;
use nn_dvb::{Cancel, ChannelId, Lists, Options, Result, TransponderId};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

/// Says when to look. Times are counted from any beginning.
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    read: HashMap<TransponderId, Duration>,
}

impl Schedule {
    /// First the zap has to be over.
    const AFTER_ZAP: Duration = Duration::from_secs(3);
    const AGAIN: Duration = Duration::from_secs(3600);

    /// How long until this transponder is to be read, asked after a zap. Not during a scan or a recording.
    pub fn due(&self, transponder: TransponderId, now: Duration) -> Option<Duration> {
        let read = self.read.get(&transponder);
        read.is_none_or(|&read| now.saturating_sub(read) >= Self::AGAIN).then_some(Self::AFTER_ZAP)
    }

    /// After it was read.
    pub fn done(&mut self, transponder: TransponderId, now: Duration) {
        self.read.insert(transponder, now);
    }
}

/// Reads the services of a transponder that is tuned, and stores what has changed. True means that the lists are
/// to be loaded again. Blocks for some seconds; to be cancelled at a zap.
pub fn check(
    dir: &Path,
    lists: &Lists,
    transponder: TransponderId,
    source: &mut dyn Open,
    encodings: &Encodings,
    options: &Options,
    cancel: &Cancel,
) -> Result<bool> {
    let Some(known) = lists.transponders.get(&transponder) else { return Ok(false) };
    let (stream, network) = ((transponder.0 >> 16) as u16, transponder.0 as u16);
    let sdt = source.open(&Filter { extension: Some(stream), ..Filter::sdt() })?;
    // the PAT is of use for new channels, whatever the settings are
    let mut reader = Reader { source, cancel, encodings, unlisted: options.unlisted_services, pids: true };
    let (streams, pat) = reader.services(sdt, known.tuning.kind() == Kind::Cable, network)?;
    let Some(services) = streams.into_iter().find(|s| (s.stream, s.network) == (stream, network)) else {
        return Ok(false);
    };
    let providers = ProviderNames::default();
    let mut namer = Namer::new(&providers);
    let mut found = Vec::new();
    for listed in &services.list {
        let kind = listed.service.about.as_ref().map_or(1, |about| about.kind);
        if Family::of(kind) == Family::Data {
            continue;
        }
        let (_, mut service) = namer.name(listed, stream, network);
        let id = ChannelId::new(service.service, network, stream, known.position, transponder.freq_id());
        let same = lists.channel(id).is_some_and(|channel| channel.present && channel.name == service.name);
        if !same {
            reader.look_closer(&mut service, &pat, false)?;
        }
        found.push(service);
    }
    let mut stored = Services::load(dir)?;
    if cancel.is_cancelled() || !stored.follow(transponder, &found) {
        return Ok(false);
    }
    stored.save(dir)?;
    Ok(true)
}

#[cfg(test)]
mod tests;
