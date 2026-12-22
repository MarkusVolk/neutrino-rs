//! From the codes of a page to what is to be seen.

use super::chars::compose;
use super::coding::character;
use super::objects;
use super::store::{COLUMNS, Extension, Page, ROWS, Store};
use super::{Charset, PageId, PageNumber};

/// With the header.
pub const LINES: usize = ROWS;
/// The colour of a cell that lets the picture of the TV through.
pub const TRANSPARENT: u8 = 0xff;
/// The ground of the header while a page is awaited.
pub const NOTICE: u8 = 32;
/// CLUT 1 entry 0: what is behind.
const CLEAR: u8 = 8;
const BLACK: u8 = 0;
const WHITE: u8 = 7;

/// 0x0bgr.
pub(super) const PALETTE: [u16; 33] = [
    0x000, 0x00f, 0x0f0, 0x0ff, 0xf00, 0xf0f, 0xff0, 0xfff, 0x000, 0x007, 0x070, 0x077, 0x700, 0x707, 0x770,
    0x777, //
    0x50f, 0x07f, 0x7f0, 0xbff, 0xac0, 0x005, 0x256, 0x77c, 0x333, 0x77f, 0x7f7, 0x7ff, 0xf77, 0xf7f, 0xff7,
    0xddd, //
    0x420,
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Blank,
    Char(char),
    /// A letter and a mark over or under it, for which there is no single character.
    Marked(char, char),
    /// Two by three blocks: the lowest bit is the one at the top left, the next one that beside it.
    Mosaic {
        blocks: u8,
        separated: bool,
    },
    /// Lines and slopes, by the code in the G3 set.
    Smooth(u8),
    /// Sent with the page: ten lines, the leftmost of twelve pixels in the highest bit.
    Custom(Box<[u16; 10]>),
    Block,
    /// Belongs to the large character to the left or above.
    Covered,
}

/// Numbers of colours in the palette of the screen, or `TRANSPARENT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub glyph: Glyph,
    pub fg: u8,
    pub bg: u8,
    pub tall: bool,
    pub wide: bool,
    pub underline: bool,
    pub flash: Option<Flash>,
}

impl Cell {
    pub(super) fn new(glyph: Glyph, fg: u8, bg: u8) -> Self {
        Self { glyph, fg, bg, tall: false, wide: false, underline: false, flash: None }
    }

    pub(super) fn is_seen(&self) -> bool {
        !matches!(self.glyph, Glyph::Blank | Glyph::Covered) && self.fg != self.bg
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flash {
    kind: FlashKind,
    /// 0 is slow, 1 to 3 are the thirds of a fast one.
    phase: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlashKind {
    Normal,
    Inverted,
    Colors,
}

impl Flash {
    /// Colours change four times a second at most.
    pub const PERIOD: std::time::Duration = std::time::Duration::from_millis(250);

    /// The colour of the character at a time in milliseconds.
    pub(super) fn color(self, fg: u8, bg: u8, time: u64) -> u8 {
        let quarter = time / 250 % 4;
        let off = match self.phase {
            0 => quarter >= 2,
            phase => quarter + 1 == phase.into(),
        };
        match self.kind {
            FlashKind::Normal if off => bg,
            FlashKind::Inverted if !off => bg,
            // the same in full or half brightness
            FlashKind::Colors if off && fg < 32 => fg ^ 8,
            _ => fg,
        }
    }
}

/// A page to be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Lines of 40.
    pub cells: Vec<Cell>,
    /// 0x0bgr.
    pub palette: [u16; 33],
    /// Around the page.
    pub border: u8,
    /// Subtitles or news over the picture of the TV.
    pub boxed: bool,
    pub(super) charset: Charset,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// For pages that do not say it themselves; None goes by their header.
    pub charset: Option<Charset>,
    /// More colours and characters.
    pub level_2_5: bool,
    /// Hidden text.
    pub reveal: bool,
}

impl Screen {
    /// Nothing but a black ground.
    pub(super) fn empty() -> Self {
        Self {
            cells: vec![Cell::new(Glyph::Blank, WHITE, BLACK); LINES * COLUMNS],
            palette: PALETTE,
            border: BLACK,
            boxed: false,
            charset: Charset::Latin,
        }
    }

    /// Nothing at all.
    pub(super) fn transparent() -> Self {
        let mut screen = Self::empty();
        screen.cells.fill(Cell::new(Glyph::Blank, TRANSPARENT, TRANSPARENT));
        screen.border = TRANSPARENT;
        screen
    }

    pub(super) fn cell(&self, line: usize, column: usize) -> &Cell {
        &self.cells[line * COLUMNS + column]
    }

    /// Whether something stands in the first column; many pages have only control codes there.
    pub fn uses_first_column(&self) -> bool {
        (1..LINES - 1).any(|line| self.cell(line, 0).is_seen())
    }

    /// Whether it has to be drawn again and again.
    pub fn flashes(&self) -> bool {
        self.cells.iter().any(|cell| cell.flash.is_some())
    }

    /// What can be read, to be spoken or searched. Lines without text are left out.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for line in self.cells.chunks(COLUMNS) {
            let chars = line.iter().filter(|cell| cell.glyph != Glyph::Covered).map(|cell| match cell.glyph {
                Glyph::Char(c) | Glyph::Marked(c, _) if cell.fg != cell.bg => c,
                _ => ' ',
            });
            let line: String = chars.collect();
            let words: Vec<_> = line.split_whitespace().collect();
            if !words.is_empty() {
                text += &words.join(" ");
                text.push('\n');
            }
        }
        text
    }

