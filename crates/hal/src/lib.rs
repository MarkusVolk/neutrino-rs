//! The hardware layer: a safe wrapper over the C interface of libstb-hal.

mod cec;
pub mod child;
mod input;
pub mod listen;
mod loan;
mod player;

pub use cec::{Cec, CecRequest};
pub use input::{ExitKey, Input, KeyEvent, KeyState};
pub use loan::Loan;
pub use player::{AudioTrack, Cancel, Chapter, Drm, Player, SubtitleTrack, Title};
use std::ffi::CStr;
use std::marker::PhantomData;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

mod ffi {
    use std::ffi::{c_char, c_int, c_void};

    #[repr(C)]
    pub struct Player {
        _opaque: [u8; 0],
    }

    unsafe extern "C" {
        pub fn nn_player_new() -> *mut Player;
        pub fn nn_player_free(p: *mut Player);
        pub fn nn_player_prepare(p: *mut Player, growing: bool);
        pub fn nn_player_open(
            p: *mut Player,
            address: *const c_char,
            headers: *const c_char,
            second: *const c_char,
            start_ms: c_int,
        ) -> bool;
        pub fn nn_player_set_drm(p: *mut Player, license: *const c_char, certificate: *const c_char) -> bool;
        pub fn nn_player_abort(p: *mut Player);
        pub fn nn_player_close(p: *mut Player);
        pub fn nn_player_set_speed(p: *mut Player, speed: c_int) -> bool;
        pub fn nn_player_seek(p: *mut Player, ms: c_int) -> bool;
        pub fn nn_player_position(p: *mut Player, ms: *mut c_int, duration_ms: *mut c_int) -> bool;
        pub fn nn_player_set_audio(p: *mut Player, id: c_int) -> bool;
        pub fn nn_player_set_subtitles(p: *mut Player, id: c_int, charset: *const c_char) -> bool;
        pub fn nn_player_set_title(p: *mut Player, id: c_int);
        pub fn nn_player_list(p: *mut Player, what: c_int) -> *mut c_char;
        pub fn nn_hal_init() -> bool;
        pub fn nn_hal_exit();
        pub fn nn_osd_buffer(width: *mut c_int, height: *mut c_int, stride: *mut c_int) -> *mut u32;
        pub fn nn_osd_dim(percent: c_int);
        pub fn nn_osd_fade(percent: c_int);
        pub fn nn_osd_blit(x0: c_int, y0: c_int, x1: c_int, y1: c_int);
        pub fn nn_osd_blit_from(pixels: *const u32, x0: c_int, y0: c_int, x1: c_int, y1: c_int);
        pub fn nn_osd_resize(width: c_int, height: c_int) -> bool;
        pub fn nn_osd_source(socket: c_int) -> bool;
        pub fn nn_display_suspend(on: bool);
        pub fn nn_type_into(fd: c_int);
        pub fn nn_is_windowed() -> bool;
        pub fn nn_render_node() -> *const c_char;
        pub fn nn_version() -> *mut c_char;
        pub fn nn_live_start(
            frontend: c_int,
            pcr: u16,
            video: u16,
            codec: c_int,
            audio: u16,
            audio_format: c_int,
        ) -> bool;
        pub fn nn_live_stop(blank: bool);
        pub fn nn_live_pause(on: bool) -> bool;
        pub fn nn_live_catch_up() -> bool;
        pub fn nn_live_buffered_ms() -> c_int;
        pub fn nn_video_size(width: *mut c_int, height: *mut c_int);
        pub fn nn_video_is_wide() -> bool;
        pub fn nn_live_pts() -> i64;
        pub fn nn_video_window(x: c_int, y: c_int, w: c_int, h: c_int, osd_w: c_int, osd_h: c_int);
        pub fn nn_pip_possible() -> bool;
        pub fn nn_pip_start(frontend: c_int, video: u16, codec: c_int) -> bool;
        pub fn nn_pip_stop();
        pub fn nn_pip_window(x: c_int, y: c_int, w: c_int, h: c_int, osd_w: c_int, osd_h: c_int);
        pub fn nn_pip_show(on: bool);
        pub fn nn_pip_has_picture() -> bool;
        pub fn nn_set_volume(percent: c_int);
        pub fn nn_set_picture(format: c_int, mode_43: c_int);
        pub fn nn_set_video_mode(mode: c_int);
        pub fn nn_video_modes() -> u32;
        pub fn nn_set_mute(on: bool);
        pub fn nn_can_shutdown() -> bool;
        pub fn nn_foreign_disks() -> bool;
        pub fn nn_own_flash() -> bool;
        pub fn nn_standby(on: bool);
        pub fn nn_cec_set(mode: c_int, volume: c_int);
        pub fn nn_cec_volume(key: c_int);
        pub fn nn_cec_follow(standby: bool, view: bool);
        pub fn nn_cec_listen(told: Option<extern "C" fn(c_int)>);
        pub fn nn_cec_is_current(event: c_int) -> bool;
        pub fn nn_screenshot(width: *mut c_int, height: *mut c_int, video: bool) -> *mut u8;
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

/// The numbers the live player of libstb-hal expects, live_psi() in its mpv_player.cpp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum AudioCodec {
    Ac3 = 0,
    Mpeg = 1,
    Dts = 2,
    Aac = 8,
    AacLatm = 9,
    Eac3 = 0x22,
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
    /// There is one per process, and its player does not come back once it was closed.
    Used,
    NoDisplay,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Used => "libstb-hal was opened before",
            Error::NoDisplay => "libstb-hal has no display",
        })
    }
}

