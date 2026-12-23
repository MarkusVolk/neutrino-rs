//! Where the signal and the sections come from.

use nn_dvb::diseqc::Motor;
use nn_dvb::frontend::{Frontend, Signal};
use nn_dvb::lists::Transponder;
use nn_dvb::psi::{Demux, Filter, SectionReader};
use nn_dvb::sources::Kind;
use nn_dvb::tuners::{Delivery, Mode, Tuners};
use nn_dvb::zap::random_pause;
use nn_dvb::{Cancel, Error, Options, Result, TunerId};
use std::time::{Duration, Instant};

/// Sections that pass one filter. Those that come while nobody asks must wait here, a few at least.
pub trait Sections {
    /// The next valid one, or None if none comes for so long.
    fn next(&mut self, wait: Duration, cancel: &Cancel) -> Result<Option<&[u8]>>;
}

pub trait Open {
    fn open(&mut self, filter: &Filter) -> Result<Box<dyn Sections>>;
}

impl Open for Demux {
    fn open(&mut self, filter: &Filter) -> Result<Box<dyn Sections>> {
        Ok(Box::new(DemuxSections::open(*self, filter)?))
    }
}

/// A filter of a demultiplexer of the box.
#[derive(Debug)]
pub struct DemuxSections(SectionReader);

impl DemuxSections {
    /// Enough for all of a table while another one is read.
    const BUFFER: usize = 128 * 1024;

    pub fn open(demux: Demux, filter: &Filter) -> Result<Self> {
        SectionReader::with_filter(demux, filter, Some(Self::BUFFER)).map(Self)
    }
}

