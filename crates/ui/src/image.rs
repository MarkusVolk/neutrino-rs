//! Pictures in memory, PNG files and the icons.

use crate::Rect;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{self, BufRead, Seek, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// An ARGB picture with straight alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    w: usize,
    h: usize,
    pixels: Vec<u32>,
}

impl Image {
    /// Panics if the number of pixels is not `w * h`.
    pub fn new(w: usize, h: usize, pixels: Vec<u32>) -> Self {
        assert_eq!(pixels.len(), w * h);
        Self { w, h, pixels }
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub fn width(&self) -> i32 {
        self.w as i32
    }

    pub fn height(&self) -> i32 {
        self.h as i32
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w as i32, self.h as i32)
    }

    /// What is not black, or nearly so: some colour is more than that.
    pub(crate) fn seen(&self, than: u8) -> Rect {
        let is_seen = |c: &u32| c.to_be_bytes()[1..].iter().any(|c| *c > than);
        (0..self.height()).fold(Rect::default(), |seen, y| {
            let row = self.line(y);
            match (row.iter().position(is_seen), row.iter().rposition(is_seen)) {
                (Some(from), Some(to)) => seen.union(&Rect::new(from as i32, y, (to - from) as i32 + 1, 1)),
                _ => seen,
            }
        })
    }

    pub(crate) fn line(&self, y: i32) -> &[u32] {
        let y = y as usize * self.w;
        &self.pixels[y..y + self.w]
    }

    pub fn load_png(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::read_png(io::BufReader::new(std::fs::File::open(path)?))
    }

    pub fn read_png(from: impl BufRead + Seek) -> io::Result<Self> {
        let mut decoder = png::Decoder::new(from);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info()?;
        let size = reader.output_buffer_size();
        let mut buf = vec![0; size.ok_or(io::ErrorKind::FileTooLarge)?];
        let info = reader.next_frame(&mut buf)?;
        let bytes = &buf[..info.buffer_size()];
        let argb = |a: u8, r: u8, g: u8, b: u8| u32::from_be_bytes([a, r, g, b]);
        let n = info.color_type.samples();
        let pixels = bytes.chunks_exact(n).map(|p| match *p {
            [v] => argb(255, v, v, v),
            [v, a] => argb(a, v, v, v),
            [r, g, b] => argb(255, r, g, b),
            [r, g, b, a] => argb(a, r, g, b),
            _ => 0,
        });
        Ok(Self::new(info.width as usize, info.height as usize, pixels.collect()))
    }

    pub fn write_png(&self, to: impl Write) -> io::Result<()> {
        let mut encoder = png::Encoder::new(to, self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgba);
        let bytes: Vec<u8> = self.pixels.iter().flat_map(|p| p.rotate_left(8).to_be_bytes()).collect();
        encoder.write_header()?.write_image_data(&bytes)?;
        Ok(())
    }

    /// Scaled to another size, each pixel the mean of the area it stands for.
    pub fn scaled(&self, w: usize, h: usize) -> Self {
        if (w, h) == (self.w, self.h) || self.pixels.is_empty() {
            return self.clone();
        }
        let area = |i: usize, to: usize, from: usize| {
            let start = i * from / to;
            start..((i + 1) * from).div_ceil(to).max(start + 1)
        };
        // the share of a source pixel in the area, in 1/to
        let share =
            |s: usize, i: usize, to: usize, from: usize| ((s + 1) * to).min((i + 1) * from) - (s * to).max(i * from);
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut all) = ([0u64; 4], 0);
                for sy in area(y, h, self.h) {
                    for sx in area(x, w, self.w) {
                        let part = (share(sx, x, w, self.w) * share(sy, y, h, self.h)) as u64;
                        let p = self.pixels[sy * self.w + sx].to_be_bytes().map(u64::from);
                        all += part;
                        sum[0] += p[0] * part;
                        for i in 1..4 {
                            sum[i] += p[i] * p[0] * part;
                        }
                    }
                }
                let a = sum[0].max(1);
                let ch = |i: usize| ((sum[i] + a / 2) / a) as u8;
                let alpha = ((sum[0] + all / 2) / all) as u8;
                pixels.push(u32::from_be_bytes([alpha, ch(1), ch(2), ch(3)]));
            }
        }
        Self::new(w, h, pixels)
    }
}

macro_rules! built_in {
    ($($name:literal),*) => {
        &[$(($name, include_bytes!(concat!("../assets/", $name, ".png")))),*]
    };
}

#[rustfmt::skip]
const BUILT_IN: &[(&str, &[u8])] = built_in!(
    "0", "0_inactive", "1", "1_inactive", "2", "2_inactive", "3", "3_inactive", "4", "4_inactive",
    "5", "5_inactive", "6", "6_inactive", "7", "7_inactive", "8", "8_inactive", "9", "9_inactive",
    "btn_blue", "btn_blue_inactive", "btn_green", "btn_green_inactive", "btn_red", "btn_red_inactive",
    "btn_yellow", "btn_yellow_inactive", "down", "edit", "games", "hint_default", "home", "info",
    "information", "left", "longpress", "marker_record", "marker_record_gray", "marker_warning", "marker_zap",
    "menu", "mp_b-skip", "mp_f-skip", "mp_pause", "mp_play", "ok", "right", "up"
);

