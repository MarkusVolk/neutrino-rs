//! What displays beside the TV set show: the one in the front of the box, and a picture frame that lcd4linux draws
//! (docs/displays.md).

use crate::logos;
use crate::state::display::{Logo, On, Panel};
use nn_config::{Settings, table};
use nn_ui::{Coloured, Image, Theme};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use std::{fs, io};

/// The volume stands in the front so long.
const VOLUME: Duration = Duration::from_secs(4);
/// Keys come in quick succession; the picture of a menu follows once it rests, and not too often.
const REST: Duration = Duration::from_millis(150);
const GAP: Duration = Duration::from_millis(300);
const DIR: &str = "/tmp/lcd";
/// The unit waits for it.
const READY: &str = "/tmp/.lcd4linux";
/// It is there while lcd4linux runs.
const RUNS: &str = "/run/lcd4linux.pid";
const UNIT: &str = "lcd4linux.service";
const LOGO_SIZE: (i32, i32) = (360, 216);

// --- the front of the box ---

/// A line of characters the kernel drives.
struct Front {
    message: PathBuf,
    chars: usize,
    colon: bool,
    shows: Option<String>,
    volume: Option<(u8, bool)>,
    volume_until: Option<Instant>,
}

fn entries(dir: impl AsRef<Path>) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path())
}

impl Front {
    fn find() -> Option<Self> {
        let is_line =
            |path: &PathBuf| path.file_name().and_then(OsStr::to_str).is_some_and(|n| n.starts_with("linedisp."));
        let devices = entries("/sys/bus").flat_map(|bus| entries(bus.join("devices")));
        let line = devices.flat_map(entries).find(|path| is_line(path) && path.join("message").exists())?;
        let chars = fs::read_to_string(line.join("num_chars")).ok().and_then(|text| text.trim().parse().ok());
        println!("[display] {}", line.display());
        Some(Self {
            colon: line.parent().is_some_and(|device| device.join("colon").exists()),
            message: line.join("message"),
            chars: chars.unwrap_or(8),
            shows: None,
            volume: None,
            volume_until: None,
        })
    }

    fn show(&mut self, on: &On, look: Look, now: Instant) {
        let volume = (on.volume, on.muted);
        if self.volume.replace(volume).is_some_and(|before| before != volume) {
            self.volume_until = Some(now + VOLUME);
        }
        self.volume_until = self.volume_until.filter(|until| *until > now && !on.standby);
        let text = front_text(on, self.chars, self.colon, self.volume_until.is_some(), look);
        if self.shows.as_ref() != Some(&text) {
            if let Err(e) = fs::write(&self.message, &text) {
                eprintln!("[display] {}: {e}", self.message.display());
            }
            self.shows = Some(text);
        }
    }
}

/// What the viewer wants to see in the front.
#[derive(Clone, Copy)]
struct Look {
    clock: bool,
    scroll: bool,
    /// Of a film, how far it is, instead of its title.
    place: bool,
}

fn front_text(on: &On, chars: usize, colon: bool, volume: bool, look: Look) -> String {
    let is_digits = chars < 5;
    let clock = || {
        let (hour, minute) = on.time;
        match is_digits {
            true if !colon => format!("{hour:02}{minute:02}"),
            true => format!("{hour:02}:{minute:02}"),
            false => format!("{:1$}{hour:02}:{minute:02}", "", (chars - 5) / 2),
        }
    };
    if on.standby {
        return if on.time_is_right { clock() } else { " ".into() };
    }
    if volume {
        return match (is_digits, on.muted) {
            (true, true) => " -0-".into(),
            (true, false) => format!("{:chars$}", on.volume),
            (false, true) => "Vol:MUTE".into(),
            (false, false) => format!("Vol:{:3}%", on.volume),
        };
    }
    if let Some(place) = on.place.filter(|_| on.menu.is_none() && (is_digits || look.place)) {
        let minutes = place.as_secs() / 60;
        let (hours, minutes, seconds) = (minutes / 60, minutes % 60, place.as_secs() % 60);
        return match is_digits {
            true if !colon => format!("{hours:02}{minutes:02}"),
            true => format!("{hours:02}:{minutes:02}"),
            false if chars < 7 => format!("{hours}:{minutes:02}"),
            false => format!("{hours}:{minutes:02}:{seconds:02}"),
        };
    }
    if is_digits {
        return if on.number > 0 && !look.clock { format!("{:chars$}", on.number) } else { clock() };
    }
    let text = match &on.menu {
        Some(menu) if !menu.is_empty() => menu,
        _ if look.clock && on.panel == Panel::Channel => return clock(),
        _ if on.title.is_empty() || on.panel == Panel::Channel => &on.service,
        _ => &on.title,
    };
    let text = plain(text);
    if look.scroll { text } else { text.chars().take(chars).collect() }
}