impl std::error::Error for Error {}

static USED: AtomicBool = AtomicBool::new(false);

/// libstb-hal keeps its state in globals: there is one `Hal`, and it stays on the thread that made it.
pub struct Hal {
    typing: Option<OwnedFd>,
    loan: Option<loan::Lent>,
    _not_send: PhantomData<*const ()>,
}

/// Of the OSD, whatever the screen has: the display scales it.
pub const OSD_SIZE: (usize, usize) = (1920, 1080);

impl Hal {
    pub fn open() -> Result<Self, Error> {
        if USED.swap(true, Ordering::AcqRel) {
            return Err(Error::Used);
        }
        // SAFETY: USED makes sure that this runs once
        if !unsafe { ffi::nn_hal_init() } {
            return Err(Error::NoDisplay);
        }
        let mut hal = Self { typing: None, loan: None, _not_send: PhantomData };
        hal.resize_osd(OSD_SIZE.0, OSD_SIZE.1);
        Ok(hal)
    }

    /// The pixels (0xAARRGGBB), width, height and stride of the OSD. The GL thread reads the
    /// same memory; a half-drawn picture is corrected by the `blit` that follows.
    pub fn osd(&mut self) -> (&mut [u32], usize, usize, usize) {
        self.take_back();
        let (mut w, mut h, mut stride) = (0, 0, 0);
        // SAFETY: the buffer holds stride * height pixels and lives as long as the Hal;
        // &mut self keeps a second slice from existing, and nobody has it on loan
        unsafe {
            let p = ffi::nn_osd_buffer(&mut w, &mut h, &mut stride);
            let pixels = std::slice::from_raw_parts_mut(p, (stride * h) as usize);
            (pixels, w as usize, h as usize, stride as usize)
        }
    }

    /// Another size for the OSD, with nothing on it.
    pub fn resize_osd(&mut self, width: usize, height: usize) -> bool {
        self.take_back();
        let done = unsafe { ffi::nn_osd_resize(width as i32, height as i32) };
        self.osd().0.fill(0);
        done
    }