    /// The numbers of pages that stand on the page, with line and column.
    pub(super) fn numbers(&self) -> Vec<(usize, usize, PageNumber)> {
        let digit = |cell: Option<&Cell>| match cell {
            Some(Cell { glyph: Glyph::Char(c), fg, bg, .. }) if fg != bg => c.to_digit(10).map(|digit| digit as u8),
            _ => None,
        };
        let mut numbers = Vec::new();
        for line in 1..LINES - 1 {
            let digits: Vec<_> = (0..COLUMNS).map(|column| digit(Some(self.cell(line, column)))).collect();
            for (column, three) in digits.windows(3).enumerate() {
                let alone = digits.get(column + 3).is_none_or(Option::is_none)
                    && column.checked_sub(1).is_none_or(|before| digits[before].is_none());
                if let ([Some(a), Some(b), Some(c)], true) = (three, alone)
                    && let Some(page) = PageNumber::from_digits([*a, *b, *c])
                {
                    numbers.push((line, column, page));
                }
            }
        }
        numbers
    }

    /// Writes into the header; the colours are those of its cells.
    pub(super) fn write(&mut self, column: usize, codes: &[u8]) {
        for (cell, &code) in self.cells[column..COLUMNS].iter_mut().zip(codes) {
            cell.glyph = letter(self.charset, code);
        }
    }
}

/// Which characters a cell takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Set {
    Primary,
    Secondary,
    Mosaic,
    Separated,
    Supplement,
    Smooth,
    /// Own or global ones, and the subpage they are on.
    Custom {
        own: bool,
        sub: u8,
    },
}

/// A cell while the page is being worked out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Raw {
    pub code: u8,
    pub fg: u8,
    pub bg: u8,
    pub set: Set,
    pub tall: bool,
    pub wide: bool,
    /// Black that was asked for, not just the ground of the line.
    pub real_black: bool,
    pub concealed: bool,
    pub inverted: bool,
    pub flash: u8,
    pub mark: u8,
    pub underline: bool,
    pub boxed: bool,
    /// Without the letters of a country.
    pub plain: bool,
    pub charset: Option<Charset>,
}

impl Raw {
    pub const START: Self = Self {
        code: b' ',
        fg: WHITE,
        bg: BLACK,
        set: Set::Primary,
        tall: false,
        wide: false,
        real_black: false,
        concealed: false,
        inverted: false,
        flash: 0,
        mark: 0,
        underline: false,
        boxed: false,
        plain: false,
        charset: None,
    };
}

/// What level 2.5 adds to a page.
pub(super) struct Setting {
    pub extension: Option<Extension>,
    pub row_colors: [u8; LINES],
    pub screen_color: u8,
    /// Global and own characters.
    pub custom: [Option<PageNumber>; 2],
}

