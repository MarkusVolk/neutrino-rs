//! Fonts, glyph cache and lines of text.

use crate::Canvas;
use crate::canvas::{Ink, Mask};
use crate::outline::Outline;
use crate::style::{Sizes, Text};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The bytes of a font file that is known to be good. Looking at its tables
/// costs next to nothing, so that is done for each glyph.
struct Font(Vec<u8>);

impl Font {
    fn new(bytes: Vec<u8>) -> io::Result<Self> {
        ttf_parser::Face::parse(&bytes, 0).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Self(bytes))
    }

    fn glyph(&self, c: char, size: (f32, f32)) -> Option<Glyph> {
        let face = ttf_parser::Face::parse(&self.0, 0).ok()?;
        let id = face.glyph_index(c)?;
        let units = face.units_per_em() as f32;
        let mut outline = Outline::new((size.0 / units, size.1 / units));
        // none for a space
        face.outline_glyph(id, &mut outline);
        let (mask, left, top) = outline.mask();
        let advance = face.glyph_hor_advance(id).unwrap_or(0) as f32 * size.0 / units;
        Some(Glyph { left, top: -top, advance: advance.round() as i32 + 1, mask })
    }
}

/// A font file with others behind it for the characters it lacks. Those are
/// read when one is needed, as they tend to be large.
struct Source {
    main: Font,
    fallbacks: Vec<(PathBuf, OnceCell<Option<Font>>)>,
}

impl Source {
    fn glyph(&self, c: char, size: (f32, f32)) -> Option<Glyph> {
        self.main.glyph(c, size).or_else(|| {
            self.fallbacks.iter().find_map(|(path, font)| {
                font.get_or_init(|| Font::new(std::fs::read(path).ok()?).ok()).as_ref()?.glyph(c, size)
            })
        })
    }
}

/// The faces of a font by size and weight, each made once.
pub struct Fonts {
    source: RefCell<Rc<Source>>,
    /// The file that was loaded first, and the one that is in use.
    first: PathBuf,
    file: RefCell<PathBuf>,
    sizes: Cell<Sizes>,
    /// Width and height of the letters in percent.
    zoom: Cell<(i32, i32)>,
    faces: RefCell<HashMap<(u16, bool), Rc<Face>>>,
}

impl Fonts {
    pub fn load(path: impl AsRef<Path>, fallbacks: &[PathBuf]) -> io::Result<Self> {
        let path = path.as_ref();
        let fonts = Self::from_bytes(std::fs::read(path)?, fallbacks)?;
        Ok(Self { first: path.into(), file: RefCell::new(path.into()), ..fonts })
    }

    pub fn from_bytes(bytes: Vec<u8>, fallbacks: &[PathBuf]) -> io::Result<Self> {
        let fallbacks = fallbacks.iter().map(|p| (p.clone(), OnceCell::new()));
        Ok(Self {
            source: RefCell::new(Rc::new(Source { main: Font::new(bytes)?, fallbacks: fallbacks.collect() })),
            first: PathBuf::new(),
            file: RefCell::default(),
            sizes: Cell::default(),
            zoom: Cell::new((100, 100)),
            faces: RefCell::default(),
        })
    }

    /// Another font, or the first one again; the fallbacks are the same. Faces that are in use stay as they are.
    pub fn change(&self, path: Option<&Path>) -> io::Result<()> {
        let path = path.unwrap_or(&self.first);
        if *self.file.borrow() == path {
            return Ok(());
        }
        let main = Font::new(std::fs::read(path)?)?;
        let fallbacks =
            self.source.borrow().fallbacks.iter().map(|(path, _)| (path.clone(), OnceCell::new())).collect();
        path.clone_into(&mut self.file.borrow_mut());
        *self.source.borrow_mut() = Rc::new(Source { main, fallbacks });
        self.faces.borrow_mut().clear();
        Ok(())
    }

    /// The sizes for the faces from now on, and the width and height of all letters in percent.
    pub fn resize(&self, sizes: Sizes, zoom: (i32, i32)) {
        let zoom = (zoom.0.clamp(50, 200), zoom.1.clamp(50, 200));
        self.sizes.set(sizes);
        if self.zoom.replace(zoom) != zoom {
            self.faces.borrow_mut().clear();
        }
    }

    pub(crate) fn size_of(&self, text: Text) -> i32 {
        self.sizes.get().of(text)
    }