    /// Shows the pictures of another program in place of the OSD. They come over the socket, which is for that
    /// program. None where the display cannot do it.
    pub fn show_source(&mut self) -> Option<OwnedFd> {
        let mut ends = [-1; 2];
        // SAFETY: room for two sockets, each owned from then on
        let (ours, theirs) = unsafe {
            let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
            if libc::socketpair(libc::AF_UNIX, kind, 0, ends.as_mut_ptr()) != 0 {
                return None;
            }
            (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
        };
        if !unsafe { ffi::nn_osd_source(ours.as_raw_fd()) } {
            return None;
        }
        // it belongs to libstb-hal now
        let _ = ours.into_raw_fd();
        Some(theirs)
    }

    /// The OSD again.
    pub fn end_source(&mut self) {
        unsafe { ffi::nn_osd_source(-1) };
    }

    /// Gives the display and the input devices to another program, or takes them back. Until then nothing is drawn.
    pub fn hand_over(&mut self, on: bool) {
        unsafe { ffi::nn_display_suspend(on) };
    }

    /// The picture is in a window of a desktop, whose keys come through this program.
    pub fn is_windowed(&self) -> bool {
        unsafe { ffi::nn_is_windowed() }
    }

    /// What is typed in the window goes there meanwhile: three numbers for each key, a code of the kernel or 0, else
    /// a character, and what is held with it.
    pub fn type_into(&mut self, end: Option<OwnedFd>) {
        unsafe { ffi::nn_type_into(end.as_ref().map_or(-1, |end| end.as_raw_fd())) };
        self.typing = end;
    }

    /// What libstb-hal calls itself, with its version.
    pub fn version(&self) -> String {
        // SAFETY: a text of its own, which is freed once
        unsafe {
            let text = ffi::nn_version();
            let version = CStr::from_ptr(text).to_string_lossy().trim().to_owned();
            ffi::nn_free(text.cast());
            version
        }
    }

    /// The device that draws, empty if that is unknown.
    pub fn render_node(&self) -> String {
        // SAFETY: a text that lives as long as the program
        unsafe { CStr::from_ptr(ffi::nn_render_node()) }.to_string_lossy().into_owned()
    }

    /// For films. Live TV has to be stopped while one is open, and the player to be dropped before the Hal.
    pub fn player(&mut self) -> Player {
        Player::new()
    }

    /// How much darker the video is behind the OSD, from the next `blit` on.
    pub fn set_dim(&mut self, percent: i32) {
        unsafe { ffi::nn_osd_dim(percent) }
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

    /// Holds the picture while the stream is read on, or lets it run again. False if that is not possible.
    pub fn live_pause(&mut self, on: bool) -> bool {
        unsafe { ffi::nn_live_pause(on) }
    }

    /// To the newest picture.
    pub fn live_catch_up(&mut self) -> bool {
        unsafe { ffi::nn_live_catch_up() }
    }

    /// What was read and is not shown yet.
    pub fn live_buffered(&self) -> Duration {
        Duration::from_millis(u64::try_from(unsafe { ffi::nn_live_buffered_ms() }).unwrap_or(0))
    }

    /// None before the first picture.
    pub fn video_size(&self) -> Option<(i32, i32)> {
        let (mut w, mut h) = (0, 0);
        unsafe { ffi::nn_video_size(&mut w, &mut h) };
        (w > 0 && h > 0).then_some((w, h))
    }

    /// 16:9 or wider.
    pub fn video_is_wide(&self) -> bool {
        unsafe { ffi::nn_video_is_wide() }
    }

    /// The time stamp of the picture that is shown, in ticks of 90 kHz.
    pub fn live_pts(&self) -> Option<u64> {
        u64::try_from(unsafe { ffi::nn_live_pts() }).ok().filter(|pts| *pts > 0)
    }

    /// Shows the video in this part of the OSD, or on the whole screen again.
    pub fn video_window(&mut self, part: Option<Rect>) {
        let (_, w, h, _) = self.osd();
        let [x, y, pw, ph] = part.map_or([-1; 4], |r| [r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0]);
        unsafe { ffi::nn_video_window(x, y, pw, ph, w as i32, h as i32) }
    }

    /// Whether the display has a place for a second picture.
    pub fn can_pip(&self) -> bool {
        // SAFETY: Hal::open initialised it
        unsafe { ffi::nn_pip_possible() }
    }

    /// The second picture, without sound. It is not seen before `pip_window` and `pip_show`.
    pub fn pip_start(&mut self, frontend: i32, (video, codec): (u16, VideoCodec)) -> bool {
        // SAFETY: Hal::open initialised it
        unsafe { ffi::nn_pip_start(frontend, video, codec as i32) }
    }

    pub fn pip_stop(&mut self) {
        // SAFETY: as in pip_start()
        unsafe { ffi::nn_pip_stop() }
    }

    pub fn pip_window(&mut self, r: Rect, (w, h): (i32, i32)) {
        // SAFETY: as in pip_start()
        unsafe { ffi::nn_pip_window(r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0, w, h) }
    }

    pub fn pip_show(&mut self, on: bool) {
        // SAFETY: as in pip_start()
        unsafe { ffi::nn_pip_show(on) }
    }

    pub fn pip_has_picture(&self) -> bool {
        // SAFETY: as in pip_start()
        unsafe { ffi::nn_pip_has_picture() }
    }

    pub fn set_volume(&mut self, percent: u8) {
        unsafe { ffi::nn_set_volume(percent.min(100).into()) }
    }

    /// How pictures fit the screen, by the numbers of the settings.
    pub fn set_picture(&mut self, format: i32, mode_43: i32) {
        unsafe { ffi::nn_set_picture(format, mode_43) }
    }

    pub fn set_video_mode(&mut self, mode: i32) {
        unsafe { ffi::nn_set_video_mode(mode) }
    }

    /// A bit for each one the display can show.
    pub fn video_modes(&self) -> u32 {
        unsafe { ffi::nn_video_modes() }
    }

    /// The TV set gets louder, quieter or, with 0, mute.
    pub fn cec_volume(&mut self, key: i8) {
        unsafe { ffi::nn_cec_volume(key.into()) }
    }

    pub fn set_mute(&mut self, on: bool) {
        unsafe { ffi::nn_set_mute(on) }
    }

    /// The box can switch itself off.
    pub fn can_shutdown(&self) -> bool {
        unsafe { ffi::nn_can_shutdown() }
    }

    /// The disks inside may belong to another system.
    pub fn has_foreign_disks(&self) -> bool {
        unsafe { ffi::nn_foreign_disks() }
    }

    /// The box runs from what looks like a memory card.
    pub fn has_own_flash(&self) -> bool {
        unsafe { ffi::nn_own_flash() }
    }

    /// The lamps of the box and, if CEC is set so, the TV set.
    pub fn standby(&mut self, on: bool) {
        unsafe { ffi::nn_standby(on) }
    }

    /// Video and OSD in one picture, as the TV shows it.
    pub fn screenshot(&mut self) -> Option<(Vec<u8>, usize, usize)> {
        self.picture(true)
    }

    /// The OSD, or what `show_source` shows in its place.
    pub fn front(&mut self) -> Option<(Vec<u8>, usize, usize)> {
        self.picture(false)
    }

    fn picture(&mut self, video: bool) -> Option<(Vec<u8>, usize, usize)> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: the picture is w * h * 4 bytes, copied before it is freed
        unsafe {
            let p = ffi::nn_screenshot(&mut w, &mut h, video);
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
        self.take_back();
        self.cec_listen(None);
        // SAFETY: made by open(), dropped once
        unsafe { ffi::nn_hal_exit() };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    /// From 1 for January.
    pub month: u8,
    pub day: u8,
    /// From 0 for Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Date and time in the time zone of the box, for seconds since 1970.
pub fn local_time(at: i64) -> LocalTime {
    // SAFETY: a zeroed tm is valid, and both pointers live through the call
    let tm = unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&at, &mut tm);
        tm
    };
    LocalTime {
        year: (tm.tm_year + 1900) as u16,
        month: tm.tm_mon as u8 + 1,
        day: tm.tm_mday as u8,
        weekday: tm.tm_wday as u8,
        hour: tm.tm_hour as u8,
        minute: tm.tm_min as u8,
        second: tm.tm_sec as u8,
    }
}

/// For opening files: fails where the name is a link.
pub const NO_LINK: i32 = libc::O_NOFOLLOW;

/// How far the time zone of the box is ahead of UTC at a moment, in seconds.
pub fn zone_offset(at: i64) -> i64 {
    // SAFETY: a zeroed tm is valid, and both pointers live through the call
    unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&at, &mut tm);
        tm.tm_gmtoff
    }
}