/// None if the page is not there or not for viewers.
pub(super) fn decode(store: &Store, id: PageId, options: &Options) -> Option<Screen> {
    let page = store.page(id).filter(|_| id.page.is_decimal())?;
    let mut cells = [Raw::START; LINES * COLUMNS];
    basic(store, id, page, options.reveal, &mut cells);
    let setting = if options.level_2_5 {
        objects::enhance(store, id, page, &mut cells)
    } else {
        Setting { extension: None, row_colors: [BLACK; LINES], screen_color: BLACK, custom: [None; 2] }
    };

    let Setting { extension, row_colors, screen_color, custom } = setting;
    let (charset, second) = match &extension {
        Some(extension) => (extension.charset, extension.second_charset),
        None => (options.charset.unwrap_or(Charset::of_header(page.national)), Charset::Latin),
    };
    let mut palette = PALETTE;
    if let Some(extension) = &extension {
        palette[16..32].copy_from_slice(&extension.palette);
    }
    let no_black = extension.is_some_and(|extension| extension.no_black);
    for (at, cell) in cells.iter_mut().enumerate() {
        let row_color = row_colors[at / COLUMNS];
        let ground = if row_color == CLEAR { screen_color } else { row_color };
        if no_black && cell.bg == BLACK && !cell.real_black {
            cell.bg = ground;
        }
        let through = |color| match color {
            _ if page.boxed && !cell.boxed => TRANSPARENT,
            CLEAR if row_color != CLEAR && page.boxed == cell.boxed => row_color,
            CLEAR => TRANSPARENT,
            color => color,
        };
        (cell.fg, cell.bg) = (through(cell.fg), through(cell.bg));
        if cell.concealed && !options.reveal {
            cell.fg = cell.bg;
        }
        if cell.inverted {
            std::mem::swap(&mut cell.fg, &mut cell.bg);
        }
    }

    let drawing = |own: bool, sub: u8, code: u8| {
        let page = store.page(PageId { page: custom[usize::from(own)]?, sub })?;
        let half = page.row(1 + usize::from(code) / 2)?.as_chunks::<20>().0.get(usize::from(code) % 2)?;
        let line = |at: usize| u16::from(character(half[at]) & 0x3f) << 6 | u16::from(character(half[at + 1]) & 0x3f);
        Some(Box::new(std::array::from_fn(|i| line(2 * i))))
    };
    let glyph = |raw: &Raw| {
        let charset = match raw.set {
            Set::Secondary => second,
            _ => raw.charset.unwrap_or(if raw.plain { Charset::Latin } else { charset }),
        };
        match raw.set {
            // capitals stay letters between the graphics
            Set::Mosaic | Set::Separated if raw.code & 0xa0 == 0x20 => match raw.code & 0x1f | raw.code >> 1 & 0x20 {
                0 => Glyph::Blank,
                blocks => Glyph::Mosaic { blocks, separated: raw.set == Set::Separated },
            },
            Set::Supplement => match charset.supplement(raw.code) {
                ' ' => Glyph::Blank,
                '■' => Glyph::Block,
                c => Glyph::Char(c),
            },
            Set::Smooth => match raw.code {
                0x4d => Glyph::Char('◦'),
                0x4e => Glyph::Char('●'),
                0x4f => Glyph::Char('○'),
                0x5b => Glyph::Char('→'),
                0x5c => Glyph::Char('←'),
                0x5d => Glyph::Char('↑'),
                0x5e => Glyph::Char('↓'),
                0x20..=0x5e | 0x60..=0x6d | 0x70..=0x7d => Glyph::Smooth(raw.code),
                _ => Glyph::Blank,
            },
            Set::Custom { own, sub } => drawing(own, sub, raw.code).map_or(Glyph::Blank, Glyph::Custom),
            _ if raw.mark == 0 => letter(charset, raw.code),
            _ => match letter(charset, raw.code) {
                Glyph::Char(c) => match compose(c, raw.mark) {
                    Some(c) => Glyph::Char(c),
                    None => Glyph::Marked(c, charset.supplement(0x40 + raw.mark)),
                },
                other => other,
            },
        }
    };

    let mut screen = Screen {
        cells: Vec::with_capacity(LINES * COLUMNS),
        palette,
        border: if page.boxed || screen_color == CLEAR { TRANSPARENT } else { screen_color },
        boxed: page.boxed,
        charset,
    };
    for line in cells.chunks(COLUMNS) {
        // one after the other, or against that
        let (mut forward, mut backward) = (0, 2);
        for raw in line {
            let kind = match raw.flash & 3 {
                0 => None,
                1 => Some(FlashKind::Normal),
                2 => Some(FlashKind::Inverted),
                _ => Some(FlashKind::Colors),
            };
            let flash = kind.map(|kind| {
                let phase = match raw.flash >> 2 {
                    phase @ 0..=3 => phase,
                    4 => {
                        forward = forward % 3 + 1;
                        forward
                    }
                    _ => {
                        backward = if backward == 1 { 3 } else { backward - 1 };
                        backward
                    }
                };
                Flash { kind, phase }
            });
            screen.cells.push(Cell {
                glyph: glyph(raw),
                fg: raw.fg,
                bg: raw.bg,
                tall: raw.tall,
                wide: raw.wide,
                underline: raw.underline,
                flash,
            });
        }
    }
    cover(&mut screen.cells);
    Some(screen)
}