    pub fn face(&self, size: i32, bold: bool) -> Rc<Face> {
        let size = size.clamp(1, 500) as u16;
        let mut faces = self.faces.borrow_mut();
        let (wide, high) = self.zoom.get();
        let of = |percent: i32| f32::from(size) * percent as f32 / 100.0;
        let new = || Rc::new(Face::new(self.source.borrow().clone(), (of(wide), of(high)), bold));
        faces.entry((size, bold)).or_insert_with(new).clone()
    }
}

/// Letters that fill cells of equal size, as teletext has them.
pub struct CellFont(Vec<Font>);

impl CellFont {
    /// The first font should have letters of equal width; the others help out.
    pub fn load(paths: &[PathBuf]) -> io::Result<Self> {
        let mut fonts = Vec::new();
        for path in paths {
            match std::fs::read(path).and_then(Font::new) {
                Ok(font) => fonts.push(font),
                Err(e) if path == &paths[paths.len() - 1] && fonts.is_empty() => return Err(e),
                Err(_) => {}
            }
        }
        Ok(Self(fonts))
    }

    /// How wide a cell of this height is to be for the first font.
    pub fn width(&self, height: usize) -> usize {
        let width = |font: &Font| {
            let face = ttf_parser::Face::parse(&font.0, 0).ok()?;
            let advance = face.glyph_hor_advance(face.glyph_index('0')?)?;
            Some((height as f32 * f32::from(advance) / f32::from(face.height().max(1))).round() as usize)
        };
        self.0.first().and_then(width).unwrap_or(height / 2)
    }

    /// Fills `cover`, `width` by `height` bytes in rows, with the share of the letter in each pixel.
    pub fn draw(&self, letter: char, width: usize, height: usize, cover: &mut [u8]) -> bool {
        let draw = |font: &Font| {
            let face = ttf_parser::Face::parse(&font.0, 0).ok()?;
            let id = face.glyph_index(letter)?;
            let advance = |id| face.glyph_hor_advance(id).filter(|a| *a > 0).map(f32::from);
            // a font of symbols alone has no digits
            let usual = face.glyph_index('0').and_then(advance).or_else(|| advance(id))?;
            // a wider one is made to fit
            let across = width as f32 / advance(id).unwrap_or(usual).max(usual);
            let up = height as f32 / f32::from(face.height().max(1));
            let mut outline = Outline::new((across, up));
            face.outline_glyph(id, &mut outline);
            let (mask, left, top) = outline.mask();
            let top = top + (f32::from(face.ascender()) * up).round() as i32;
            for (y, line) in (top..).zip(mask.cover.chunks_exact(mask.w.max(1) as usize)) {
                for (x, &share) in (left..).zip(line) {
                    if (0..width as i32).contains(&x) && (0..height as i32).contains(&y) {
                        cover[y as usize * width + x as usize] = share;
                    }
                }
            }
            Some(())
        };
        self.0.iter().find_map(draw).is_some()
    }
}

struct Glyph {
    left: i32,
    /// Of the first line above the baseline.
    top: i32,
    advance: i32,
    mask: Mask,
}

/// Characters below this are found by index, the others by hash.
const DIRECT: usize = 0x250;
/// Some scripts have thousands of characters; the cache starts over then.
const OTHERS_MAX: usize = 1024;

#[derive(Default)]
struct Cache {
    direct: Vec<Option<Option<Rc<Glyph>>>>,
    others: HashMap<char, Option<Rc<Glyph>>>,
}

/// A font in one size and weight. Lines are as high as in the old Neutrino,
/// which measures them on the letters M and g.
pub struct Face {
    source: Rc<Source>,
    /// Width and height.
    size: (f32, f32),
    /// How many pixels bold text is wider; the fonts have no bold of their own.
    /// Less than in the old Neutrino, where the dots of an ä ran together.
    spread: usize,
    upper: i32,
    lower: i32,
    ascender: i32,
    cache: RefCell<Cache>,
}

impl Face {
    fn new(source: Rc<Source>, size: (f32, f32), bold: bool) -> Self {
        // a font without these letters still gets lines of a sensible height
        let of = |c| source.main.glyph(c, size);
        let (m_width, ascender) = of('M').map_or((size.0 as i32, size.1 as i32), |m| (m.mask.w, m.top));
        let (g_height, descender) = of('g').map_or((0, 0), |g| (g.mask.h, (g.mask.h - g.top).max(0)));
        let half_gap = (descender + 1) / 2;
        Self {
            source,
            size,
            spread: if bold { (m_width as usize / 14).max(1) } else { 0 },
            upper: half_gap + ascender + g_height / 7,
            lower: descender + half_gap - g_height / 10,
            ascender,
            cache: RefCell::new(Cache { direct: vec![None; DIRECT], others: HashMap::new() }),
        }
    }

