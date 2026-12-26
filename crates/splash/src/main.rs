//! Shows the picture of the start as soon as there is a display, in the mode Neutrino is going to use. The TV set has
//! found the signal by the time Neutrino is there.
//!
//! `neutrino-splash <neutrino.conf> <picture>`

use std::ffi::{CStr, c_char, c_int};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

#[repr(C)]
struct Display {
    fd: c_int,
    fb: u32,
    width: u32,
    height: u32,
    stride: u32,
    pixels: *mut u32,
    connector: u32,
    crtc: u32,
    plane: u32,
    mode: Mode,
}

/// `struct drm_mode_modeinfo`, which is for the other side only.
#[repr(C, align(4))]
struct Mode([u8; 68]);

unsafe extern "C" {
    fn nn_splash_open(display: *mut Display, card: *const c_char, width: u32, height: u32, rate: f64) -> c_int;
    fn nn_splash_show(display: *mut Display) -> c_int;
    fn nn_splash_leave(display: *mut Display) -> c_int;
}

const CARDS: [&CStr; 3] = [c"/dev/dri/card0", c"/dev/dri/card1", c"/dev/dri/card2"];
/// Neutrino waits for this program.
const PATIENCE: Duration = Duration::from_secs(4);

fn open(width: u32, height: u32, rate: f64) -> Result<Display, String> {
    let begin = Instant::now();
    let mut display = Display {
        fd: -1,
        fb: 0,
        width: 0,
        height: 0,
        stride: 0,
        pixels: std::ptr::null_mut(),
        connector: 0,
        crtc: 0,
        plane: 0,
        mode: Mode([0; 68]),
    };
    while begin.elapsed() < PATIENCE {
        for card in CARDS {
            // SAFETY: fills in the display, which outlives the call
            match unsafe { nn_splash_open(&mut display, card.as_ptr(), width, height, rate) } {
                0 => return Ok(display),
                1 => {}
                _ => return Err(format!("{card:?}: {}", std::io::Error::last_os_error())),
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err("no display".into())
}

fn show(settings: &Path, picture: &Path) -> Result<(), String> {
    let settings = nn_config::Settings::load(settings).map_err(|e| e.to_string())?;
    let mode = nn_config::display_mode(settings.get(nn_config::table::VIDEO_MODE));
    let (width, height, rate) = mode.unwrap_or((1920, 1080, "50"));
    let mut display = open(width, height, rate.parse().unwrap_or(50.0))?;
    let image = nn_pictures::load(picture, (display.width as i32, display.height as i32));
    if let Ok(image) = &image {
        let (left, top) = ((display.width as i32 - image.width()) / 2, (display.height as i32 - image.height()) / 2);
        // SAFETY: the buffer is stride * height pixels, and nobody else has it
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(display.pixels, (display.stride * display.height) as usize) };
        let width = image.width() as usize;
        let rows = pixels.chunks_exact_mut(display.stride as usize).skip(top as usize);
        for (row, line) in rows.zip(image.pixels().chunks_exact(width)) {
            row[left as usize..][..width].copy_from_slice(line);
        }
    }
    // SAFETY: opened above
    if unsafe { nn_splash_show(&mut display) } != 0 {
        return Err(format!("the picture is not shown: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: opened above
    if unsafe { nn_splash_leave(&mut display) } != 0 {
        return Err(format!("the picture does not stay: {}", std::io::Error::last_os_error()));
    }
    image.map(drop).map_err(|e| format!("{}: {e}", picture.display()))
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [settings, picture] = &args[..] else {
        eprintln!("neutrino-splash <neutrino.conf> <picture>");
        return ExitCode::FAILURE;
    };
    match show(settings, picture) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("neutrino-splash: {e}");
            ExitCode::FAILURE
        }
    }
}
