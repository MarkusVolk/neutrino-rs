use super::screen::{Glyph, LINES, TRANSPARENT};
use super::shapes::smooth;
use super::store::COLUMNS;
use super::view::{Frame, Look, Zoom};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

/// Letters that were drawn once, in bytes.
const CACHE_MAX: usize = 2 * 1024 * 1024;
const OVERVIEW_COLUMNS: usize = 17;
/// Letters in one of the four fields of the last line, at least.
const FIELD: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    fn intersection(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = ((self.x + self.w).min(other.x + other.w), (self.y + self.h).min(other.y + other.h));
        Self { x, y, w: right - x, h: bottom - y }
    }

    fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Self { x, y, w: right - x, h: bottom - y }
    }

    /// One of `count` parts beside each other, without gaps.
    fn part(self, at: usize, count: usize) -> Self {
        let edge = |at: usize| (i64::from(self.w) * at as i64 / count.max(1) as i64) as i32;
        Self { x: self.x + edge(at), w: edge(at + 1) - edge(at), ..self }
    }
}

/// What the page shares the screen with. The numbers are those in tuxtxt2.conf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Split {
    #[default]
    None,
    /// The pages around it, and the picture of the TV below them.
    Overview,
    /// The picture of the TV in the right half.
    Half,
}

/// Where everything is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    pub text: Rect,
    pub menu: Option<Rect>,
    /// The picture of the TV has to be scaled to this; None is the whole screen, behind the text.
    pub video: Option<Rect>,
}

/// `area` is the part of the screen that can be seen.
pub fn layout(area: Rect, frame: &Frame) -> Layout {
    let line = area.h / LINES as i32;
    let text = |x: i32, w: i32| Rect { x, y: area.y + (area.h - line * LINES as i32) / 2, w, h: line * LINES as i32 };
    match frame.split {
        Split::None if frame.wide => Layout { text: text(area.x, area.w), menu: None, video: None },
        Split::None => {
            let w = area.w * 3 / 4;
            Layout { text: text(area.x + (area.w - w) / 2, w), menu: None, video: None }
        }
        Split::Overview => {
            let text = text(area.x, area.w * 3 / 4);
            let (x, w) = (text.x + text.w, area.w - text.w);
            let h = w * 9 / 16;
            let menu = Rect { x, w, h: (text.h - h) / line.max(1) * line, ..text };
            Layout { text, menu: Some(menu), video: Some(Rect { x, y: text.y + text.h - h, w, h }) }
        }
        Split::Half => {
            let text = text(area.x, area.w / 2);
            let (x, w) = (text.x + text.w, area.w - text.w);
            Layout { text, menu: None, video: Some(Rect { x, y: area.y + area.h / 4, w, h: area.h / 2 }) }
        }
    }
}

/// Draws letters, so that this crate needs no fonts of its own.
pub trait Glyphs {
    /// Fills `cover`, `width` by `height` bytes in rows, with how much of each pixel belongs to the letter; it is all 0
    /// before. The letter has the cell for itself, with the line it stands on at the same height for all. False if
    /// there is no such letter.
    fn draw(&mut self, letter: char, width: usize, height: usize, cover: &mut [u8]) -> bool;
}

/// Pixels as 0xAARRGGBB, not premultiplied.
#[derive(Debug)]
pub struct Target<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
    /// Pixels from one row to the next.
    pub stride: usize,
}