    /// Of a line.
    pub fn height(&self) -> i32 {
        (self.upper + self.lower).max(1)
    }

    /// Of the digits, with a little room.
    pub fn digit_height(&self) -> i32 {
        self.ascender + 2
    }

    /// Where the baseline goes for a line centred in a box.
    pub fn baseline(&self, box_y: i32, box_height: i32) -> i32 {
        box_y + box_height - self.lower - (box_height - self.height()).max(0) / 2
    }

    fn glyph(&self, c: char) -> Option<Rc<Glyph>> {
        // a control character is an error of the caller, but no reason for a gap
        let c = if c.is_control() { ' ' } else { c };
        let mut cache = self.cache.borrow_mut();
        if let Some(slot) = cache.direct.get_mut(c as usize) {
            return slot.get_or_insert_with(|| self.render(c)).clone();
        }
        if cache.others.len() >= OTHERS_MAX {
            cache.others.clear();
        }
        let new = || self.render(c);
        cache.others.entry(c).or_insert_with(new).clone()
    }

    fn render(&self, c: char) -> Option<Rc<Glyph>> {
        let mut glyph = self.source.glyph(c, self.size)?;
        if self.spread > 0 && glyph.mask.w > 0 {
            glyph.mask = embolden(&glyph.mask, self.spread);
        }
        Some(Rc::new(glyph))
    }

    /// Of the text in one line. Characters no font has count nothing.
    pub fn width(&self, text: &str) -> i32 {
        text.chars().filter_map(|c| self.glyph(c)).map(|g| g.advance).sum()
    }

    /// How much of the text fits, with the sign for the rest.
    fn fit<'t>(&self, text: &'t str, max: i32) -> (&'t str, &'static str) {
        let dots = if self.glyph('…').is_some() { "…" } else { "..." };
        let room = max - self.width(dots);
        let (mut x, mut cut) = (0, 0);
        for (i, c) in text.char_indices() {
            let Some(g) = self.glyph(c) else { continue };
            x += g.advance;
            if x <= room {
                cut = i + c.len_utf8();
            }
            if x > max {
                return if room < 0 { ("", "") } else { (text[..cut].trim_end(), dots) };
            }
        }
        (text, "")
    }

    /// The text in lines no wider than `max`. A word that is wider is cut.
    pub fn wrap(&self, text: &str, max: i32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let (mut line, mut width) = (String::new(), 0);
            for word in paragraph.split_inclusive(' ') {
                // the space at the end may stick out
                if width > 0 && width + self.width(word.trim_end()) > max {
                    lines.push(std::mem::take(&mut line).trim_end().to_owned());
                    width = 0;
                }
                for c in word.chars() {
                    let w = self.glyph(c).map_or(0, |g| g.advance);
                    if width > 0 && width + w > max && c != ' ' {
                        lines.push(std::mem::take(&mut line));
                        width = 0;
                    }
                    line.push(c);
                    width += w;
                }
            }
            lines.push(line.trim_end().to_owned());
        }
        lines
    }

    /// Draws one line, shortened with an ellipsis if it is wider than `max`.
    /// Returns the width it took.
    pub fn draw(&self, canvas: &mut Canvas, x: i32, baseline: i32, max: i32, text: &str, color: u32) -> i32 {
        let (text, rest) = self.fit(text, max);
        let mut ink = Ink::new(color);
        let mut pen = x;
        for g in text.chars().chain(rest.chars()).filter_map(|c| self.glyph(c)) {
            canvas.stamp(&g.mask, pen + g.left, baseline - g.top, &mut ink);
            pen += g.advance;
        }
        pen - x
    }
}

