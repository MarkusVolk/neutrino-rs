//! A sky for the tests: invented transponders and the tables they send.

use crate::tuner::{Open, Sections, Tuner};
use nn_dvb::diseqc::Motor;
use nn_dvb::frontend::Signal;
use nn_dvb::lists::{Transponder, Tuning};
use nn_dvb::psi::{Filter, seal};
use nn_dvb::sources::Kind;
use nn_dvb::tuners::Delivery;
use nn_dvb::{Cancel, Error, Result, TunerId};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

pub fn section(table: u8, head: [u8; 5], body: &[u8]) -> Vec<u8> {
    let length = (5 + body.len() + 4) as u16 | 0xf000;
    seal([&[table][..], &length.to_be_bytes(), &head, body].concat())
}

fn numbered(table: u8, id: u16, number: u8, last: u8, body: &[u8]) -> Vec<u8> {
    let [high, low] = id.to_be_bytes();
    section(table, [high, low, 0xc1, number, last], body)
}

pub fn descriptor(tag: u8, content: &[u8]) -> Vec<u8> {
    [&[tag, content.len() as u8], content].concat()
}

fn part(content: &[u8]) -> Vec<u8> {
    [&(content.len() as u16 | 0xf000).to_be_bytes(), content].concat()
}

/// Service, type, whether scrambled, provider, name.
pub type Entry<'a> = (u16, u8, bool, &'a str, &'a str);

pub fn sdt(stream: u16, network: u16, (number, last): (u8, u8), services: &[Entry]) -> Vec<u8> {
    let entry = |&(id, kind, scrambled, provider, name): &Entry| {
        let text = |text: &str| [&[text.len() as u8], text.as_bytes()].concat();
        let info = descriptor(0x48, &[vec![kind], text(provider), text(name)].concat());
        let length = info.len() as u16 | if scrambled { 0x9000 } else { 0x8000 };
        [&id.to_be_bytes()[..], &[0xfc], &length.to_be_bytes(), &info].concat()
    };
    let services: Vec<u8> = services.iter().flat_map(entry).collect();
    numbered(0x42, stream, number, last, &[&network.to_be_bytes()[..], &[0xff], &services].concat())
}

/// Stream, network and descriptors of each transponder.
pub fn nit(network: u16, name: &str, streams: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let entry = |(stream, network, info): &(u16, u16, Vec<u8>)| {
        [&stream.to_be_bytes()[..], &network.to_be_bytes(), &part(info)].concat()
    };
    let streams: Vec<u8> = streams.iter().flat_map(entry).collect();
    let name = descriptor(0x40, name.as_bytes());
    numbered(0x40, network, 0, 0, &[part(&name), part(&streams)].concat())
}

/// DVB-S, QPSK, 22 Msym/s, 5/6, at 19.2 or, if `far`, at 19.7 degrees east.
pub fn satellite(mhz: u16, vertical: bool, far: bool) -> Vec<u8> {
    let bcd = |n: u16| (n / 10 % 10 * 16 + n % 10) as u8;
    let polarisation = if vertical { 0x20 } else { 0 };
    let place = [0x01, if far { 0x97 } else { 0x92 }, 0x81 | polarisation];
    let frequency = [bcd(mhz / 10_000), bcd(mhz / 100), bcd(mhz % 100), 0];
    descriptor(0x43, &[&frequency[..], &place, &[0x02, 0x20, 0x00, 0x04]].concat())
}

pub fn pat(stream: u16, programs: &[(u16, u16)]) -> Vec<u8> {
    let entry = |&(service, pid): &(u16, u16)| [service.to_be_bytes(), (pid | 0xe000).to_be_bytes()].concat();
    numbered(0, stream, 0, 0, &programs.iter().flat_map(entry).collect::<Vec<u8>>())
}

pub fn pmt(service: u16, pcr: u16, scrambled: bool, streams: &[(u8, u16)]) -> Vec<u8> {
    let info = if scrambled { descriptor(9, &[1, 0, 0xe0, 0]) } else { Vec::new() };
    let entry = |&(kind, pid): &(u8, u16)| [&[kind][..], &(pid | 0xe000).to_be_bytes(), &[0xf0, 0]].concat();
    let streams: Vec<u8> = streams.iter().flat_map(entry).collect();
    numbered(2, service, 0, 0, &[(pcr | 0xe000).to_be_bytes().to_vec(), part(&info), streams].concat())
}