impl Target<'_> {
    /// The visible part of each row of the rectangle, with the first column and the row inside of it.
    fn rows(&mut self, rect: Rect) -> impl Iterator<Item = (usize, usize, &mut [u32])> {
        let clip = |from: i32, length: i32, limit: usize| {
            let end = from.saturating_add(length.max(0)).max(0) as usize;
            (from.max(0) as usize).min(limit)..end.min(limit)
        };
        let columns = clip(rect.x, rect.w, self.width.min(self.stride));
        let rows = clip(rect.y, rect.h, self.height);
        let first = ((columns.start as i32 - rect.x).max(0) as usize, (rows.start as i32 - rect.y).max(0) as usize);
        let count = if columns.is_empty() { 0 } else { rows.len() };
        let lines = self.pixels.chunks_mut(self.stride.max(1)).skip(rows.start).take(count).enumerate();
        lines.filter_map(move |(at, row)| Some((first.0, first.1 + at, row.get_mut(columns.clone())?)))
    }

    fn fill(&mut self, rect: Rect, color: u32) {
        self.rows(rect).for_each(|(_, _, row)| row.fill(color));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Tile {
    rect: Rect,
    /// What is to be seen of it.
    clip: Rect,
    glyph: Glyph,
    fg: u32,
    bg: u32,
    underline: bool,
}

impl Tile {
    fn new(rect: Rect, clip: Rect, glyph: Glyph, (fg, bg): (u32, u32), underline: bool) -> Self {
        let clip = rect.intersection(clip);
        if !underline && (fg == bg || matches!(glyph, Glyph::Blank | Glyph::Covered)) {
            // the same whatever would be in it
            return Self { rect: clip, clip, glyph: Glyph::Blank, fg: bg, bg, underline };
        }
        Self { rect, clip, glyph, fg, bg, underline }
    }
}

/// All that needs everything to be drawn anew.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ground {
    area: Rect,
    layout: Layout,
    border: u32,
    zoom: Zoom,
    first: usize,
}

/// Draws frames; only what changed since the last one.
#[derive(Debug, Default)]
pub struct Renderer {
    ground: Option<Ground>,
    tiles: HashSet<Tile>,
    letters: HashMap<(Glyph, usize, usize), Rc<[u8]>>,
    letters_size: usize,
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// If something else has drawn on the target.
    pub fn invalidate(&mut self) {
        self.ground = None;
    }

    /// `time` in milliseconds of any clock that goes on, for flashing. `area` is the part of the target to be used. The
    /// answer is what was changed.
    pub fn draw(
        &mut self,
        target: &mut Target,
        area: Rect,
        frame: &Frame,
        time: u64,
        glyphs: &mut dyn Glyphs,
    ) -> Option<Rect> {
        let layout = layout(area, frame);
        let colors = Colors::new(frame);
        let first = usize::from(frame.hide_first && !frame.screen.boxed && !frame.screen.uses_first_column());
        let border = if frame.look == Look::Transparent { 0 } else { colors.ground(frame.screen.border) };
        let ground = Ground { area, layout, border, zoom: frame.zoom, first };
        let mut damage = Rect::default();
        if self.ground.as_ref() != Some(&ground) {
            target.fill(area, border);
            if let Some(video) = layout.video {
                target.fill(video, 0);
            }
            self.tiles.clear();
            damage = area;
            self.ground = Some(ground);
        }
        let mut tiles = Vec::new();
        page(frame, layout.text, first, &colors, time, &mut tiles);
        if let Some(menu) = layout.menu {
            overview(frame, menu, area.h / LINES as i32, &colors, &mut tiles);
        }
        for tile in &tiles {
            if !self.tiles.contains(tile) {
                self.tile(target, tile, glyphs);
                damage = damage.union(tile.clip);
            }
        }
        self.tiles = tiles.into_iter().collect();
        (!damage.is_empty()).then_some(damage)
    }

    fn tile(&mut self, target: &mut Target, tile: &Tile, glyphs: &mut dyn Glyphs) {
        let Tile { rect, clip, glyph, fg, bg, underline } = tile;
        if clip.is_empty() {
            return;
        }
        let (width, height) = (rect.w as usize, rect.h as usize);
        if matches!(glyph, Glyph::Blank | Glyph::Covered) || fg == bg {
            target.fill(*clip, *bg);
        } else {
            let cover = self.letter(glyph, width, height, glyphs);
            let (left, top) = ((clip.x - rect.x) as usize, (clip.y - rect.y) as usize);
            for (x, y, row) in target.rows(*clip) {
                let (x, y) = (x + left, y + top);
                for (pixel, &cover) in row.iter_mut().zip(&cover[y * width + x..]) {
                    *pixel = mix(*fg, *bg, cover);
                }
            }
        }
        if *underline {
            let line = (rect.h / 14).max(1);
            target.fill(Rect { y: rect.y + rect.h - 2 * line, h: line, ..*rect }.intersection(*clip), *fg);
        }
    }