/// Such a display knows few letters.
fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            'Ä' => out.push('A'),
            'ä' => out.push('a'),
            'Ö' => out.push('O'),
            'ö' => out.push('o'),
            'Ü' => out.push('U'),
            'ü' => out.push('u'),
            'ß' => out.push_str("ss"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

// --- the picture frame ---

/// Its kind and size, by the number in the settings.
fn frame(number: i64) -> (&'static str, (usize, usize)) {
    match number {
        1 => ("Samsung", (800, 480)),
        2 => ("Samsung", (800, 600)),
        3 => ("Samsung", (1024, 600)),
        4 => ("VUSolo4K", (480, 320)),
        5 => ("PNG", (800, 480)),
        6 => ("PNG", (800, 600)),
        7 => ("PNG", (1024, 600)),
        _ => ("Pearl", (320, 240)),
    }
}

/// How bright it can be.
pub fn most_bright(number: i64) -> i64 {
    if frame(number).0 == "Pearl" { 7 } else { 10 }
}

fn layout(settings: &Settings, on: &On) -> String {
    let (kind, (w, h)) = frame(settings.get(table::LCD4L_DISPLAY_TYPE));
    let style = match settings.get(table::LCD4L_SKIN) {
        0 => "standard".to_owned(),
        100 => "user".into(),
        own => format!("user{own:02}"),
    };
    let mode = match on.panel {
        _ if on.standby => "standby",
        Panel::Channel if on.radio && settings.get(table::LCD4L_SKIN_RADIO) => "radio",
        _ => "normal",
    };
    format!("{kind}\n{w}x{h}\n{style}\n{mode}")
}

/// As lcd4linux reads it: red, green, blue, opacity.
fn colour(argb: u32) -> String {
    format!("{:08x}", argb.rotate_left(8))
}

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

fn turned_on(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// Latin-1 for what is in it, the letters below for some more, UTF-8 for the rest.
fn converted(text: &str, is_pearl: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for c in text.chars() {
        match c {
            'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü' => out.push(c as u8),
            'ß' if is_pearl => out.push(0xe2),
            'Ą' => out.push(b'A'),
            'ą' => out.push(b'a'),
            'Ć' => out.push(b'C'),
            'ć' => out.push(b'c'),
            'Ę' => out.push(b'E'),
            'ę' | 'é' => out.push(b'e'),
            'Ł' => out.push(b'L'),
            'ł' => out.push(b'l'),
            'Ń' => out.push(b'N'),
            'ń' => out.push(b'n'),
            'Ó' => out.push(b'O'),
            'ó' => out.push(b'o'),
            'Ś' => out.push(b'S'),
            'ś' => out.push(b's'),
            'Ź' | 'Ż' => out.push(b'Z'),
            'ź' | 'ż' => out.push(b'z'),
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

/// The files the configuration of lcd4linux reads, but for the pictures.
fn files(on: &On, settings: &Settings, theme: &Theme) -> Vec<(&'static str, Vec<u8>)> {
    let converts = settings.get(table::LCD4L_CONVERT);
    let is_pearl = settings.get(table::LCD4L_DISPLAY_TYPE) == 0;
    let text = |text: &str, converts: bool| if converts { converted(text, is_pearl) } else { text.into() };
    let (bright, dark) = (settings.get(table::LCD4L_BRIGHTNESS), settings.get(table::LCD4L_BRIGHTNESS_STANDBY));
    let ink = theme.infobar_text;
    let size = on.size.map_or("0x0".into(), |(w, h)| format!("{w}x{}", if h == 1088 { 1080 } else { h }));
    let aspect = if on.size.is_none() {
        "n/a"
    } else if on.is_wide {
        "16:9"
    } else {
        "4:3"
    };
    let [strength, quality] = on.signal.unwrap_or_default();
    let mut files: Vec<(&'static str, Vec<u8>)> = vec![
        ("service", text(&on.service, true)),
        ("event", text(&format!("{}\n{}\n", on.title, on.next), converts)),
        ("info1", text(&on.about, converts)),
        ("info2", text(&on.description, converts)),
    ];
    let mut put = |name, text: String| files.push((name, text.into_bytes()));
    put("font", format!("{}\n{}", settings.get(table::FONT_FILE), settings.get(table::FONT_FILE_MONOSPACE)));
    put("fgcolor", colour(ink));
    put("bgcolor", colour(theme.infobar[0]));
    // here the last number is how much shines through
    put("fcolor1", colour(ink ^ 0xff00_0000));
    let coloured = if theme.coloured_in_infobar == Coloured::None { ink } else { theme.coloured_event_text };
    put("fcolor2", colour(coloured ^ 0xff00_0000));
    put("pbcolor", colour(theme.selected[0]));
    put("brightness", if on.standby { dark } else { bright }.to_string());
    put("brightness_standby", dark.to_string());
    put("resolution", size);
    put("aspectratio", aspect.into());
    put("videotext", yes(on.teletext).into());
    put("radiotext", yes(on.radio_text).into());
    put("dolbydigital", on.dolby.into());
    put("tuner", on.tuner.to_string());
    put("tuner_sig", strength.to_string());
    put("tuner_snr", quality.to_string());
    put("tuner_ber", "0".into());
    put("volume", on.volume.to_string());
    put("mode_rec", format!("{}\n{}", turned_on(on.recordings > 0), on.recordings));
    put("mode_tshift", turned_on(on.shifted).into());
    put("mode_timer", turned_on(on.timers).into());
    put("mode_cam", "off".into());
    put("channelnr", on.number.to_string());
    put("progress", on.progress.to_string());
    put("duration", on.duration.clone());
    put("start", on.start.clone());
    put("end", on.end.clone());
    files
}

enum Job {
    /// The files, the layout, the logo; and the text of the menu that is open.
    Show {
        files: Vec<(&'static str, Vec<u8>)>,
        layout: String,
        logo: Logo,
        dirs: Vec<PathBuf>,
        menu: Option<Vec<u8>>,
    },
    /// The picture of the menu, for a frame of this size; None: it is closed.
    Menu(Option<Image>, (usize, usize)),
    Stop(Sender<()>),
}

/// Writes for lcd4linux beside the main loop, as pictures take their time.
#[derive(Default)]
struct Writer {
    written: HashMap<&'static str, Vec<u8>>,
    layout: String,
    logo: Option<Logo>,
    logos: u32,
    icons: PathBuf,
}

fn control(what: &str) {
    match Command::new("systemctl").args(["--no-block", what, UNIT]).status() {
        Ok(done) if done.success() => {}
        Ok(done) => eprintln!("[display] {what} {UNIT}: {done}"),
        Err(e) => eprintln!("[display] systemctl: {e}"),
    }
}

/// The whole picture as large as it fits.
fn fitted(image: Image, (w, h): (usize, usize)) -> Image {
    let (iw, ih) = (image.width() as usize, image.height() as usize);
    if (iw <= w && ih <= h) || iw == 0 || ih == 0 {
        return image;
    }
    let (fw, fh) = if iw * h > ih * w { (w, ih * w / iw) } else { (iw * h / ih, h) };
    image.scaled(fw.max(1), fh.max(1))
}

/// In the middle of a black one.
fn on_black(image: &Image, (w, h): (usize, usize)) -> Image {
    let mut pixels = vec![0xff00_0000; w * h];
    let (iw, ih) = (image.width() as usize, image.height() as usize);
    let (x, y) = (w.saturating_sub(iw) / 2, h.saturating_sub(ih) / 2);
    for (from, to) in image.pixels().chunks(iw.max(1)).zip(pixels.chunks_mut(w).skip(y)) {
        for (from, to) in from.iter().zip(&mut to[x..]) {
            *to = nn_ui::canvas::over(0xff00_0000, *from);
        }
    }
    Image::new(w, h, pixels)
}

impl Writer {
    fn run(mut self, inbox: Receiver<Job>) {
        for job in inbox {
            let done = match job {
                Job::Show { files, layout, logo, dirs, menu } => self.show(files, layout, logo, &dirs, menu),
                Job::Menu(image, size) => self.menu(image, size),
                Job::Stop(done) => {
                    control("stop");
                    let _ = done.send(());
                    return;
                }
            };
            if let Err(e) = done {
                eprintln!("[display] {DIR}: {e}");
            }
        }
    }

    fn put(&mut self, name: &'static str, mut text: Vec<u8>) -> io::Result<()> {
        text.push(b'\n');
        if self.written.get(name) != Some(&text) {
            fs::write(Path::new(DIR).join(name), &text)?;
            self.written.insert(name, text);
        }
        Ok(())
    }

    fn show(
        &mut self,
        files: Vec<(&'static str, Vec<u8>)>,
        layout: String,
        logo: Logo,
        dirs: &[PathBuf],
        menu: Option<Vec<u8>>,
    ) -> io::Result<()> {
        if self.layout.is_empty() {
            fs::create_dir_all(DIR)?;
            Image::new(1, 1, vec![0]).write_png(fs::File::create(Path::new(DIR).join("menu-none.png"))?)?;
        }
        for (name, text) in files {
            self.put(name, text)?;
        }
        if self.logo.as_ref() != Some(&logo) {
            self.show_logo(&logo, dirs)?;
            self.logo = Some(logo);
        }
        match menu {
            Some(text) => self.put("menu", text)?,
            None if self.written.remove("menu").is_some() => remove("menu")?,
            None => {}
        }
        if self.layout != layout {
            self.put("layout", layout.clone().into())?;
            fs::write(READY, "\n")?;
            // it reads the layout only when it starts
            control(if self.layout.is_empty() { "start" } else { "restart" });
            self.layout = layout;
        }
        Ok(())
    }

    /// lcd4linux knows PNG only and reads a file again when it has another name.
    fn show_logo(&mut self, logo: &Logo, dirs: &[PathBuf]) -> io::Result<()> {
        let path = match logo {
            Logo::None => None,
            Logo::Channel(name, id) => logos::find_named(dirs, name, Some(*id)),
            Logo::Library(name, plays) => {
                logos::find_named(dirs, name, None).or_else(|| plays.then(|| self.icons.join("play.svg")))
            }
            Logo::Icon(name) => Some(self.icons.join(format!("{name}.svg"))),
        };
        let image = path.and_then(|path| match nn_pictures::load(&path, LOGO_SIZE) {
            Ok(image) => Some(image),
            Err(e) => {
                eprintln!("[display] {}: {e}", path.display());
                None
            }
        });
        let Some(image) = image else {
            self.put("mode_logo", "0".into())?;
            return self.put("logo", format!("{DIR}/menu-none.png").into());
        };
        self.logos += 1;
        let file = format!("{DIR}/logo-{}.png", self.logos % 2);
        image.write_png(io::BufWriter::new(fs::File::create(&file)?))?;
        self.put("logo", file.into())?;
        self.put("mode_logo", "1".into())
    }

    fn menu(&mut self, image: Option<Image>, size: (usize, usize)) -> io::Result<()> {
        let Some(image) = image else { return remove("menu.png") };
        let path = Path::new(DIR).join("menu.png");
        // it may be read while it is written
        let new = path.with_extension("new");
        on_black(&fitted(image, size), size).write_png(io::BufWriter::new(fs::File::create(&new)?))?;
        fs::rename(new, path)
    }
}

fn remove(name: &str) -> io::Result<()> {
    match fs::remove_file(Path::new(DIR).join(name)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The part of the screen with something on it.
fn seen((pixels, width, height, stride): (&[u32], usize, usize, usize)) -> Option<Image> {
    let part = crate::remote::picture::shown((pixels, width, height, stride))?;
    let rows = pixels.chunks(stride).skip(part.y).take(part.height);
    let cut = rows.flat_map(|row| &row[part.x..part.x + part.width]).copied().collect();
    Some(Image::new(part.width, part.height, cut))
}

struct Frame {
    jobs: Sender<Job>,
    /// When the OSD was drawn last, unless its picture was taken already.
    drawn: Option<Instant>,
    taken: Option<Instant>,
    has_picture: bool,
    sum: u64,
}

// --- both ---

#[derive(Default)]
pub struct Displays {
    front: Option<Front>,
    frame: Option<Frame>,
    icons: PathBuf,
}

impl Displays {
    pub fn new(icons: PathBuf) -> Self {
        Self { front: Front::find(), frame: None, icons }
    }

    /// How many characters the front has, None without one.
    pub fn front(&self) -> Option<usize> {
        self.front.as_ref().map(|front| front.chars)
    }

    pub fn are_there(&self, settings: &Settings) -> bool {
        self.front.is_some() || self.frame.is_some() || wants_frame(settings)
    }

    pub fn show(&mut self, on: &On, settings: &Settings, theme: &Theme) {
        if let Some(front) = &mut self.front {
            let look = Look {
                clock: settings.get(table::LCD_INFO_LINE) == 1,
                scroll: settings.get(table::LCD_SCROLL),
                place: settings.get(table::MOVIEPLAYER_DISPLAY_PLAYTIME),
            };
            front.show(on, look, Instant::now());
        }
        if !wants_frame(settings) {
            return self.stop_frame();
        }
        if self.frame.is_none() {
            let (jobs, inbox) = channel();
            let writer = Writer { icons: self.icons.clone(), ..Writer::default() };
            if let Err(e) = std::thread::Builder::new().name("lcd4linux".into()).spawn(move || writer.run(inbox)) {
                eprintln!("[display] {e}");
                return;
            }
            self.frame = Some(Frame { jobs, drawn: None, taken: None, has_picture: true, sum: 0 });
        }
        let Some(frame) = &mut self.frame else { return };
        let mut dirs = vec![PathBuf::from(settings.get(table::LCD4L_LOGODIR))];
        dirs.extend(logos::folders(settings));
        dirs.retain(|dir| !dir.as_os_str().is_empty());
        let menu = on.menu.as_deref().map(|text| match settings.get(table::LCD4L_CONVERT) {
            true => converted(text, settings.get(table::LCD4L_DISPLAY_TYPE) == 0),
            false => text.into(),
        });
        if menu.is_none() && std::mem::take(&mut frame.has_picture) {
            frame.sum = 0;
            let _ = frame.jobs.send(Job::Menu(None, (0, 0)));
        }
        let files = files(on, settings, theme);
        let _ = frame.jobs.send(Job::Show { files, layout: layout(settings, on), logo: on.logo.clone(), dirs, menu });
    }

    pub fn drawn(&mut self) {
        if let Some(frame) = &mut self.frame {
            frame.drawn = Some(Instant::now());
        }
    }

    /// When it has to be looked at again.
    pub fn deadline(&self) -> Option<Instant> {
        let volume = self.front.as_ref().and_then(|front| front.volume_until);
        [volume, self.frame.as_ref().and_then(Frame::due)].into_iter().flatten().min()
    }

    /// Takes the picture of a menu for the frame once it rests.
    pub fn look(&mut self, is_menu: bool, settings: &Settings, osd: (&[u32], usize, usize, usize)) {
        let Some(frame) = &mut self.frame else { return };
        if frame.due().is_none_or(|at| at > Instant::now()) {
            return;
        }
        frame.drawn = None;
        if !is_menu || !Path::new(RUNS).exists() {
            return;
        }
        let Some(image) = seen(osd) else { return };
        frame.taken = Some(Instant::now());
        // a clock may have been drawn, or nothing new
        let sum = image
            .pixels()
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |sum, pixel| (sum ^ u64::from(*pixel)).wrapping_mul(0x0100_0000_01b3));
        if frame.has_picture && std::mem::replace(&mut frame.sum, sum) == sum {
            return;
        }
        frame.sum = sum;
        frame.has_picture = true;
        let size = self::frame(settings.get(table::LCD4L_DISPLAY_TYPE)).1;
        let _ = frame.jobs.send(Job::Menu(Some(image), size));
    }

    fn stop_frame(&mut self) {
        let Some(frame) = self.frame.take() else { return };
        let (done, ended) = channel();
        if frame.jobs.send(Job::Stop(done)).is_ok() {
            let _ = ended.recv_timeout(Duration::from_secs(3));
        }
    }

    /// The program ends.
    pub fn stop(&mut self) {
        self.stop_frame();
        if let Some(front) = &self.front {
            let _ = fs::write(&front.message, " ");
        }
    }
}

impl Frame {
    fn due(&self) -> Option<Instant> {
        let rested = self.drawn? + REST;
        Some(self.taken.map_or(rested, |taken| rested.max(taken + GAP)))
    }
}

pub fn has_lcd4linux() -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("lcd4linux").is_file()))
}

fn wants_frame(settings: &Settings) -> bool {
    settings.get(table::LCD4L_SUPPORT) != 0 && nn_hal::is_root() && has_lcd4linux()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Look = Look { clock: false, scroll: true, place: false };

    fn channel_on() -> On {
        let title = "Löwen & Bären".to_owned();
        On { service: "Über TV".into(), number: 17, title, time: (8, 5), time_is_right: true, ..On::default() }
    }

    #[test]
    fn four_digits() {
        let mut on = channel_on();
        let text = |on: &On, volume, clock| front_text(on, 4, true, volume, Look { clock, ..LOOK });
        assert_eq!(text(&on, false, false), "  17");
        assert_eq!(text(&on, false, true), "08:05");
        on.volume = 30;
        assert_eq!(text(&on, true, false), "  30");
        on.muted = true;
        assert_eq!(text(&on, true, false), " -0-");
        on.menu = Some("Settings".into());
        assert_eq!(text(&on, false, false), "  17");
        on.standby = true;
        assert_eq!(text(&on, true, false), "08:05");
        assert_eq!(front_text(&on, 4, false, false, LOOK), "0805");
    }

    #[test]
    fn a_line_of_text() {
        let mut on = channel_on();
        assert_eq!(front_text(&on, 8, false, false, LOOK), "Uber TV");
        assert_eq!(front_text(&on, 4 + 1, false, false, Look { scroll: false, ..LOOK }), "Uber ");
        assert_eq!(front_text(&on, 9, false, false, Look { clock: true, ..LOOK }), "  08:05");
        let film =
            On { panel: Panel::Film, title: "Film".into(), place: Some(Duration::from_secs(3725)), ..on.clone() };
        let shown = |chars, place| front_text(&film, chars, false, false, Look { place, ..LOOK });
        assert_eq!(
            [shown(4, false), shown(6, true), shown(16, true), shown(16, false)],
            ["0102", "1:02", "1:02:05", "Film"]
        );
        on.panel = Panel::Film;
        assert_eq!(front_text(&on, 8, false, false, LOOK), "Lowen & Baren");
        on.menu = Some("Settings".into());
        assert_eq!(front_text(&on, 8, false, false, LOOK), "Settings");
    }

    #[test]
    fn letters_and_colours() {
        assert_eq!(converted("Tür ß é", false), b"T\xfcr \xc3\x9f e");
        assert_eq!(converted("ß", true), [0xe2]);
        assert_eq!(colour(0xcc3f_8cff), "3f8cffcc");
    }

    #[test]
    fn menu_fits_the_frame() {
        let image = fitted(Image::new(1000, 200, vec![0x80ff_ffff; 200_000]), (320, 240));
        assert_eq!((image.width(), image.height()), (320, 64));
        let frame = on_black(&image, (320, 240));
        let row = |y: usize| frame.pixels()[y * 320 + 5];
        assert_eq!((row(0), row(239)), (0xff00_0000, 0xff00_0000));
        assert!((0x70..0x90).contains(&(row(120) & 0xff)));
        assert_eq!(seen((&[0, 0, 0, 0, 5 << 24, 0], 2, 2, 3)).unwrap().pixels(), [5 << 24]);
    }
}