/// Large characters take the place of those beside and below them.
fn cover(cells: &mut [Cell]) {
    for at in 0..cells.len() {
        let (line, column) = (at / COLUMNS, at % COLUMNS);
        if cells[at].glyph == Glyph::Covered {
            continue;
        }
        // nothing reaches into the line with the links
        cells[at].tall &= line < LINES - 2;
        cells[at].wide &= column < COLUMNS - 1 && cells[at + 1].glyph != Glyph::Covered;
        let (tall, wide) = (cells[at].tall, cells[at].wide);
        for (covers, offset) in [(wide, 1), (tall, COLUMNS), (tall && wide, COLUMNS + 1)] {
            if covers {
                cells[at + offset].glyph = Glyph::Covered;
            }
        }
    }
}

fn letter(charset: Charset, code: u8) -> Glyph {
    match charset.letter(code) {
        ' ' => Glyph::Blank,
        '■' => Glyph::Block,
        c => Glyph::Char(c),
    }
}

/// The characters and control codes of level 1.
fn basic(store: &Store, id: PageId, page: &Page, reveal: bool, cells: &mut [Raw; LINES * COLUMNS]) {
    let mut header = [b' '; COLUMNS];
    if !page.boxed {
        header[8..32].copy_from_slice(&page.title);
        header[32..].copy_from_slice(&store.clock());
        header[..8].copy_from_slice(&number(id));
    }
    let mut below = false;
    for (line, cells) in cells.chunks_mut(COLUMNS).enumerate() {
        if std::mem::take(&mut below) {
            // the lower half of the line above; its ground goes on
            continue;
        }
        let codes = if line == 0 { Some(&header) } else { page.row(line) };
        let Some(codes) = codes else { continue };
        let mut now = Raw::START;
        let mut separated = false;
        let mut hold = false;
        let mut held = b' ';
        for (column, (&code, cell)) in codes.iter().zip(cells.iter_mut()).enumerate() {
            *cell = now;
            // spelled out: some codes work from their own place on, others from the next one
            match code {
                0x00..=0x07 | 0x10..=0x17 => {
                    now.concealed = false;
                    now.fg = code & 7;
                    now.set = match (code >> 4, separated) {
                        (0, _) => Set::Primary,
                        (_, false) => Set::Mosaic,
                        (_, true) => Set::Separated,
                    };
                }
                0x08 => now.flash = 1,
                0x09 => {
                    now.flash = 0;
                    cell.flash = 0;
                }
                0x0a => {
                    now.boxed = false;
                    now.real_black = false;
                }
                0x0b => now.boxed = true,
                0x0c..=0x0f => {
                    now.tall = code & 1 != 0 && line < LINES - 2;
                    now.wide = code & 2 != 0 && column < COLUMNS - 1;
                    if code == 0x0c {
                        (cell.tall, cell.wide) = (false, false);
                    }
                }
                0x18 => {
                    now.concealed = true;
                    cell.concealed = true;
                }
                0x19 | 0x1a => {
                    separated = code == 0x1a;
                    if matches!(now.set, Set::Mosaic | Set::Separated) {
                        now.set = if separated { Set::Separated } else { Set::Mosaic };
                        cell.set = now.set;
                    }
                }
                0x1b => {
                    now.set = match now.set {
                        Set::Primary => Set::Secondary,
                        Set::Secondary => Set::Primary,
                        other => other,
                    }
                }
                0x1c | 0x1d => {
                    // a hidden text stays hidden on its new ground
                    now.bg = if code == 0x1c {
                        BLACK
                    } else if now.concealed && !reveal {
                        now.bg
                    } else {
                        now.fg
                    };
                    now.real_black = code == 0x1d && now.bg == BLACK;
                    (cell.bg, cell.real_black) = (now.bg, now.real_black);
                }
                0x1e => hold = true,
                _ => {}
            }
            let graphic = matches!(cell.set, Set::Mosaic | Set::Separated);
            if code >= b' ' {
                cell.code = code;
                if graphic && code & 0xa0 == 0x20 {
                    held = code;
                }
            } else if hold && graphic {
                cell.code = held;
            }
            if code == 0x1f {
                hold = false;
            }
            if !matches!(now.set, Set::Mosaic | Set::Separated) {
                held = b' ';
            }
            cell.wide &= column < COLUMNS - 1;
        }
        below = cells.iter().any(|cell| cell.tall);
    }
    // the lines below large characters have the ground of those
    for line in 1..LINES {
        let (above, here) = cells.split_at_mut(line * COLUMNS);
        let above = &above[(line - 1) * COLUMNS..];
        if above.iter().any(|cell| cell.tall) {
            for (above, cell) in above.iter().zip(here) {
                *cell = Raw { bg: above.bg, boxed: above.boxed, ..Raw::START };
            }
        }
    }
}