    fn letter(&mut self, glyph: &Glyph, width: usize, height: usize, glyphs: &mut dyn Glyphs) -> Rc<[u8]> {
        let key = (glyph.clone(), width, height);
        if let Some(cover) = self.letters.get(&key) {
            return cover.clone();
        }
        let cover: Rc<[u8]> = cover(glyph, width, height, glyphs).into();
        if self.letters_size + cover.len() > CACHE_MAX {
            self.letters.clear();
            self.letters_size = 0;
        }
        self.letters_size += cover.len();
        self.letters.insert(key, cover.clone());
        cover
    }
}

fn cover(glyph: &Glyph, width: usize, height: usize, glyphs: &mut dyn Glyphs) -> Vec<u8> {
    let mut cover = vec![0; width * height];
    let pixels = |on: &dyn Fn(usize, usize) -> bool| {
        (0..width * height).map(|at| if on(at % width, at / width) { 0xff } else { 0 }).collect()
    };
    match glyph {
        Glyph::Blank | Glyph::Covered => {}
        Glyph::Block => cover.fill(0xff),
        Glyph::Char(letter) => {
            glyphs.draw(*letter, width, height, &mut cover);
        }
        Glyph::Marked(letter, mark) => {
            glyphs.draw(*letter, width, height, &mut cover);
            let mut above = vec![0; width * height];
            glyphs.draw(*mark, width, height, &mut above);
            cover.iter_mut().zip(above).for_each(|(cover, above)| *cover = above.max(*cover));
        }
        Glyph::Mosaic { blocks, separated } => {
            // the middle one is a bit higher
            let rows = [0, (height + 1) / 3, (2 * height + 1) / 3, height];
            let columns = [0, width / 2, width];
            let gap = if *separated { (width / 8).max(1) } else { 0 };
            return pixels(&|x, y| {
                let (column, row) = (usize::from(x >= columns[1]), rows[1..3].iter().filter(|top| y >= **top).count());
                let inside = x >= columns[column] + gap && y + gap < rows[row + 1];
                blocks >> (2 * row + column) & 1 == 1 && inside
            });
        }
        Glyph::Smooth(code) => {
            let shape = smooth(*code, width, height);
            return pixels(&|x, y| shape[y * width + x]);
        }
        Glyph::Custom(lines) => {
            return pixels(&|x, y| lines[y * 10 / height] >> (11 - x * 12 / width) & 1 == 1);
        }
    }
    cover
}

/// A part of one colour over the other, neither of them premultiplied.
fn mix(fg: u32, bg: u32, cover: u8) -> u32 {
    let cover = u32::from(cover);
    let (front, back) = ((fg >> 24) * cover, (bg >> 24) * (255 - cover));
    let sum = front + back;
    if cover == 0 || sum == 0 {
        return bg;
    }
    let part = |shift: u32| (((fg >> shift & 0xff) * front + (bg >> shift & 0xff) * back + sum / 2) / sum) << shift;
    ((sum + 127) / 255) << 24 | part(16) | part(8) | part(0)
}

struct Colors {
    palette: [u32; 33],
    /// In place of all grounds.
    through: Option<u32>,
}

impl Colors {
    fn new(frame: &Frame) -> Self {
        let bright = 0x3f + 8 * u32::from(frame.brightness.clamp(1, 24));
        let palette = frame.screen.palette.map(|color| {
            let part = |shift: u32| ((u32::from(color) >> shift & 0xf) * 16 * bright) >> 8;
            0xff << 24 | part(0) << 16 | part(4) << 8 | part(8)
        });
        let alpha = ((25 - u32::from(frame.transparency.clamp(1, 24)) + 7) << 11 | 0x7ff) >> 8;
        Self { palette, through: (frame.look == Look::Transparent).then_some(alpha << 24) }
    }

