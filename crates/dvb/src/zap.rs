//! From a channel to its PIDs.

use crate::psi::{Audio, Demux, PAT_TIMEOUT, PMT_TIMEOUT, Pat, Pmt, VideoCodec};
use crate::{Cancel, ChannelId, Error, Frontend, Lists, Options, Result};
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

/// What a zap has to go by.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub lists: &'a Lists,
    pub channel: ChannelId,
    pub demux: Demux,
    pub options: &'a Options,
    /// Nobody else uses the tuner, so it may be tuned again; see [`crate::allocate::Grant`].
    pub alone: bool,
    /// What the channel had last time. It is taken without a look at its tables, so somebody has to confirm it:
    /// see [`crate::watch::PmtWatch::confirm`].
    pub known: Option<&'a Known>,
}

/// The tables of a channel: the PID of its PMT and what that said.
pub type Known = (u16, Pmt);

/// A channel that is ready to be played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tuned {
    pub pmt: Pmt,
    pub pmt_pid: u16,
    /// Of the attempt that succeeded.
    pub timings: Timings,
    /// The tables are those of the last time.
    pub from_memory: bool,
}

impl Tuned {
    pub fn pids(&self) -> Pids {
        let scrambled = self.pmt.is_scrambled();
        let Pmt { video, audio, .. } = self.pmt.clone();
        Pids { pcr: clock(&self.pmt), video, audio, pmt: self.pmt_pid, scrambled }
    }
}

/// The PID with the clock. A sender that names none has it in the video.
pub fn clock(pmt: &Pmt) -> u16 {
    const NONE: u16 = 0x1fff;
    match pmt.video {
        Some((video, _)) if pmt.pcr == NONE => video,
        _ => pmt.pcr,
    }
}

/// A pause of up to a second. On a shared cable two tuners may have spoken at once, and must not do so again.
pub fn random_pause() -> Duration {
    use std::hash::{BuildHasher, RandomState};
    Duration::from_millis(RandomState::new().hash_one(0) % 1000)
}

/// Tunes until the channel is there, as often as the settings allow. `pause` is asked how long to wait before
/// the next attempt. Blocks, so it belongs on the thread that owns the tuner.
pub fn tune(
    request: &Request,
    frontend: &mut Frontend,
    pause: impl FnMut() -> Duration,
    cancel: &Cancel,
) -> Result<Tuned> {
    // the standard for shared cables asks for more than one attempt
    let least = if frontend.shares_cable() { 2 } else { 0 };
    let attempts = request.options.retries.max(least);
    with_retries(attempts, pause, cancel, || attempt(request, frontend, cancel))
}

fn with_retries<T>(
    mut left: u32,
    mut pause: impl FnMut() -> Duration,
    cancel: &Cancel,
    mut attempt: impl FnMut() -> Result<T>,
) -> Result<T> {
    loop {
        match attempt() {
            // these stay as they are however often one asks
            Err(e @ (Error::Cancelled | Error::Unsupported(_) | Error::NotFound(CHANNEL | TRANSPONDER | TRACKS))) => {
                return Err(e);
            }
            Err(_) if left > 0 => {
                left -= 1;
                cancel.pause(pause())?;
            }
            result => return result,
        }
    }
}

const CHANNEL: &str = "channel";
const TRANSPONDER: &str = "transponder";
const TRACKS: &str = "video or audio in the PMT";

fn attempt(request: &Request, frontend: &mut Frontend, cancel: &Cancel) -> Result<Tuned> {
    let &Request { lists, channel: id, demux, options, alone, known } = request;
    let start = Instant::now();
    let channel = lists.channel(id).ok_or(Error::NotFound(CHANNEL))?;
    if channel.url.is_some() {
        return Err(Error::Unsupported("web channel"));
    }
    let transponder =
        channel.transponder.and_then(|id| lists.transponders.get(&id)).ok_or(Error::NotFound(TRANSPONDER))?;

    let mut timings = Timings { reused: !alone || frontend.is_tuned(transponder.id), ..Default::default() };
    if !timings.reused {
        frontend.start(transponder, cancel)?;
    }
    timings.tuning = start.elapsed();
    if !timings.reused {
        frontend.wait_lock(transponder.id, options.lock_timeout, cancel)?;
    }
    timings.lock = start.elapsed();
    if let Some((pmt_pid, pmt)) = known.cloned() {
        (timings.pat, timings.pmt) = (timings.lock, timings.lock);
        return Ok(Tuned { pmt, pmt_pid, timings, from_memory: true });
    }

    let mut tune_again = |e| {
        if alone && !matches!(e, Error::Cancelled) {
            frontend.forget();
        }
        e
    };
    let pmt_pid = Pat::find(demux, id.service_id(), PAT_TIMEOUT, cancel).map_err(&mut tune_again)?;
    timings.pat = start.elapsed();

    let pmt = Pmt::read(demux, pmt_pid, id.service_id(), PMT_TIMEOUT, cancel).map_err(&mut tune_again)?;
    timings.pmt = start.elapsed();
    if pmt.video.is_none() && pmt.audio.is_empty() {
        return Err(Error::NotFound(TRACKS));
    }
    Ok(Tuned { pmt, pmt_pid, timings, from_memory: false })
}

/// One attempt with the usual settings, and only what playing needs.
pub fn resolve(
    lists: &Lists,
    id: ChannelId,
    frontend: &mut Frontend,
    demux: Demux,
    cancel: &Cancel,
) -> Result<(Pids, Timings)> {
    let request = Request { lists, channel: id, demux, options: &Options::default(), alone: true, known: None };
    let tuned = attempt(&request, frontend, cancel)?;
    Ok((tuned.pids(), tuned.timings))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ZAP-02, ZAP-03
    #[test]
    fn retries() {
        let tries = |left, error: fn() -> Error| {
            let (mut count, mut pauses) = (0, 0);
            let pause = || {
                pauses += 1;
                Duration::ZERO
            };
            let result: Result<()> = with_retries(left, pause, &Cancel::new().unwrap(), || {
                count += 1;
                Err(error())
            });
            assert!(result.is_err() && pauses == count - 1);
            count
        };
        assert_eq!(tries(0, || Error::Timeout("lock")), 1);
        assert_eq!(tries(2, || Error::Timeout("PAT")), 3);
        assert_eq!(tries(1, || Error::NotFound("service in the PAT")), 2);
        assert_eq!(tries(5, || Error::NotFound(TRACKS)), 1);
        assert_eq!(tries(5, || Error::NotFound(CHANNEL)), 1);
        assert_eq!(tries(5, || Error::Cancelled), 1);
        assert!(random_pause() < Duration::from_secs(1));
    }

    #[test]
    fn a_newer_zap_ends_the_pause() {
        let cancel = Cancel::new().unwrap();
        cancel.cancel();
        let result: Result<()> = with_retries(3, || Duration::from_secs(60), &cancel, || Err(Error::Timeout("lock")));
        assert!(matches!(result, Err(Error::Cancelled)));
    }

    /// ZAP-13
    #[test]
    fn clock_of_a_channel_without_one() {
        let mut pmt = crate::psi::Pmt { pcr: 0x1fff, video: Some((0x100, VideoCodec::H264)), ..Default::default() };
        assert_eq!(clock(&pmt), 0x100);
        pmt.pcr = 0x101;
        assert_eq!(clock(&pmt), 0x101);
        pmt = Pmt { pcr: 0x1fff, video: None, ..pmt };
        assert_eq!(clock(&pmt), 0x1fff);
    }
}