/// What stands before the header: the number and the subpage.
pub(super) fn number(id: PageId) -> [u8; 8] {
    let text = if id.sub == 0 { format!(" {}", id.page) } else { format!(" {}/{:02X}", id.page, id.sub) };
    let mut codes = [b' '; 8];
    codes[..text.len()].copy_from_slice(text.as_bytes());
    codes
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    const PLAIN: Options = Options { charset: None, level_2_5: false, reveal: false };

    fn shown(sent: Sent, options: &Options) -> Screen {
        let id = sent.id;
        decode(&store(&[sent]), id, options).unwrap()
    }

    fn line(text: &[u8]) -> Screen {
        shown(Sent::new(0x100, 0).text(1, text), &PLAIN)
    }

    fn mosaic(blocks: u8, separated: bool) -> Glyph {
        Glyph::Mosaic { blocks, separated }
    }

    #[test]
    fn letters_and_the_header() {
        let page = Sent { title: b" Text  Mo".into(), ..Sent::new(0x111, 2).text(1, b"Gr}~e").text(24, b"last") };
        let screen = shown(page, &PLAIN);
        assert_eq!(screen.text(), "111/02 Text Mo 12:34:56\nGrüße\nlast\n");
        assert_eq!(screen.charset, Charset::German);
        let french = Options { charset: Some(Charset::French), ..PLAIN };
        assert_eq!(shown(Sent::new(0x100, 0).text(1, b"{"), &french).cell(1, 0).glyph, Glyph::Char('â'));
        assert!(decode(&store(&[Sent::new(0x1f1, 0)]), id(0x1f1, 0), &PLAIN).is_none());
    }

    #[test]
    fn colors_change_at_or_after_their_code() {
        // red letters, new ground: red on red, then white on it
        let screen = line(b"a\x01b\x1d\x07c\x1cd");
        let colors = |column| (screen.cell(1, column).fg, screen.cell(1, column).bg);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7].map(colors),
            [(7, 0), (7, 0), (1, 0), (1, 1), (1, 1), (7, 1), (7, 0), (7, 0)]
        );
        // nothing goes on in the next line
        assert_eq!((screen.cell(2, 0).fg, screen.cell(2, 0).bg), (7, 0));
    }

    #[test]
    fn graphics() {
        let screen = line(b"\x11\x35A\x1a\x35\x1e\x12\x07\x13\x1f\x01");
        let glyph = |column| screen.cell(1, column).glyph.clone();
        assert_eq!((glyph(1), glyph(2), glyph(4)), (mosaic(0x35 & 0x1f, false), Glyph::Char('A'), mosaic(0x15, true)));
        // held while colours change, until letters come
        assert_eq!((glyph(5), glyph(6), glyph(7)), (mosaic(0x15, true), mosaic(0x15, true), mosaic(0x15, true)));
        assert_eq!((glyph(8), glyph(9)), (Glyph::Blank, Glyph::Blank));
        assert_eq!(line(b"\x11\x7f").cell(1, 1).glyph, mosaic(0x3f, false));
    }

    #[test]
    fn large_letters() {
        let page = Sent::new(0x100, 0)
            .text(1, b"\x04\x1d\x07\x0dab")
            .text(2, b"not to be seen")
            .text(3, b"\x0fab")
            .text(23, b"\x0dz")
            .text(22, b"\x0ey");
        let screen = shown(page, &PLAIN);
        assert_eq!((screen.cell(1, 4).tall, &screen.cell(2, 4).glyph), (true, &Glyph::Covered));
        // the ground goes on below, also where nothing is large
        assert_eq!((screen.cell(2, 0).bg, screen.cell(2, 1).bg, &screen.cell(2, 0).glyph), (0, 4, &Glyph::Blank));
        let large = screen.cell(3, 1);
        assert!(
            large.tall
                && large.wide
                && [(3, 2), (4, 1), (4, 2)].iter().all(|&(l, c)| screen.cell(l, c).glyph == Glyph::Covered)
        );
        assert!(!screen.cell(23, 1).tall && screen.cell(22, 1).wide);
        assert_eq!(screen.text().lines().skip(1).collect::<Vec<_>>(), ["ab", "a", "y", "z"]);
    }

    #[test]
    fn hidden_text() {
        let page = || Sent::new(0x100, 0).text(1, b"why\x18because\x07!");
        assert_eq!(shown(page(), &PLAIN).text().lines().nth(1), Some("why !"));
        assert_eq!(shown(page(), &Options { reveal: true, ..PLAIN }).text().lines().nth(1), Some("why because !"));
    }

    #[test]
    fn boxes() {
        let page = Sent { boxed: true, ..Sent::new(0x150, 0).text(20, b"no\x0b\x0byes\x0a\x0ano") };
        let screen = shown(page, &PLAIN);
        assert_eq!((screen.boxed, screen.border), (true, TRANSPARENT));
        assert_eq!([0, 3, 4, 6, 9].map(|column| screen.cell(20, column).bg), [TRANSPARENT, 0, 0, 0, TRANSPARENT]);
        // no header either
        assert_eq!(screen.text(), "yes\n");
    }

    #[test]
    fn flashing() {
        let screen = line(b"\x08a\x09b");
        let flash = screen.cell(1, 1).flash.unwrap();
        assert!(screen.flashes() && screen.cell(1, 3).flash.is_none());
        assert_eq!([0, 499, 500, 999, 1000].map(|time| flash.color(7, 1, time)), [7, 7, 1, 1, 7]);
        let fast = Flash { kind: FlashKind::Inverted, phase: 2 };
        assert_eq!([0, 250, 500, 750].map(|time| fast.color(7, 1, time)), [1, 7, 1, 1]);
        assert_eq!(Flash { kind: FlashKind::Colors, phase: 1 }.color(1, 0, 0), 9);
    }

    #[test]
    fn numbers_of_pages() {
        let screen = line(b"100 12 1234 899-900 200\x01300");
        let numbers: Vec<_> =
            screen.numbers().iter().map(|&(line, column, page)| (line, column, page.number())).collect();
        assert_eq!(numbers, [(1, 0, 0x100), (1, 12, 0x899), (1, 20, 0x200), (1, 24, 0x300)]);
        assert!(screen.uses_first_column() && !line(b"\x01a").uses_first_column());
    }
}