    fn get(&self, color: u8) -> u32 {
        // TRANSPARENT is none of them
        self.palette.get(usize::from(color)).copied().unwrap_or(0)
    }

    fn ground(&self, color: u8) -> u32 {
        if color == TRANSPARENT { 0 } else { self.through.unwrap_or(self.get(color)) }
    }
}

fn page(frame: &Frame, text: Rect, first: usize, colors: &Colors, time: u64, tiles: &mut Vec<Tile>) {
    let screen = &frame.screen;
    let line_height = text.h / LINES as i32;
    let (start, count, scale) = match frame.zoom {
        Zoom::Whole => (0, LINES - 1, 1),
        Zoom::Upper => (0, 12, 2),
        Zoom::Lower => (12, 12, 2),
    };
    let cells = |line: usize, y: i32, h: i32, only_tall: bool, clip: Rect, tiles: &mut Vec<Tile>| {
        let row = Rect { y, h, ..text };
        // a wide one that begins in the column that is left out
        let above = screen.cell(line.saturating_sub(1), 0);
        let cut = first > 0 && (screen.cell(line, 0).wide || above.wide && above.tall);
        for column in first..COLUMNS {
            let cell = screen.cell(line, column);
            let covered = cell.glyph == Glyph::Covered && !(cut && column == first);
            if covered || only_tall && !cell.tall {
                continue;
            }
            let mut rect = row.part(column - first, COLUMNS - first);
            if cell.wide && column + 1 < COLUMNS {
                rect.w += row.part(column + 1 - first, COLUMNS - first).w;
            }
            if cell.tall {
                rect.h *= 2;
            }
            let bg = if line == LINES - 1 { colors.get(cell.bg) } else { colors.ground(cell.bg) };
            let fg = cell.flash.map_or(cell.fg, |flash| flash.color(cell.fg, cell.bg, time));
            let fg = if fg == cell.bg { bg } else { colors.get(fg) };
            tiles.push(Tile::new(rect, clip, cell.glyph.clone(), (fg, bg), cell.underline));
        }
    };
    let clip = Rect { h: (LINES as i32 - 1) * line_height, ..text };
    let height = line_height * scale;
    if start > 0 {
        // the lower halves of tall ones
        cells(start - 1, text.y - height, height, true, clip, tiles);
    }
    for line in 0..count {
        cells(start + line, text.y + line as i32 * height, height, false, clip, tiles);
    }
    let last = Rect { y: text.y + (LINES as i32 - 1) * line_height, h: line_height, ..text };
    let Some(links) = &frame.links else { return cells(LINES - 1, last.y, last.h, false, last, tiles) };
    for (key, link) in links.iter().enumerate() {
        let (fg, bg) = key_colors(key);
        let title = link.as_ref().map_or("", |link| &link.title);
        // a letter of room at both ends
        words(last.part(key, 4), &format!(" {title}"), (title.chars().count() + 1).max(FIELD), (fg, bg), colors, tiles);
    }
}

/// Of the fields and numbers for red, green, yellow and blue.
fn key_colors(key: usize) -> (u8, u8) {
    [(7, 1), (0, 2), (0, 3), (7, 4)][key & 3]
}

fn words(rect: Rect, text: &str, columns: usize, (fg, bg): (u8, u8), colors: &Colors, tiles: &mut Vec<Tile>) {
    let mut letters = text.chars();
    for column in 0..columns {
        let glyph = letters.next().filter(|letter| *letter != ' ').map_or(Glyph::Blank, Glyph::Char);
        let (fg, bg) = (colors.get(fg), colors.get(bg));
        tiles.push(Tile::new(rect.part(column, columns), rect, glyph, (fg, bg), false));
    }
}