/// Whether the system is ours to set up.
pub fn is_root() -> bool {
    // SAFETY: it only answers
    unsafe { libc::geteuid() == 0 }
}

/// Memory of our own in kB.
fn own_memory() -> Option<i64> {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let line = text.lines().find_map(|line| line.strip_prefix("Private_Dirty:"))?;
    line.split_whitespace().next()?.parse().ok()
}

/// What was freed goes back to the system; the allocator keeps it otherwise. For after something large.
pub fn trim_memory(after: &str) {
    let before = own_memory();
    // SAFETY: it takes only what nobody uses
    unsafe { libc::malloc_trim(0) };
    if let (Some(before), Some(now)) = (before, own_memory())
        && before - now >= 1024
    {
        println!("[memory] {after}: {} MB given back, {} MB in use", (before - now) / 1024, now / 1024);
    }
}

/// The time zone of the system is another one now.
pub fn read_time_zone() {
    unsafe extern "C" {
        fn tzset();
    }
    // SAFETY: the C library guards the zone by a lock of its own
    unsafe { tzset() }
}

/// Seconds since 1970 by the clock of the box, right or not.
pub fn now() -> i64 {
    // SAFETY: without a pointer it only answers
    unsafe { libc::time(std::ptr::null_mut()) }
}

/// How long until `now` tells another one.
pub fn to_next_second() -> std::time::Duration {
    // time() is up to a tick of the kernel behind
    const TICK: std::time::Duration = std::time::Duration::from_millis(10);
    let passed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    std::time::Duration::from_nanos(1_000_000_000 - u64::from(passed.subsec_nanos())) + TICK
}

/// Whether the system keeps its clock by a server.
pub fn clock_is_synchronized() -> bool {
    // SAFETY: a zeroed timex asks and changes nothing
    let (state, status) = unsafe {
        let mut timex = std::mem::zeroed::<libc::timex>();
        (libc::adjtimex(&mut timex), timex.status)
    };
    state != -1 && state != libc::TIME_ERROR && status & libc::STA_UNSYNC == 0
}

/// Sets the clock of the box, which takes root.
pub fn set_clock(to: i64) -> std::io::Result<()> {
    let time = libc::timespec { tv_sec: to, tv_nsec: 0 };
    // SAFETY: the pointer lives through the call
    match unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &time) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}