/// Widens a glyph by smearing it to the right.
fn embolden(thin: &Mask, spread: usize) -> Mask {
    let w = thin.w as usize;
    let wide = w + spread;
    let mut cover = vec![0u8; wide * thin.h as usize];
    for (from, to) in thin.cover.chunks_exact(w).zip(cover.chunks_exact_mut(wide)) {
        for (x, &v) in from.iter().enumerate() {
            for t in &mut to[x..=x + spread] {
                *t = v.max(*t);
            }
        }
    }
    Mask { w: wide as i32, h: thin.h, cover: cover.into() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The font of the old Neutrino is not part of this repository.
    pub(crate) fn fonts() -> Option<Fonts> {
        let home = std::env::var_os("HOME")?;
        let dir = Path::new(&home).join("git/neutrino/data/fonts");
        let fonts = Fonts::load(dir.join("neutrino.ttf"), &[dir.join("UnDotum.ttf")]).ok();
        if fonts.is_none() {
            eprintln!("skipped: no font in {}", dir.display());
        }
        fonts
    }

    #[test]
    fn metrics_and_width() {
        let Some(fonts) = fonts() else { return };
        let f = fonts.face(20, true);
        assert!((18..32).contains(&f.height()), "{}", f.height());
        assert_eq!(f.width(""), 0);
        assert_eq!(f.width("ab"), f.width("a") + f.width("b"));
        assert!(f.width("ÄÖÜäöüß") > 0);
        assert!(Rc::ptr_eq(&f, &fonts.face(20, true)));
    }

    #[test]
    fn letters_can_be_stretched() {
        let Some(fonts) = fonts() else { return };
        let before = fonts.face(40, false);
        fonts.resize(Sizes::default(), (150, 100));
        let wide = fonts.face(40, false);
        assert_eq!(wide.height(), before.height());
        assert!(wide.width("Text") > before.width("Text") * 5 / 4);
        fonts.resize(Sizes::default(), (100, 150));
        assert!(fonts.face(40, false).height() > before.height() * 5 / 4);
        let mut sizes = Sizes::default();
        sizes.set(Text::Menu, 33);
        fonts.resize(sizes, (100, 100));
        assert_eq!((fonts.size_of(Text::Menu), fonts.size_of(Text::MenuFoot)), (33, 14));
        assert!(fonts.change(Some("/none".as_ref())).is_err());
    }

    #[test]
    fn fallback_and_missing() {
        let Some(fonts) = fonts() else { return };
        let f = fonts.face(20, false);
        assert!(f.width("한국") > 10, "from the fallback font");
        assert_eq!(f.width("\u{10fffd}"), 0);
        assert!(f.width("Жизнь Ελλάδα") > 50);
    }

    #[test]
    fn ellipsis() {
        let Some(fonts) = fonts() else { return };
        let f = fonts.face(20, false);
        let text = "Größer als der Platz";
        let full = f.width(text);
        assert_eq!(f.fit(text, full), (text, ""));
        for max in 0..full {
            let (t, dots) = f.fit(text, max);
            assert!(text.starts_with(t));
            assert!(f.width(t) + f.width(dots) <= max);
            assert!(!t.ends_with(' '));
        }
    }

    #[test]
    fn wrapping() {
        let Some(fonts) = fonts() else { return };
        let f = fonts.face(20, false);
        let text = "One two three\n\nfour  Donaudampfschifffahrt";
        assert_eq!(f.wrap(text, 10_000), ["One two three", "", "four  Donaudampfschifffahrt"]);
        assert!(f.wrap("", 100).is_empty());
        for max in [f.width("M"), 60, 100, 200] {
            let lines = f.wrap(text, max);
            assert!(lines.iter().all(|l| f.width(l) <= max), "{lines:?} in {max}");
            let letters = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(letters(&lines.concat()), letters(text));
        }
        assert_eq!(f.wrap("One two", f.width("One two") - 1), ["One", "two"]);
        // too narrow for anything, but it ends
        assert_eq!(f.wrap("ab", 0), ["a", "b"]);
    }

    #[test]
    fn drawing_stays_in_the_line() {
        let Some(fonts) = fonts() else { return };
        for bold in [false, true] {
            let f = fonts.face(20, bold);
            let h = f.height();
            let mut px = vec![0xff00_0000u32; 300 * 60];
            let mut c = Canvas::new(&mut px, 300, 60, 300);
            let w = f.draw(&mut c, 5, f.baseline(10, h), 290, "MgÄjpq|", 0xffffff);
            let d = c.take_damage().unwrap();
            assert!(d.y >= 10 && d.bottom() <= 10 + h, "{d:?} in {h}");
            assert!(d.right() <= 5 + w + 2);
        }
    }

    #[test]
    fn rejects_what_is_no_font() {
        assert!(Fonts::from_bytes(b"no font".to_vec(), &[]).is_err());
    }
}