fn overview(frame: &Frame, menu: Rect, height: i32, colors: &Colors, tiles: &mut Vec<Tile>) {
    for at in 0..menu.h / height.max(1) {
        let row = Rect { y: menu.y + at * height, h: height, ..menu };
        let Some(line) = frame.overview.get(at as usize) else {
            words(row, "", OVERVIEW_COLUMNS, (7, 0), colors, tiles);
            continue;
        };
        let split = OVERVIEW_COLUMNS - 3;
        let title: String = format!("{:1$}{2}", "", usize::from(line.indent), line.title).chars().take(split).collect();
        let cut = row.part(split, OVERVIEW_COLUMNS).x - row.x;
        words(Rect { w: cut, ..row }, &title, split, (line.color, 0), colors, tiles);
        let number = Rect { x: row.x + cut, w: row.w - cut, ..row };
        let key = line.key.map_or((line.color, 0), |key| key_colors(key.into()));
        words(number, &line.page.to_string(), 3, key, colors, tiles);
    }
}

#[cfg(test)]
mod tests {
    use super::super::screen::Screen;
    use super::super::testing::*;
    use super::super::*;
    use super::*;

    const HD: Rect = Rect { x: 0, y: 0, w: 1280, h: 720 };

    /// Fills the cells it is asked for, and counts them.
    #[derive(Default)]
    struct Plain(usize);

    impl Glyphs for Plain {
        fn draw(&mut self, _: char, width: usize, height: usize, cover: &mut [u8]) -> bool {
            self.0 += 1;
            assert_eq!(cover.len(), width * height);
            cover.fill(0xff);
            true
        }
    }

    struct Picture {
        pixels: Vec<u32>,
        renderer: Renderer,
        glyphs: Plain,
    }

    impl Picture {
        fn new(color: u32) -> Self {
            Self { pixels: vec![color; 1920 * 1080], renderer: Renderer::new(), glyphs: Plain::default() }
        }

        fn draw(&mut self, area: Rect, frame: &Frame, time: u64) -> Option<Rect> {
            let mut target = Target { pixels: &mut self.pixels, width: 1920, height: 1080, stride: 1920 };
            self.renderer.draw(&mut target, area, frame, time, &mut self.glyphs)
        }

        fn at(&self, x: usize, y: usize) -> u32 {
            self.pixels[y * 1920 + x]
        }
    }

    fn frame(sent: Sent, change: impl Fn(&mut View, &Store)) -> Frame {
        let page = sent.id.page;
        let store = store(&[sent]);
        let mut settings = Settings::default();
        (settings.hide_first, settings.brightness) = (false, 24);
        let mut view = View::new(settings, Favourites::default(), "", page, &store);
        change(&mut view, &store);
        view.frame(&store, HD)
    }

    fn act(view: &mut View, store: &Store, actions: &[Action]) {
        for action in actions {
            let _ = view.act(store, action.clone());
        }
    }

    const WHITE: u32 = 0xffef_efef;
    const BLACK: u32 = 0xff00_0000;

    #[test]
    fn layouts() {
        let mut frame = frame(Sent::new(0x100, 0), |_, _| {});
        let all = |frame: &Frame| (layout(HD, frame), layout(Rect { x: 0, y: 0, w: 1920, h: 1080 }, frame));
        assert_eq!(all(&frame).0, Layout { text: Rect { x: 160, y: 10, w: 960, h: 700 }, menu: None, video: None });
        assert_eq!(all(&frame).1.text, Rect { x: 240, y: 2, w: 1440, h: 1075 });
        frame.split = Split::Half;
        assert_eq!(all(&frame).0.video, Some(Rect { x: 640, y: 180, w: 640, h: 360 }));
        frame.split = Split::Overview;
        let Layout { text, menu, video } = all(&frame).0;
        assert_eq!(
            (text.w, menu, video),
            (960, Some(Rect { x: 960, y: 10, w: 320, h: 504 }), Some(Rect { x: 960, y: 530, w: 320, h: 180 }))
        );
    }