impl Sections for DemuxSections {
    fn next(&mut self, wait: Duration, cancel: &Cancel) -> Result<Option<&[u8]>> {
        match self.0.next(Instant::now() + wait, cancel, "section") {
            Ok(section) => Ok(Some(section)),
            Err(Error::Timeout(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// The tuner a scan works with. `Open` reads from what is tuned.
pub trait Tuner: Open + Send {
    /// Takes one that receives this satellite or provider. False if there is none.
    fn select(&mut self, kind: Kind, position: i16) -> Result<bool>;
    /// Whether the selected one receives it.
    fn supports(&self, delivery: Delivery) -> bool;
    /// How long a motor will turn before the transponder can be received.
    fn time_to_turn(&self, transponder: &Transponder) -> Option<Duration>;
    /// Tunes and waits for the lock, as often as it makes sense.
    fn tune(&mut self, transponder: &Transponder, cancel: &Cancel) -> Result<()>;
    fn signal(&self) -> Signal;
    fn motor(&mut self, order: Motor) -> Result<()>;
    /// Where the dish of the selected one points. To be kept in frontend.conf.
    fn dish(&self) -> Option<(TunerId, i16)>;
}

/// The tuners of the box. Nobody else may use them meanwhile.
#[derive(Debug)]
pub struct BoxTuner {
    tuners: Tuners,
    lock_timeout: Duration,
    selected: Option<(TunerId, Frontend)>,
}

impl BoxTuner {
    pub fn new(tuners: Tuners, options: &Options) -> Self {
        Self { tuners, lock_timeout: options.lock_timeout, selected: None }
    }

    fn selected(&mut self) -> Result<(TunerId, &mut Frontend)> {
        self.selected.as_mut().map(|(id, frontend)| (*id, frontend)).ok_or(Error::NotFound("tuner"))
    }
}

/// The first that is on and receives it. A satellite needs one that can choose polarisation and band itself.
fn choose(tuners: &Tuners, kind: Kind, position: i16) -> Option<TunerId> {
    let deliveries: &[Delivery] = match kind {
        Kind::Satellite => &[Delivery::Dvbs, Delivery::Dvbs2],
        Kind::Cable => &[Delivery::Cable],
        Kind::Terrestrial => &[Delivery::Terrestrial, Delivery::Terrestrial2],
    };
    let fits = |tuner: &&nn_dvb::tuners::Tuner| {
        tuner.config.mode != Mode::Unused
            && !(kind == Kind::Satellite && tuner.config.mode.is_linked())
            && deliveries.iter().any(|&delivery| tuner.can_receive(delivery, position))
    };
    tuners.list.iter().find(fits).map(|tuner| tuner.id)
}

impl Open for BoxTuner {
    fn open(&mut self, filter: &Filter) -> Result<Box<dyn Sections>> {
        let (id, _) = self.selected()?;
        Demux { adapter: id.adapter, number: id.demux() }.open(filter)
    }
}

impl Tuner for BoxTuner {
    fn select(&mut self, kind: Kind, position: i16) -> Result<bool> {
        let Some(id) = choose(&self.tuners, kind, position) else { return Ok(false) };
        if self.selected.as_ref().is_some_and(|(selected, _)| *selected == id) {
            return Ok(true);
        }
        // the dish stays where the last one has turned it
        if let Some((id, frontend)) = self.selected.take()
            && let Some(tuner) = self.tuners.get_mut(id)
        {
            tuner.config.rotor_position = frontend.rotor_position();
        }
        let config = self.tuners.get(id).ok_or(Error::NotFound("tuner"))?.config.clone();
        self.selected = Some((id, Frontend::open(id.adapter, id.number, config)?));
        Ok(true)
    }

    fn supports(&self, delivery: Delivery) -> bool {
        let tuner = self.selected.as_ref().and_then(|(id, _)| self.tuners.get(*id));
        tuner.is_some_and(|tuner| tuner.deliveries.contains(delivery))
    }

    fn time_to_turn(&self, transponder: &Transponder) -> Option<Duration> {
        let (_, frontend) = self.selected.as_ref()?;
        let satellite = transponder.tuning.kind() == Kind::Satellite;
        satellite.then(|| frontend.time_to_turn(transponder.position)).flatten()
    }

    fn tune(&mut self, transponder: &Transponder, cancel: &Cancel) -> Result<()> {
        let timeout = self.lock_timeout;
        let (_, frontend) = self.selected()?;
        let mut left = if frontend.shares_cable() { 2 } else { 0 };
        loop {
            match frontend.tune(transponder, timeout, cancel) {
                Err(Error::Timeout(_)) if left > 0 => left -= 1,
                result => return result,
            }
            // so that two who disturb each other do not do so again
            if !cancel.sleep(random_pause()) {
                return Err(Error::Cancelled);
            }
        }
    }

    fn signal(&self) -> Signal {
        self.selected.as_ref().map(|(_, frontend)| frontend.signal()).unwrap_or_default()
    }

    fn motor(&mut self, order: Motor) -> Result<()> {
        self.selected()?.1.motor(order)
    }

    fn dish(&self) -> Option<(TunerId, i16)> {
        self.selected.as_ref().map(|(id, frontend)| (*id, frontend.rotor_position()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nn_dvb::FrontendConfig;
    use nn_dvb::tuners::{Deliveries, SatelliteSetup, Tuner};

    #[test]
    fn which_tuner_scans() {
        let setup = SatelliteSetup { configured: true, ..Default::default() };
        let tuner = |number, delivery, mode| Tuner {
            id: TunerId { adapter: 0, number },
            deliveries: Deliveries::from_iter([delivery]),
            config: FrontendConfig { mode, satellites: [(192, setup)].into(), ..Default::default() },
        };
        let list = vec![
            tuner(0, Delivery::Dvbs, Mode::Unused),
            tuner(1, Delivery::Dvbs2, Mode::Loop(2)),
            tuner(2, Delivery::Dvbs2, Mode::Master),
            tuner(3, Delivery::Cable, Mode::Own),
        ];
        let tuners = Tuners { list, one_channel_each: false };
        let number = |kind, position| choose(&tuners, kind, position).map(|id| id.number);
        assert_eq!((number(Kind::Satellite, 192), number(Kind::Satellite, 130)), (Some(2), None));
        assert_eq!((number(Kind::Cable, 0xf01), number(Kind::Terrestrial, 0xe11)), (Some(3), None));
    }
}