/// Name and height, and `None` for an icon that is not there.
type Loaded = HashMap<(String, usize), Option<Rc<Image>>>;

/// Reads a file as large as it can be within a size.
pub type Load = fn(&Path, (i32, i32), Inks) -> io::Result<Image>;

/// The colours that drawn icons take from the theme: those of text, of inactive text and of a switch that is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inks {
    pub text: u32,
    pub inactive: u32,
    pub switch: u32,
    pub inactive_switch: u32,
}

impl Default for Inks {
    fn default() -> Self {
        Self { text: 0xffe8_eaee, inactive: 0xff8f_96a1, switch: 0xff6e_a57c, inactive_switch: 0xff4d_6b56 }
    }
}

/// Icons by name or path: those of the folders, else the built-in ones. Each is
/// kept in the sizes it was asked for.
#[derive(Default)]
pub struct Icons {
    dirs: Vec<PathBuf>,
    load: Option<Load>,
    inks: Cell<Inks>,
    cache: RefCell<Loaded>,
}

/// No icon is wider than so many times its height.
const WIDEST: i32 = 8;

impl Icons {
    /// The first folder with an icon counts.
    pub fn new(dirs: Vec<PathBuf>, load: Load) -> Self {
        Self { dirs, load: Some(load), ..Self::default() }
    }

    pub fn set_inks(&self, inks: Inks) {
        if self.inks.replace(inks) != inks {
            self.cache.borrow_mut().clear();
        }
    }

    /// The icon scaled to a height, its proportions kept.
    pub fn get(&self, name: &str, height: i32) -> Option<Rc<Image>> {
        let h = usize::try_from(height).ok().filter(|&h| h > 0)?;
        let mut cache = self.cache.borrow_mut();
        cache
            .entry((name.to_owned(), h))
            .or_insert_with(|| {
                let image = self.read(name, height)?;
                let w = (image.w * h + image.h / 2) / image.h.max(1);
                Some(Rc::new(image.scaled(w.max(1), h)))
            })
            .clone()
    }

    fn read(&self, name: &str, height: i32) -> Option<Image> {
        let named = self.dirs.iter().flat_map(|dir| ["svg", "png"].map(|ending| dir.join(format!("{name}.{ending}"))));
        let mut files = named.chain(Some(PathBuf::from(name)).filter(|path| path.is_absolute()));
        let file = files.find(|file| file.is_file()).zip(self.load);
        file.and_then(|(file, load)| load(&file, (height.saturating_mul(WIDEST), height), self.inks.get()).ok())
            .or_else(|| {
                let (_, bytes) = BUILT_IN.iter().find(|(n, _)| *n == name)?;
                Image::read_png(io::Cursor::new(bytes)).ok()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_there_and_back() {
        let img = Image::new(2, 2, vec![0xff01_0203, 0x8004_0506, 0, 0x7fff_ffff]);
        let mut file = Vec::new();
        img.write_png(&mut file).unwrap();
        assert_eq!(Image::read_png(io::Cursor::new(&file)).unwrap(), img);
        file.truncate(40);
        assert!(Image::read_png(io::Cursor::new(&file)).is_err());
    }

    #[test]
    fn scaling_weighs_by_alpha() {
        let img = Image::new(2, 1, vec![0xff40_4040, 0x00ff_ffff]);
        assert_eq!(img.scaled(1, 1).pixels, [0x8040_4040]);
        assert_eq!(img.scaled(4, 2).pixels[..2], [0xff40_4040; 2]);
        let even = Image::new(5, 5, vec![0xff11_2233; 25]);
        assert!(even.scaled(3, 7).pixels.iter().all(|&p| p == 0xff11_2233));
    }

    #[test]
    fn built_in_icons() {
        let icons = Icons::default();
        for (name, _) in BUILT_IN {
            assert_eq!(icons.get(name, 20).unwrap().height(), 20, "{name}");
        }
        assert!(icons.get("nope", 20).is_none());
        let dir = std::env::temp_dir().join(format!("nn-ui-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok.svg"), "").unwrap();
        let own = Icons::new(vec![dir.join("none"), dir.clone()], |_, (_, h), inks| {
            Ok(Image::new(1, h as usize, vec![inks.text; 20]))
        });
        let path = dir.join("ok.svg").display().to_string();
        assert_eq!((own.get("ok", 20).unwrap().width(), own.get(&path, 20).unwrap().width()), (1, 1));
        assert_eq!(own.get("up", 20), icons.get("up", 20));
        own.set_inks(Inks { text: 0xff00_0001, ..Inks::default() });
        assert_eq!(own.get("ok", 20).unwrap().pixels[0], 0xff00_0001);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(icons.get("ok", 0).is_none());
        assert!(Rc::ptr_eq(&icons.get("ok", 20).unwrap(), &icons.get("ok", 20).unwrap()));
    }
}