    #[test]
    fn a_page() {
        for (area, x, y, w, h) in [(HD, 160, 10, 24, 28), (Rect { x: 0, y: 0, w: 1920, h: 1080 }, 240, 2, 36, 43)] {
            let page = Sent::new(0x100, 0).text(1, b"a b").text(2, b"\x11\x21\x1a\x23").text(3, b"\x0dc");
            let frame = frame(page, |_, _| {});
            let mut picture = Picture::new(1);
            assert_eq!(picture.draw(area, &frame, 0), Some(area));
            let cell = |column: usize, line: usize| (x + column * w, y + line * h);
            let at = |(x, y): (usize, usize)| picture.at(x, y);
            assert_eq!([0, 1, 2, 3].map(|column| at(cell(column, 1))), [WHITE, BLACK, WHITE, BLACK]);
            // graphics: the upper left block, and a separated one
            let (left, top) = cell(1, 2);
            assert_eq!(
                [(0, 0), (w / 2, 0), (0, h / 2)].map(|(dx, dy)| picture.at(left + dx, top + dy)),
                [0xffef_0000, BLACK, BLACK]
            );
            let (left, top) = cell(3, 2);
            assert_eq!((picture.at(left, top), picture.at(left + w / 4, top + 1)), (BLACK, 0xffef_0000));
            // both lines of a tall one
            assert_eq!((at(cell(1, 3)), at(cell(1, 4)), at(cell(1, 5))), (WHITE, WHITE, BLACK));
            // the last line has four fields
            assert_eq!(
                [0, 10, 20, 30].map(|column| at(cell(column, 24))),
                [0xffef_0000, 0xff00_ef00, 0xffef_ef00, 0xff00_00ef]
            );
            assert_eq!((picture.at(0, 0), at(cell(40, 5))), (BLACK, BLACK));
            assert!(picture.pixels.iter().enumerate().all(|(i, &pixel)| {
                let inside = i % 1920 < area.w as usize && i / 1920 < area.h as usize;
                (pixel != 1) == inside
            }));
        }
    }

    #[test]
    fn only_changes_are_drawn() {
        let mut frame = frame(Sent::new(0x100, 0).text(1, b"text").text(2, b"\x08x"), |_, _| {});
        let mut picture = Picture::new(0);
        picture.draw(HD, &frame, 0);
        assert_eq!(picture.draw(HD, &frame, 100), None);
        // it flashes
        assert_eq!(picture.draw(HD, &frame, 600), Some(Rect { x: 184, y: 66, w: 24, h: 28 }));
        frame.screen.cells[40].glyph = Glyph::Char('n');
        let count = picture.glyphs.0;
        assert_eq!(picture.draw(HD, &frame, 600), Some(Rect { x: 160, y: 38, w: 24, h: 28 }));
        assert_eq!(picture.glyphs.0, count + 1);
        picture.renderer.invalidate();
        assert_eq!(picture.draw(HD, &frame, 600), Some(HD));
        // letters are drawn once
        assert_eq!(picture.glyphs.0, count + 1);
        // the same as if it had been drawn at once
        let mut fresh = Picture::new(0);
        fresh.draw(HD, &frame, 600);
        assert!(fresh.pixels == picture.pixels);
    }

    #[test]
    fn any_change_looks_like_drawn_at_once() {
        let page =
            || Sent::new(0x100, 0).text(1, b"a\x0fbcd\x0ce").text(11, b"\x0dtall").text(12, b"").text(13, b"100");
        let mut picture = Picture::new(0);
        let mut large = frame(page(), |_, _| {});
        large.screen = Screen::empty();
        let actions: [&[Action]; 7] = [
            &[],
            &[Action::Zoom],
            &[Action::Zoom, Action::Zoom],
            &[Action::Split],
            &[Action::Split, Action::Split],
            &[Action::Transparency],
            &[Action::Ok],
        ];
        let changed = |actions: &&[Action]| [frame(page(), |view, store| act(view, store, actions)), large.clone()];
        for frame in actions.iter().flat_map(changed) {
            picture.draw(HD, &frame, 0);
            let mut fresh = Picture::new(0);
            fresh.draw(HD, &frame, 0);
            assert!(fresh.pixels == picture.pixels);
        }
    }

