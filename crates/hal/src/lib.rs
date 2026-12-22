//! The hardware layer: a safe wrapper over the C interface of libstb-hal.

mod input;

pub use input::{Input, KeyEvent, KeyState};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};

mod ffi {
    use std::ffi::{c_int, c_void};
    unsafe extern "C" {
        pub fn nn_hal_init() -> bool;
        pub fn nn_hal_exit();
        pub fn nn_osd_buffer(width: *mut c_int, height: *mut c_int, stride: *mut c_int) -> *mut u32;
        pub fn nn_osd_blit(x0: c_int, y0: c_int, x1: c_int, y1: c_int);
        pub fn nn_live_start(
            frontend: c_int,
            pcr: u16,
            video: u16,
            codec: c_int,
            audio: u16,
            audio_format: c_int,
        ) -> bool;
        pub fn nn_live_stop(blank: bool);
        pub fn nn_video_size(width: *mut c_int, height: *mut c_int);
        pub fn nn_set_volume(percent: c_int);
        pub fn nn_set_mute(on: bool);
        pub fn nn_screenshot(width: *mut c_int, height: *mut c_int) -> *mut u8;
        pub fn nn_free(p: *mut c_void);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// The values are those of VIDEO_FORMAT in libstb-hal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum VideoCodec {
    Mpeg2 = 0,
    H264 = 1,
    Hevc = 6,
}

/// The values are those of AUDIO_FORMAT in libstb-hal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum AudioCodec {
    Mpeg = 1,
    Ac3 = 3,
    Aac = 5,
    AacPlus = 6,
    Eac3 = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Live {
    pub frontend: i32,
    pub pcr: u16,
    pub video: Option<(u16, VideoCodec)>,
    pub audio: Option<(u16, AudioCodec)>,
}

#[derive(Debug)]
pub enum Error {
    InUse,
    NoDisplay,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::InUse => "libstb-hal is already open",
            Error::NoDisplay => "libstb-hal has no display",
        })
    }
}

impl std::error::Error for Error {}

static OPEN: AtomicBool = AtomicBool::new(false);

/// libstb-hal keeps its state in globals: there is one `Hal`, and it stays on the thread that made it.
pub struct Hal {
    _not_send: PhantomData<*const ()>,
}

impl Hal {
    pub fn open() -> Result<Self, Error> {
        if OPEN.swap(true, Ordering::AcqRel) {
            return Err(Error::InUse);
        }
        // SAFETY: OPEN makes sure that this runs once at a time
        if !unsafe { ffi::nn_hal_init() } {
            OPEN.store(false, Ordering::Release);
            return Err(Error::NoDisplay);
        }
        Ok(Self { _not_send: PhantomData })
    }

    /// The pixels (0xAARRGGBB), width, height and stride of the OSD. The GL thread reads the
    /// same memory; a half-drawn picture is corrected by the `blit` that follows.
    pub fn osd(&mut self) -> (&mut [u32], usize, usize, usize) {
        let (mut w, mut h, mut stride) = (0, 0, 0);
        // SAFETY: the buffer holds stride * height pixels and lives as long as the Hal;
        // &mut self keeps a second slice from existing
        unsafe {
            let p = ffi::nn_osd_buffer(&mut w, &mut h, &mut stride);
            let pixels = std::slice::from_raw_parts_mut(p, (stride * h) as usize);
            (pixels, w as usize, h as usize, stride as usize)
        }
    }

    pub fn blit(&mut self, r: Rect) {
        unsafe { ffi::nn_osd_blit(r.x0, r.y0, r.x1, r.y1) }
    }

    pub fn live_start(&mut self, live: &Live) -> bool {
        let (video, codec) = live.video.map_or((0, 0), |(pid, c)| (pid, c as i32));
        let (audio, format) = live.audio.map_or((0, 0), |(pid, c)| (pid, c as i32));
        unsafe { ffi::nn_live_start(live.frontend, live.pcr, video, codec, audio, format) }
    }

    pub fn live_stop(&mut self, blank: bool) {
        unsafe { ffi::nn_live_stop(blank) }
    }

    /// None before the first picture.
    pub fn video_size(&self) -> Option<(i32, i32)> {
        let (mut w, mut h) = (0, 0);
        unsafe { ffi::nn_video_size(&mut w, &mut h) };
        (w > 0 && h > 0).then_some((w, h))
    }

    pub fn set_volume(&mut self, percent: u8) {
        unsafe { ffi::nn_set_volume(percent.min(100).into()) }
    }

    pub fn set_mute(&mut self, on: bool) {
        unsafe { ffi::nn_set_mute(on) }
    }

    /// Video and OSD in one picture, as the TV shows it.
    pub fn screenshot(&mut self) -> Option<(Vec<u8>, usize, usize)> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: the picture is w * h * 4 bytes, copied before it is freed
        unsafe {
            let p = ffi::nn_screenshot(&mut w, &mut h);
            if p.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(p, (w * h * 4) as usize).to_vec();
            ffi::nn_free(p.cast());
            Some((data, w as usize, h as usize))
        }
    }
}

impl Drop for Hal {
    fn drop(&mut self) {
        // SAFETY: made by open(), dropped once
        unsafe { ffi::nn_hal_exit() };
        OPEN.store(false, Ordering::Release);
    }
}
