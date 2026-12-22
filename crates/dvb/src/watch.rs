//! Notices when a channel changes its tracks while it is on.

use crate::psi::{Demux, Pmt, SectionReader, VideoCodec};
use crate::{Cancel, Error, Result};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const PMT_TABLE: u8 = 2;
/// Only to look up now and then; a table that stays away is no fault here.
const PATIENCE: Duration = Duration::from_secs(60);

/// Reads the PMT of the running channel until it is dropped.
#[derive(Debug)]
pub struct PmtWatch {
    cancel: Cancel,
    thread: Option<JoinHandle<()>>,
}

impl PmtWatch {
    /// `known` is the table the channel was started with. `changed` runs on the thread of the watch, with each
    /// table that is not the one before.
    pub fn start(demux: Demux, pid: u16, known: Pmt, mut changed: impl FnMut(Pmt) + Send + 'static) -> Result<Self> {
        let cancel = Cancel::new().map_err(|e| Error::io("eventfd", e))?;
        let mut reader = SectionReader::open(demux, pid, PMT_TABLE, Some(known.service))?;
        let end = cancel.clone();
        let thread = std::thread::spawn(move || {
            follow(known, || Pmt::parse(reader.next(Instant::now() + PATIENCE, &end, "PMT")?), &mut changed);
        });
        Ok(Self { cancel, thread: Some(thread) })
    }
}

impl Drop for PmtWatch {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn follow(mut known: Pmt, mut next: impl FnMut() -> Result<Pmt>, changed: &mut impl FnMut(Pmt)) {
    loop {
        match next() {
            Ok(pmt) if pmt != known => {
                known = pmt.clone();
                changed(pmt);
            }
            Ok(_) | Err(Error::Timeout(_) | Error::Malformed(_)) => {}
            // cancelled, or the demux is gone
            Err(_) => return,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// What is playing is gone: choose the tracks anew and start again.
    Restart,
    /// Picture and sound go on; only menus and the descrambler want to know.
    Inform,
}

/// What a new table means. `video` is that of the table the channel was started with, `audio` the track that is on.
pub fn change(video: Option<(u16, VideoCodec)>, audio: Option<u16>, new: &Pmt) -> Change {
    let audio_stays = match audio {
        Some(pid) => new.audio.iter().any(|track| track.pid == pid),
        None => new.audio.is_empty(),
    };
    if audio_stays && video == new.video { Change::Inform } else { Change::Restart }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psi::{Audio, AudioCodec};

    fn table(version: u8, audio: &[u16]) -> Pmt {
        let track = |&pid: &u16| Audio {
            pid,
            codec: AudioCodec::Mpeg,
            language: String::new(),
            description: false,
            receiver_mix: false,
        };
        let video = Some((0x100, VideoCodec::H264));
        Pmt { version, video, audio: audio.iter().map(track).collect(), ..Default::default() }
    }

    #[test]
    fn each_new_table_once() {
        let mut coming = [
            Ok(table(1, &[1])),
            Err(Error::Timeout("PMT")),
            Ok(table(2, &[1, 2])),
            Ok(table(2, &[1, 2])),
            Err(Error::Malformed("PMT")),
            Ok(table(1, &[1])),
            Err(Error::Cancelled),
        ]
        .into_iter();
        let mut seen = Vec::new();
        follow(table(1, &[1]), || coming.next().unwrap(), &mut |pmt| seen.push(pmt.version));
        assert_eq!(seen, [2, 1]);
        assert!(coming.next().is_none());
    }

    /// ZAP-08
    #[test]
    fn what_a_change_means() {
        let new = table(3, &[1, 2]);
        assert_eq!(change(new.video, Some(2), &new), Change::Inform);
        assert_eq!(change(new.video, Some(3), &new), Change::Restart);
        assert_eq!(change(new.video, None, &new), Change::Restart);
        assert_eq!(change(Some((0x100, VideoCodec::Hevc)), Some(1), &new), Change::Restart);
        assert_eq!(change(None, Some(1), &new), Change::Restart);
    }
}