    #[test]
    fn a_tall_letter_between_the_halves() {
        struct Half;
        impl Glyphs for Half {
            fn draw(&mut self, _: char, _: usize, _: usize, cover: &mut [u8]) -> bool {
                let half = cover.len() / 2;
                cover[half..].fill(0xff);
                true
            }
        }
        let mut colors = [Vec::new(), Vec::new()];
        for (zooms, colors) in (1..).zip(&mut colors) {
            let page = Sent::new(0x100, 0).text(11, b"\x0dt");
            let frame = frame(page, |view, store| act(view, store, &[const { Action::Zoom }; 2][..zooms]));
            let mut pixels = vec![0; 1280 * 720];
            let mut target = Target { pixels: &mut pixels, width: 1280, height: 720, stride: 1280 };
            Renderer::new().draw(&mut target, HD, &frame, 0, &mut Half);
            colors.extend([10 + 11 * 56 + 50, 15, 10 + 56].map(|y| pixels[y * 1280 + 190]));
        }
        assert_eq!(colors, [[BLACK; 3], [BLACK, WHITE, BLACK]]);
    }

    #[test]
    fn over_the_picture_of_the_tv() {
        let mut picture = Picture::new(5);
        let boxed = Sent { boxed: true, ..Sent::new(0x150, 0).text(20, b"\x0b\x0ba") };
        let frame = frame(boxed, |_, _| {});
        picture.draw(HD, &frame, 0);
        assert_eq!((picture.at(0, 0), picture.at(160, 575), picture.at(160 + 48, 575)), (0, 0, WHITE));

        let page = Sent::new(0x100, 0).text(1, b"a");
        let frame = self::frame(page, |view, store| act(view, store, &[Action::Transparency]));
        picture.draw(HD, &frame, 0);
        // black ground lets most through, without a border
        assert_eq!((picture.at(0, 0), picture.at(160, 38), picture.at(200, 38)), (0, WHITE, 0xd7 << 24));
    }

    #[test]
    fn odd_targets() {
        let page = Sent::new(0x100, 0).text(1, b"\x0fa\x11\x35");
        let frame = frame(page, |_, _| {});
        for (width, height, area) in [
            (0, 0, HD),
            (7, 5, HD),
            (100, 50, Rect { x: -50, y: -20, w: 90, h: 60 }),
            (50, 50, Rect { x: 0, y: 0, w: 3, h: 3 }),
        ] {
            let mut pixels = vec![0; width * height];
            let mut target = Target { pixels: &mut pixels, width, height, stride: width };
            Renderer::new().draw(&mut target, area, &frame, 0, &mut Plain::default());
        }
    }

    #[test]
    fn broken_pages_are_drawn_as_well() {
        let mut seed = 3u32;
        let mut random = |limit: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 12) % limit
        };
        let mut store = Store::new(1 << 18);
        let page = PageNumber::new(0x100).unwrap();
        let mut view = View::new(Settings::default(), Favourites::default(), "", page, &store);
        let mut picture = Picture::new(0);
        for round in 0..300 {
            let mut sent = Sent::new(0x100, random(3) as u8);
            for row in 1..25 {
                // mostly control codes
                let codes: Vec<_> = (0..40).map(|_| random(if row % 2 == 0 { 0x20 } else { 0x80 }) as u8).collect();
                sent = sent.text(row, &codes);
            }
            for designation in 0..3 {
                let values: Vec<_> = (0..13).map(|_| random(1 << 18)).collect();
                sent = sent.row(26, triplets(designation, &values));
            }
            let received = send(&mut store, &[sent]);
            view.received(&store, &received);
            let menu = view.menu(&store);
            let _ = view.act(&store, menu[random(menu.len() as u32) as usize].action.clone());
            picture.draw(HD, &view.frame(&store, HD), round * 125);
        }
        let mut fresh = Picture::new(0);
        let frame = view.frame(&store, HD);
        picture.draw(HD, &frame, 0);
        fresh.draw(HD, &frame, 0);
        assert!(fresh.pixels == picture.pixels);
    }

    #[test]
    fn mixing() {
        assert_eq!((mix(0xffff_ffff, 0xff00_0000, 128), mix(0xffff_0000, 0, 64)), (0xff80_8080, 0x40ff_0000));
        assert_eq!((mix(0xff00_0001, 2, 0), mix(0xff00_0001, 2, 255)), (2, 0xff00_0001));
    }
}
