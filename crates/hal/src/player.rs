//! Films and streams.

use crate::ffi;
use std::ffi::{CStr, CString, c_int};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

struct Raw(*mut ffi::Player);

// SAFETY: libstb-hal takes its calls from any thread. That only one at a time does so is up to Player, which is not
// Clone and needs &mut; nn_player_abort is made for other threads.
unsafe impl Send for Raw {}
unsafe impl Sync for Raw {}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: made by nn_player_new, dropped once
        unsafe { ffi::nn_player_free(self.0) }
    }
}

/// Ends the opening of one film, before or while it happens.
#[derive(Clone)]
pub struct Cancel {
    raw: Arc<Raw>,
    cancelled: Arc<AtomicBool>,
}

impl Cancel {
    /// For another film of the same player.
    pub fn another(&self) -> Self {
        Self { raw: self.raw.clone(), cancelled: Arc::default() }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        unsafe { ffi::nn_player_abort(self.raw.0) }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioTrack {
    pub id: i32,
    /// None for one without a name of its own, as MPEG and PCM.
    pub codec: Option<&'static str>,
    /// Tells what is to be seen.
    pub description: bool,
    pub language: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleTrack {
    pub id: i32,
    pub supported: bool,
    pub language: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chapter {
    pub at: Duration,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub id: i32,
    pub running: bool,
    pub name: String,
}

/// A film with Widevine: the addresses of its license and, if there is one, of the certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drm {
    pub license: String,
    pub certificate: String,
}

/// It may live on a thread of its own, as opening and seeking wait for the drive or the network.
pub struct Player {
    raw: Arc<Raw>,
}

fn text(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

fn ms(time: Duration) -> c_int {
    c_int::try_from(time.as_millis()).unwrap_or(c_int::MAX)
}

fn duration(ms: c_int) -> Duration {
    Duration::from_millis(ms.max(0) as u64)
}

fn records(list: &str) -> Vec<Vec<&str>> {
    list.split_terminator('\x1e').map(|record| record.split_terminator('\x1f').collect()).collect()
}

impl Player {
    pub(crate) fn new() -> Self {
        Self { raw: Arc::new(Raw(unsafe { ffi::nn_player_new() })) }
    }

    /// For the film that is opened next.
    pub fn cancel(&self) -> Cancel {
        Cancel { raw: self.raw.clone(), cancelled: Arc::default() }
    }

    /// Waits until it is open, paused at `start`. `growing`: a recording that is still written. `headers` are lines
    /// for the server, `second` has the sound if it comes from elsewhere. The error may be empty.
    pub fn open(
        &mut self,
        address: &str,
        start: Duration,
        growing: bool,
        (headers, second): (&str, &str),
        drm: Option<&Drm>,
        cancel: &Cancel,
    ) -> Result<(), String> {
        let (address, headers, second) = (text(address), text(headers), text(second));
        // SAFETY: the texts live until the call returns
        unsafe { ffi::nn_player_prepare(self.raw.0, growing) };
        if let Some(drm) = drm {
            let (license, certificate) = (text(&drm.license), text(&drm.certificate));
            if !unsafe { ffi::nn_player_set_drm(self.raw.0, license.as_ptr(), certificate.as_ptr()) } {
                return Err("no Widevine".into());
            }
        }
        // what is cancelled after this, the player sees itself
        if cancel.cancelled.load(Ordering::SeqCst) {
            return Err(String::new());
        }
        let (a, h, s) = (address.as_ptr(), headers.as_ptr(), second.as_ptr());
        if unsafe { ffi::nn_player_open(self.raw.0, a, h, s, ms(start)) } {
            return Ok(());
        }
        Err(self.list(5).trim_end_matches(['\x1e', '\x1f']).to_owned())
    }

    pub fn close(&mut self) {
        unsafe { ffi::nn_player_close(self.raw.0) }
    }

    /// 0 pauses, 1 plays, others go forward or back that much faster.
    pub fn set_speed(&mut self, speed: i32) -> bool {
        unsafe { ffi::nn_player_set_speed(self.raw.0, speed) }
    }

    pub fn seek(&mut self, to: Duration) -> bool {
        unsafe { ffi::nn_player_seek(self.raw.0, ms(to)) }
    }

    /// Where it is, and how long the film is, 0 if that is not known. None at the end.
    pub fn position(&self) -> Option<(Duration, Duration)> {
        let (mut at, mut length) = (0, 0);
        unsafe { ffi::nn_player_position(self.raw.0, &mut at, &mut length) }.then(|| (duration(at), duration(length)))
    }

    /// Also takes the PID of a recording.
    pub fn set_audio(&mut self, id: i32) -> bool {
        unsafe { ffi::nn_player_set_audio(self.raw.0, id) }
    }

    /// The player draws them itself. An empty `charset` leaves that to it.
    pub fn set_subtitles(&mut self, id: Option<i32>, charset: &str) -> bool {
        let charset = text(charset);
        unsafe { ffi::nn_player_set_subtitles(self.raw.0, id.unwrap_or(-1), charset.as_ptr()) }
    }

    pub fn set_title(&mut self, id: i32) {
        unsafe { ffi::nn_player_set_title(self.raw.0, id) }
    }

    fn list(&self, what: c_int) -> String {
        // SAFETY: a string of its own, copied before it is freed
        unsafe {
            let p = ffi::nn_player_list(self.raw.0, what);
            if p.is_null() {
                return String::new();
            }
            let list = CStr::from_ptr(p).to_string_lossy().into_owned();
            ffi::nn_free(p.cast());
            list
        }
    }

    pub fn audio(&self) -> Vec<AudioTrack> {
        let track = |r: Vec<&str>| {
            let [id, codec, description, language] = r[..] else { return None };
            // ac3flagFromCodec() in playback_mpv.cpp of libstb-hal
            let codec = match codec {
                "1" => Some("AC3"),
                "4" => Some("MP3"),
                "5" => Some("AAC"),
                "6" => Some("DTS"),
                _ => None,
            };
            Some(AudioTrack { id: id.parse().ok()?, codec, description: description == "1", language: language.into() })
        };
        records(&self.list(0)).into_iter().filter_map(track).collect()
    }

    pub fn subtitles(&self) -> Vec<SubtitleTrack> {
        let track = |r: Vec<&str>| {
            let [id, supported, language] = r[..] else { return None };
            Some(SubtitleTrack { id: id.parse().ok()?, supported: supported == "1", language: language.into() })
        };
        records(&self.list(1)).into_iter().filter_map(track).collect()
    }

    pub fn chapters(&self) -> Vec<Chapter> {
        let chapter = |r: Vec<&str>| {
            let [at, name] = r[..] else { return None };
            Some(Chapter { at: duration(at.parse().ok()?), name: name.into() })
        };
        records(&self.list(2)).into_iter().filter_map(chapter).collect()
    }

    pub fn titles(&self) -> Vec<Title> {
        let title = |r: Vec<&str>| {
            let [id, running, name] = r[..] else { return None };
            Some(Title { id: id.parse().ok()?, running: running == "1", name: name.into() })
        };
        records(&self.list(3)).into_iter().filter_map(title).collect()
    }

    /// What the file says about itself, as pairs of name and value.
    pub fn metadata(&self) -> Vec<(String, String)> {
        let pair = |r: Vec<&str>| if let [key, value] = r[..] { Some((key.into(), value.into())) } else { None };
        records(&self.list(4)).into_iter().filter_map(pair).collect()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_with_empty_fields() {
        assert_eq!(records("1\x1f\x1f\x1e2\x1fGerman\x1f\x1e"), [vec!["1", ""], vec!["2", "German"]]);
        assert!(records("").is_empty());
    }
}