#[derive(Clone, Debug, Default)]
pub struct Sent {
    pub mhz: u16,
    pub vertical: bool,
    /// With their PID, in the order they come.
    pub sections: Vec<(u16, Vec<u8>)>,
}

#[derive(Clone, Debug, Default)]
pub struct Sky {
    /// What the motor was told.
    pub told: std::sync::Arc<std::sync::Mutex<Vec<Motor>>>,
    pub position: i16,
    /// Other satellites are received as well.
    pub everywhere: bool,
    pub sent: Vec<Sent>,
    pub tuned: Option<usize>,
    /// Every attempt to tune.
    pub attempts: std::sync::Arc<std::sync::Mutex<Vec<u16>>>,
    /// Tuning takes until somebody has had enough.
    pub stuck: bool,
    /// Only one filter at a time.
    pub narrow: bool,
    pub open: Option<std::sync::Weak<()>>,
}

struct Recorded {
    sections: Vec<Vec<u8>>,
    at: usize,
    _open: std::sync::Arc<()>,
}

impl Sections for Recorded {
    fn next(&mut self, _: Duration, cancel: &Cancel) -> Result<Option<&[u8]>> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        self.at += 1;
        // over and over, as a sender does it
        Ok(self.sections.get((self.at - 1) % self.sections.len().max(1)).map(Vec::as_slice))
    }
}

impl Open for Sky {
    fn open(&mut self, filter: &Filter) -> Result<Box<dyn Sections>> {
        if self.narrow && self.open.as_ref().is_some_and(|open| open.upgrade().is_some()) {
            return Err(Error::Unsupported("another filter"));
        }
        let sent = &self.sent[self.tuned.ok_or(Error::NotFound("signal"))?];
        let fits = |(pid, data): &&(u16, Vec<u8>)| {
            *pid == filter.pid
                && data[0] & filter.mask == filter.table & filter.mask
                && filter.extension.is_none_or(|extension| extension.to_be_bytes() == data[3..5])
        };
        let sections = sent.sections.iter().filter(fits).map(|(_, data)| data.clone()).collect();
        let open = std::sync::Arc::new(());
        self.open = Some(std::sync::Arc::downgrade(&open));
        Ok(Box::new(Recorded { sections, at: 0, _open: open }))
    }
}

impl Tuner for Sky {
    fn select(&mut self, _: Kind, position: i16) -> Result<bool> {
        Ok(self.everywhere || position == self.position)
    }

    fn supports(&self, delivery: Delivery) -> bool {
        delivery != Delivery::Dvbs2
    }

    fn time_to_turn(&self, _: &Transponder) -> Option<Duration> {
        self.tuned.is_none().then_some(Duration::from_secs(9))
    }

    fn tune(&mut self, transponder: &Transponder, cancel: &Cancel) -> Result<()> {
        let id = transponder.tuning.freq_id();
        self.attempts.lock().unwrap().push(id);
        if self.stuck {
            cancel.sleep(Duration::from_secs(60));
            return Err(Error::Cancelled);
        }
        let vertical = matches!(&transponder.tuning, Tuning::Satellite(satellite) if satellite.vertical);
        let found = self.sent.iter().position(|sent| sent.mhz.abs_diff(id) < 4 && sent.vertical == vertical);
        self.tuned = found;
        found.map(|_| ()).ok_or(Error::Timeout("lock"))
    }

    fn signal(&self) -> Signal {
        Signal { locked: self.tuned.is_some(), ..Default::default() }
    }

    fn motor(&mut self, order: Motor) -> Result<()> {
        self.told.lock().unwrap().push(order);
        Ok(())
    }

    fn dish(&self) -> Option<(TunerId, i16)> {
        Some((TunerId::default(), self.position))
    }
}

/// A directory with files that is gone at the end.
#[derive(Debug)]
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(files: &[(&str, &str)]) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("nn-scan-{}-{count}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        for (name, text) in files {
            std::fs::write(path.join(name), text).unwrap();
        }
        Self(path)
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap_or_default()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
