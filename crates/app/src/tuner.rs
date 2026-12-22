//! The thread that owns the frontend. A newer zap ends the one before it.

use nn_dvb::frontend::{Frontend, FrontendConfig};
use nn_dvb::psi::Demux;
use nn_dvb::zap::{self, Pids, Timings};
use nn_dvb::{Cancel, ChannelId, Lists};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

struct Request {
    serial: u64,
    channel: ChannelId,
    cancel: Cancel,
}

pub struct Tuned {
    pub serial: u64,
    pub channel: ChannelId,
    pub result: Result<(Pids, Timings), nn_dvb::Error>,
}

pub struct Tuner {
    /// Gone when the thread is to end.
    requests: Option<Sender<Request>>,
    thread: Option<JoinHandle<()>>,
    current: Option<Cancel>,
    serial: u64,
}

impl Tuner {
    /// `done` runs on the thread of the tuner; it hands the result to the main loop.
    pub fn start(
        lists: Arc<Lists>,
        zapit: &Path,
        demux: Demux,
        done: impl Fn(Tuned) + Send + 'static,
    ) -> Result<Self, nn_dvb::Error> {
        let config = FrontendConfig::load(zapit, demux.adapter, 0)?;
        let mut frontend = Frontend::open(demux.adapter, 0, config)?;
        let (requests, inbox): (_, Receiver<Request>) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Ok(mut request) = inbox.recv() {
                // only the latest counts
                while let Ok(newer) = inbox.try_recv() {
                    request = newer;
                }
                let result = zap::resolve(&lists, request.channel, &mut frontend, demux, &request.cancel);
                done(Tuned { serial: request.serial, channel: request.channel, result });
            }
        });
        Ok(Self { requests: Some(requests), thread: Some(thread), current: None, serial: 0 })
    }

    pub fn zap(&mut self, channel: ChannelId) -> std::io::Result<Zap> {
        if let Some(old) = self.current.take() {
            old.cancel();
        }
        let cancel = Cancel::new()?;
        self.serial += 1;
        self.current = Some(cancel.clone());
        let request = Request { serial: self.serial, channel, cancel };
        let sent = self.requests.as_ref().is_some_and(|r| r.send(request).is_ok());
        if !sent {
            return Err(std::io::Error::other("the tuner thread is gone"));
        }
        Ok(Zap { serial: self.serial, begun: Instant::now() })
    }
}

/// Waits for the thread, whose frontend switches the LNB off.
impl Drop for Tuner {
    fn drop(&mut self) {
        if let Some(zap) = self.current.take() {
            zap.cancel();
        }
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A zap that is on its way.
#[derive(Clone, Copy, Debug)]
pub struct Zap {
    pub serial: u64,
    pub begun: Instant,
}
