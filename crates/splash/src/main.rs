//! Shows the picture of the start as soon as there is a display, in the mode Neutrino is going to use. The TV set has
//! found the signal by the time Neutrino is there.
//!
//! `neutrino-splash <neutrino.conf> <picture>`
//!
//! While the box writes its own update it shows how far that is, in the mode that is on, until its input ends:
//!
//! `neutrino-splash -p <neutrino.conf> <picture>` reads lines with a value from 0 to 100.

use nn_ui::theme::Theme;
use nn_ui::updating::Updating;
use nn_ui::{Canvas, Image, Rect, Tint};
use std::ffi::{CStr, c_char, c_int};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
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
    fn nn_splash_hurry();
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

impl Display {
    /// Copies a part of the picture, which is in the middle of the screen.
    fn put(&mut self, picture: &[u32], (w, h): (i32, i32), part: Rect) {
        let (left, top) = ((self.width as i32 - w) / 2, (self.height as i32 - h) / 2);
        // SAFETY: the buffer is stride * height pixels, and nobody else has it
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.pixels, (self.stride * self.height) as usize) };
        let rows = pixels.chunks_exact_mut(self.stride as usize).skip((top + part.y) as usize);
        for (row, line) in rows.zip(picture.chunks_exact(w as usize).skip(part.y as usize)).take(part.h as usize) {
            row[(left + part.x) as usize..][..part.w as usize]
                .copy_from_slice(&line[part.x as usize..part.right() as usize]);
        }
    }

    fn show(&mut self) -> Result<(), String> {
        // SAFETY: opened by open()
        match unsafe { nn_splash_show(self) } {
            0 => Ok(()),
            _ => Err(format!("the picture is not shown: {}", std::io::Error::last_os_error())),
        }
    }

    fn load(&self, picture: &Path, tint: Option<Tint>) -> Result<Image, String> {
        nn_pictures::load_tinted(picture, (self.width as i32, self.height as i32), tint)
            .map_err(|e| format!("{}: {e}", picture.display()))
    }
}

fn show(settings: &Path, picture: &Path) -> Result<(), String> {
    let settings = nn_config::Settings::load(settings).map_err(|e| e.to_string())?;
    let mode = nn_config::display_mode(settings.get(nn_config::table::VIDEO_MODE));
    let (width, height, rate) = mode.unwrap_or((1920, 1080, "50"));
    let mut display = open(width, height, rate.parse().unwrap_or(50.0))?;
    // the boot loader has shown it in these colours until now
    let image = display.load(picture, None);
    if let Ok(image) = &image {
        display.put(image.pixels(), (image.width(), image.height()), image.bounds());
    }
    display.show()?;
    // SAFETY: opened above
    if unsafe { nn_splash_leave(&mut display) } != 0 {
        return Err(format!("the picture does not stay: {}", std::io::Error::last_os_error()));
    }
    image.map(drop)
}

fn show_progress(settings: &Path, picture: &Path) -> Result<(), String> {
    // the picture is worth more than its colours
    let tint = Theme::load(settings).ok().and_then(|theme| Tint::of(&theme));
    // SAFETY: takes nothing
    unsafe { nn_splash_hurry() };
    let mut display = open(0, 0, 0.0)?;
    let image = display.load(picture, tint)?;
    let size = (image.width(), image.height());
    let (w, h) = (size.0 as usize, size.1 as usize);
    let mut updating = Updating::new(image, tint);
    let mut pixels = vec![0; w * h];

    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let values = std::io::stdin().lock().lines().map_while(Result::ok).filter_map(|line| line.trim().parse().ok());
        values.map(|value: i32| tell.send(value)).take_while(Result::is_ok).for_each(drop);
    });
    let begin = Instant::now();
    let mut is_shown = false;
    loop {
        let mut canvas = Canvas::new(&mut pixels, w, h, w);
        let now = begin.elapsed();
        let rest = updating.draw(&mut canvas, now);
        if let Some(part) = canvas.take_damage() {
            display.put(&pixels, size, part);
        }
        if !std::mem::replace(&mut is_shown, true) {
            display.show()?;
        }
        // drawing takes a good part of the time a frame has
        match told.recv_timeout((now + rest).saturating_sub(begin.elapsed())) {
            Ok(value) => {
                let mut canvas = Canvas::new(&mut pixels, w, h, w);
                updating.set(&mut canvas, value);
                if let Some(part) = canvas.take_damage() {
                    display.put(&pixels, size, part);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let done = match &args[..] {
        [option, settings, picture] if option.as_os_str() == "-p" => show_progress(settings, picture),
        [settings, picture] => show(settings, picture),
        _ => Err("[-p] <neutrino.conf> <picture>".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("neutrino-splash: {e}");
            ExitCode::FAILURE
        }
    }
}
