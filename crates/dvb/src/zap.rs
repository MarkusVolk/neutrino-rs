//! From a channel to its PIDs.

use crate::frontend::LOCK_TIMEOUT;
use crate::psi::{Audio, Demux, PAT_TIMEOUT, PMT_TIMEOUT, Pat, Pmt, VideoCodec};
use crate::{Cancel, ChannelId, Error, Frontend, Lists, Result};
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pids {
    pub pcr: u16,
    pub video: Option<(u16, VideoCodec)>,
    pub audio: Vec<Audio>,
    pub pmt: u16,
    pub scrambled: bool,
}

/// When each step was done, counted from the start of the zap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timings {
    /// The transponder was tuned already; `tuning` and `lock` then only took the look at it.
    pub reused: bool,
    /// The LNB is set and the driver has the transponder.
    pub tuning: Duration,
    pub lock: Duration,
    pub pat: Duration,
    pub pmt: Duration,
}

impl fmt::Display for Timings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let kind = if self.reused { "same transponder" } else { "tuned" };
        let (tuning, lock, pat, pmt) = (ms(self.tuning), ms(self.lock), ms(self.pat), ms(self.pmt));
        write!(f, "{kind}, ms: tuning {tuning:.1} lock {lock:.1} pat {pat:.1} pmt {pmt:.1}")
    }
}

/// Blocks until the PIDs are known, so it belongs on a thread of its own.
pub fn resolve(
    lists: &Lists,
    id: ChannelId,
    frontend: &mut Frontend,
    demux: Demux,
    cancel: &Cancel,
) -> Result<(Pids, Timings)> {
    let start = Instant::now();
    let channel = lists.channel(id).ok_or(Error::NotFound("channel"))?;
    if channel.url.is_some() {
        return Err(Error::Unsupported("web channel"));
    }
    let transponder =
        channel.transponder.and_then(|id| lists.transponders.get(&id)).ok_or(Error::NotFound("transponder"))?;

    let mut timings = Timings { reused: frontend.is_tuned(transponder.id), ..Default::default() };
    if !timings.reused {
        frontend.start(transponder, cancel)?;
    }
    timings.tuning = start.elapsed();
    if !timings.reused {
        frontend.wait_lock(transponder.id, LOCK_TIMEOUT, cancel)?;
    }
    timings.lock = start.elapsed();

    let mut tune_again = |e| {
        if !matches!(e, Error::Cancelled) {
            frontend.forget();
        }
        e
    };
    let pmt_pid = Pat::find(demux, id.service_id(), PAT_TIMEOUT, cancel).map_err(&mut tune_again)?;
    timings.pat = start.elapsed();

    let pmt = Pmt::read(demux, pmt_pid, id.service_id(), PMT_TIMEOUT, cancel).map_err(&mut tune_again)?;
    timings.pmt = start.elapsed();
    if pmt.video.is_none() && pmt.audio.is_empty() {
        return Err(Error::NotFound("video or audio in the PMT"));
    }
    let Pmt { pcr, video, audio, scrambled, .. } = pmt;
    Ok((Pids { pcr, video, audio, pmt: pmt_pid, scrambled }, timings))
}
