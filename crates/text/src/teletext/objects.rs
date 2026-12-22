//! Level 2.5: colours, characters and objects that packets 26 to 29 and pages of data add to a page, EN 300 706
//! chapters 12 and 13. As far as the old program shows it: no side panels.

use super::coding::nibble;
use super::screen::{LINES, Raw, Set, Setting};
use super::store::{COLUMNS, Page, Store};
use super::{Charset, PageId, PageNumber};

/// Where the packets 26 begin, counted in triplets.
const OWN: usize = 13 * 23;
const LAST: usize = 506;
const DEPTH_MAX: u8 = 8;
/// Objects can call others and themselves; a broken page must not take for ever.
const TRIPLETS_MAX: usize = 20_000;
/// The row address 40 is the last row.
const ROW: u32 = 40;

const BLACK: u8 = 0;

/// Added to the colours of the plain codes.
const REMAP: [(u8, u8); 8] = [(0, 0), (0, 8), (0, 16), (8, 8), (8, 16), (16, 8), (16, 16), (16, 24)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Changes last until the page itself changes.
    Active,
    /// Changes last as long as the object says something in the row.
    Adaptive,
    /// Shows only its own characters.
    Passive,
}

impl Kind {
    fn new(bits: usize) -> Self {
        [Self::Passive, Self::Active, Self::Adaptive][bits % 3]
    }
}

/// A place in the tables of a page of objects.
#[derive(Clone, Copy, Debug)]
struct Pointer {
    global: bool,
    sub: u8,
    packet: usize,
    triplet: usize,
    high: bool,
}

struct Objects<'a> {
    store: &'a Store,
    cells: &'a mut [Raw; LINES * COLUMNS],
    row_colors: [u8; LINES],
    screen_color: u8,
    /// Own and global objects.
    pages: [Option<PageNumber>; 2],
    depth: u8,
    left: usize,
}

pub(super) fn enhance(store: &Store, id: PageId, page: &Page, cells: &mut [Raw; LINES * COLUMNS]) -> Setting {
    let extension = page.extension.as_deref().or(store.extension(id.page.magazine())).cloned();
    let color = |color: Option<u8>| color.unwrap_or(BLACK);
    let row_color = color(extension.as_ref().map(|extension| extension.row_color));
    if let Some(extension) = &extension {
        let (fg, bg) = REMAP[usize::from(extension.remap & 7)];
        for cell in cells.iter_mut() {
            cell.fg += fg;
            if !extension.no_black || cell.bg != BLACK || cell.real_black {
                cell.bg += bg;
            }
        }
    }

    let [mut global, mut own, mut global_drawings, mut own_drawings] = page.linked;
    let mut defaults: [Vec<Pointer>; 3] = Default::default();
    let table = PageNumber::new(id.page.number() & 0xf00 | 0xfe).map(|page| PageId { page, sub: 0 });
    if let (Some(table), Some(index)) = (table.and_then(|table| store.page(table)), id.page.index()) {
        // two nibbles for each page, then 8 links to objects and 8 to characters
        let read = |at: usize| table.row(1 + at / COLUMNS).and_then(|row| nibble(row[at % COLUMNS]));
        let link = |at: usize| {
            let digits = [read(at)?, read(at + 1)?, read(at + 2)?];
            let page = PageNumber::in_magazine(digits[0] & 7, digits[1] << 4 | digits[2])?;
            (digits[1..] != [0xf, 0xf]).then_some(page)
        };
        // it has the last word if it says so
        let first = |at: usize| read(at).is_some_and(|bits| bits & 8 != 0);
        let mut link_objects = |at: usize, target: &mut Option<PageNumber>, is_global: bool| {
            if target.is_some() && first(at) {
                return;
            }
            *target = link(at);
            if target.is_none() || page.has_additions() {
                return;
            }
            // objects for pages that call none themselves; the second one goes first
            for default in [0, 1] {
                let which = || {
                    let kind = read(at + 5)? >> (2 * default) & 3;
                    let (sub, bits) = (read(at + 6 + 2 * default)?, read(at + 7 + 2 * default)?);
                    let triplet = usize::from(3 * (bits >> 1 & 3) + kind);
                    let packet = usize::from(bits >> 3) + 1;
                    (kind != 0)
                        .then_some((kind, Pointer { global: is_global, sub, packet, triplet, high: bits & 1 == 1 }))
                };
                if let Some((kind, pointer)) = which() {
                    defaults[usize::from(kind - 1)].push(pointer);
                }
            }
        };
        let choice = 2 * (index % 100);
        let (objects, drawings) = (read(choice).unwrap_or(0), read(choice + 1).unwrap_or(0));
        if objects & 8 != 0 {
            link_objects(18 * COLUMNS, &mut global, true);
        }
        if objects & 7 != 0 {
            link_objects(18 * COLUMNS + 10 * usize::from(objects & 7), &mut own, false);
        }
        for (used, at, target) in [
            (drawings & 8 != 0, 0, &mut global_drawings),
            (drawings & 7 != 0, 4 * usize::from(drawings & 7), &mut own_drawings),
        ] {
            let at = 20 * COLUMNS + at;
            if used && !(target.is_some() && first(at)) {
                *target = link(at);
            }
        }
    }

    let mut objects = Objects {
        store,
        cells,
        row_colors: [row_color; LINES],
        screen_color: color(extension.as_ref().map(|extension| extension.screen_color)),
        pages: [own, global],
        depth: 0,
        left: TRIPLETS_MAX,
    };
    for pointer in defaults.iter().flatten() {
        objects.call(*pointer, (0, 0));
    }
    if page.has_additions() {
        objects.run(page, OWN, Kind::Active, (0, 0));
    }
    let Objects { row_colors, screen_color, .. } = objects;
    Setting { extension, row_colors, screen_color, custom: [global_drawings, own_drawings] }
}

impl<'a> Objects<'a> {
    fn call(&mut self, pointer: Pointer, origin: (usize, usize)) {
        let Some(page) = self.pages[usize::from(pointer.global)] else { return };
        let Some(page) = self.store.page(PageId { page, sub: pointer.sub }) else { return };
        let at = 1 + 3 * pointer.triplet;
        let Some(bytes) = page.row(pointer.packet).and_then(|row| row.get(at..at + 3)) else { return };
        let Some(starts) = super::coding::triplet(bytes) else { return };
        let start = if pointer.high { starts >> 9 } else { starts & 0x1ff } as usize;
        self.run(page, start, Kind::new(pointer.triplet), origin);
    }

    /// `start` is the first triplet of the object, `origin` the row and column it counts from.
    fn run(&mut self, page: &Page, start: usize, kind: Kind, origin: (usize, usize)) {
        if self.depth == DEPTH_MAX {
            return;
        }
        self.depth += 1;
        self.object(page, start, kind, origin);
        self.depth -= 1;
    }

    fn object(&mut self, page: &Page, start: usize, kind: Kind, origin: (usize, usize)) {
        let (mut row, mut column) = (0, 0);
        // moves the next object
        let mut shift = (0, 0);
        // the subpages with the global and own characters
        let mut drawings = [0; 2];
        let mut pen = Raw { real_black: true, ..Raw::START };
        // how far changes go in this row
        let mut reach = None;
        for number in start..=LAST {
            let Some(triplet) = page.triplet(number).filter(|_| self.left > 0) else { return };
            self.left -= 1;
            let (address, mode, data) = (triplet & 0x3f, triplet >> 6 & 0x1f, (triplet >> 11 & 0x7f) as u8);
            let is_first = number == start;
            if address < ROW {
                shift = (0, 0);
                // something for video recorders
                if mode == 0x06 {
                    continue;
                }
                column = address as usize;
                let (line, x) = (origin.0 + row, origin.1 + column);
                if line >= LINES || x >= COLUMNS {
                    continue;
                }
                let cells = &mut self.cells[line * COLUMNS..][..COLUMNS];
                let end = match kind {
                    Kind::Passive => None,
                    Kind::Active => Some(COLUMNS - 1),
                    Kind::Adaptive => {
                        Some((origin.1 + *reach.get_or_insert_with(|| last_column(page, number))).clamp(x, COLUMNS - 1))
                    }
                };
                apply(cells, x, end, kind, &mut pen, mode, data, drawings);
                continue;
            }

            let to_row = if address == ROW { LINES - 1 } else { (address - ROW) as usize };
            if mode != 0x10 && !matches!(mode, 0x11..=0x13) {
                shift = (0, 0);
            }
            let color = data & 0x1f;
            match mode {
                0x00 if data >> 5 == 0 => self.screen_color = color,
                0x01 => {
                    (row, column, reach) = (to_row, 0, None);
                    self.color_rows(kind, origin.0 + row, data);
                }
                0x04 => {
                    (row, reach) = (to_row, None);
                    if data < 40 {
                        column = data.into();
                    }
                }
                0x07 if address == 0x3f => {
                    (row, column, reach) = (0, 0, None);
                    self.color_rows(kind, origin.0, data);
                }
                0x10 => shift = ((address - ROW) as usize, usize::from(data)),
                0x11..=0x13 => {
                    let place = (origin.0 + row + shift.0, origin.1 + column + shift.1);
                    shift = (0, 0);
                    // the others are in a side panel
                    if place.1 < COLUMNS {
                        let kind = (mode & 3) as usize;
                        if address & 0x10 != 0 {
                            let pointer = Pointer {
                                global: address & 8 != 0,
                                sub: data & 0xf,
                                packet: (address & 3) as usize + 1,
                                triplet: usize::from(data >> 5 & 3) * 3 + kind,
                                high: data >> 4 & 1 == 1,
                            };
                            self.call(pointer, place);
                        } else if address & 8 != 0 {
                            let designation = (address as usize & 1) << 3 | usize::from(data >> 4);
                            let own = OWN + 13 * designation + usize::from(data & 0xf);
                            self.run(page, own, Kind::new(kind), place);
                        }
                    }
                }
                // the definition of the next object; the first one is the own
                0x15..=0x17 if address & 8 != 0 && !is_first => return,
                0x18 if data & 0x10 != 0 => drawings[usize::from(data >> 6 & 1)] = data & 0xf,
                0x1f if !is_first => return,
                _ => {}
            }
        }
    }

    fn color_rows(&mut self, kind: Kind, row: usize, data: u8) {
        let rows = match data >> 5 {
            0 => row..row + 1,
            3 => row..LINES,
            _ => return,
        };
        if kind == Kind::Active
            && let Some(rows) = self.row_colors.get_mut(rows)
        {
            rows.fill(data & 0x1f);
        }
    }
}

/// What an adaptive object says in the row from there on.
fn last_column(page: &Page, from: usize) -> usize {
    let mut last = 0;
    for triplet in (from..=LAST).map_while(|number| page.triplet(number)) {
        let (address, mode) = (triplet & 0x3f, triplet >> 6 & 0x1f);
        if address >= ROW && matches!(mode, 0x01 | 0x04 | 0x07 | 0x15..=0x17 | 0x1f) {
            break;
        }
        if address < ROW && mode != 0x06 {
            last = address as usize;
        }
    }
    last
}

/// Changes a cell, or also those behind it up to `end`; a passive object changes its pen and puts that down.
#[allow(clippy::too_many_arguments)]
fn apply(
    cells: &mut [Raw],
    x: usize,
    end: Option<usize>,
    kind: Kind,
    pen: &mut Raw,
    mode: u32,
    data: u8,
    drawings: [u8; 2],
) {
    let color = data & 0x1f;
    let reserved = data >> 5 != 0;
    let mut put = |code: Option<u8>, change: &dyn Fn(&mut Raw)| {
        if end.is_some() {
            change(&mut cells[x]);
        } else {
            change(pen);
            cells[x] = Raw { code: cells[x].code, ..*pen };
        }
        if let Some(code) = code {
            cells[x].code = code;
        }
    };
    let character = |cell: &mut Raw, set: Set, mark: u8, plain: bool| {
        (cell.set, cell.mark, cell.plain) = (set, mark, plain);
    };
    match mode {
        0x00 | 0x03 if !reserved => {
            let Some(end) = end else {
                *if mode == 0 { &mut pen.fg } else { &mut pen.bg } = color;
                return;
            };
            let read = |cell: &Raw| if mode == 0 { cell.fg } else { cell.bg };
            let old = read(&cells[x]);
            for cell in cells[x..=end].iter_mut().take_while(|cell| kind != Kind::Active || read(cell) == old) {
                if mode == 0 {
                    cell.fg = color;
                } else {
                    cell.bg = color;
                    cell.real_black |= color == BLACK;
                }
            }
        }
        0x01 if data >= 0x20 => put(Some(data), &|cell| {
            let set = if cell.set == Set::Separated { Set::Separated } else { Set::Mosaic };
            character(cell, set, 0, false);
        }),
        0x02 | 0x0b if data >= 0x20 => put(Some(data), &|cell| character(cell, Set::Smooth, 0, false)),
        0x07 if !reserved => put(None, &|cell| cell.flash = color),
        0x08 => put(None, &|cell| cell.charset = Some(Charset::of_designation(data & 0x3f))),
        0x09 if data >= 0x20 => put(Some(data), &|cell| character(cell, Set::Primary, 0, true)),
        0x0c => {
            let change = |cell: &mut Raw| {
                cell.inverted = data & 0x10 != 0 && !cell.inverted;
                cell.concealed |= data & 4 != 0;
                match (cell.set, data & 0x20 != 0) {
                    (Set::Mosaic | Set::Separated, separated) => {
                        cell.set = if separated { Set::Separated } else { Set::Mosaic };
                    }
                    (_, underline) => cell.underline = underline,
                }
                (cell.wide, cell.tall, cell.boxed) = (data & 0x40 != 0, data & 1 != 0, data & 2 != 0);
                cell.real_black &= !cell.boxed;
            };
            match end {
                Some(end) => cells[x..=end].iter_mut().for_each(change),
                None => change(pen),
            }
        }
        0x0d => {
            let own = data & 0x40 != 0;
            let set = Set::Custom { own, sub: drawings[usize::from(own)] };
            put(Some(data & 0x3f), &|cell| character(cell, set, 0, false));
        }
        0x0f if data >= 0x20 => put(Some(data), &|cell| character(cell, Set::Supplement, 0, false)),
        0x10..=0x1f if data >= 0x20 => {
            let code = if (mode, data) == (0x10, 0x2a) { b'@' } else { data };
            put(Some(code), &|cell| character(cell, Set::Primary, (mode & 0xf) as u8, true));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::screen::{Glyph, Options, Screen, TRANSPARENT, decode};
    use super::super::testing::*;
    use super::*;

    const LEVEL: Options = Options { charset: None, level_2_5: true, reveal: false };

    fn t(address: u32, mode: u32, data: u32) -> u32 {
        address | mode << 6 | data << 11
    }

    fn row(row: u32) -> u32 {
        t(ROW + row % 24, 4, 0)
    }

    fn shown(pages: Vec<Sent>) -> Screen {
        decode(&store(&pages), id(0x100, 0), &LEVEL).unwrap()
    }

    fn with(values: &[u32]) -> Sent {
        Sent::new(0x100, 0).text(1, b"abcdef").row(26, triplets(0, values))
    }

    #[test]
    fn letters_with_marks() {
        let screen = shown(vec![with(&[
            row(1),
            t(0, 0x12, 0x65),
            t(1, 0x1f, 0x53),
            t(2, 0x12, 0x78),
            t(3, 0x0f, 0x38),
            t(4, 0x10, 0x2a),
            t(5, 9, 0x5b),
        ])]);
        let glyphs = [0, 1, 2, 3, 4, 5].map(|column| screen.cell(1, column).glyph.clone());
        let marked = Glyph::Marked('x', Charset::Latin.supplement(0x42));
        assert_eq!(
            glyphs,
            [Glyph::Char('é'), Glyph::Char('Š'), marked, Glyph::Char('÷'), Glyph::Char('@'), Glyph::Char('[')]
        );
        // not at level 1.5 of the menu
        let plain =
            decode(&store(&[with(&[row(1), t(0, 0x12, 0x65)])]), id(0x100, 0), &Options { level_2_5: false, ..LEVEL })
                .unwrap();
        assert_eq!(plain.cell(1, 0).glyph, Glyph::Char('a'));
    }

    #[test]
    fn colors() {
        let screen =
            shown(vec![with(&[t(0x3f, 0, 9), row(1), t(1, 0, 17), t(2, 3, 18), t(4, 0x0c, 0x20), t(5, 0x0c, 0x10)])]);
        let colors = |column| (screen.cell(1, column).fg, screen.cell(1, column).bg);
        assert_eq!([0, 1, 2, 5].map(colors), [(7, 0), (17, 0), (17, 18), (18, 17)]);
        assert!(screen.cell(1, 4).underline && !screen.cell(1, 5).underline);
        assert_eq!(screen.border, 9);
        // the ground of whole rows shows where the page has colour 8
        let screen = shown(vec![with(&[t(ROW + 2, 1, 0x60 | 5), t(3, 3, 8), row(1), t(0, 3, 8)])]);
        assert_eq!((screen.cell(2, 3).bg, screen.cell(1, 0).bg), (5, 0));
        assert_eq!(shown(vec![with(&[t(ROW + 1, 1, 8), t(3, 3, 8)])]).cell(1, 3).bg, TRANSPARENT);
    }

    #[test]
    fn graphics() {
        let screen = shown(vec![with(&[row(1), t(0, 1, 0x35), t(1, 2, 0x20), t(2, 0x0b, 0x5b)])]);
        assert_eq!(screen.cell(1, 0).glyph, Glyph::Mosaic { blocks: 0x15, separated: false });
        assert_eq!((&screen.cell(1, 1).glyph, &screen.cell(1, 2).glyph), (&Glyph::Smooth(0x20), &Glyph::Char('→')));
    }

    #[test]
    fn own_objects() {
        // the page calls an object further down in the same packets
        let call = t(ROW, 0x13, 5);
        let object = [t(ROW, 0x17, 5), t(0, 9, 0x58), t(1, 9, 0x59)];
        let values =
            [&[row(1), t(2, 0, 7), call, t(0x3f, 0x1f, 0x7f)][..], &[0x3f | 0x1f << 6 | 0x7f << 11], &object].concat();
        let screen = shown(vec![with(&values)]);
        assert_eq!(screen.text().lines().nth(1), Some("abXYef"));
        // one that calls itself comes to an end
        let endless = [row(1), t(0, 9, 0x58), t(ROW, 0x11, 0), t(ROW, 0x11, 0)];
        assert_eq!(shown(vec![with(&endless)]).cell(1, 0).glyph, Glyph::Char('X'));
    }

    #[test]
    fn objects_and_characters_of_other_pages() {
        // the table 1FE: page 100 uses the object page 1 (1A0) and the characters 1 (1B0)
        let mut table = [0; 24 * 40];
        table[..2].copy_from_slice(&[1, 1]);
        // the first default object: passive, subpage 0, packet 1, the lower half of triplet 3
        table[18 * 40 + 10..][..8].copy_from_slice(&[1, 0xa, 0, 0, 0, 3, 0, 0]);
        table[20 * 40 + 4..][..3].copy_from_slice(&[1, 0xb, 0]);
        let mut pages = vec![Sent::new(0x1fe, 0)];
        for (number, values) in (1..).zip(table.chunks(40)) {
            pages[0].rows.push((number, nibbles(values)));
        }
        // it starts at the first triplet of row 3
        let object = [row(1), t(4, 9, 0x5a), t(5, 0x0d, 0x40)];
        let shifted = |values: &[u32]| {
            let mut bytes = [0; 40];
            for (bytes, value) in
                bytes[1..].as_chunks_mut::<3>().0.iter_mut().zip(values.iter().chain(std::iter::repeat(&0x3ffff)))
            {
                bytes.copy_from_slice(&super::super::coding::tests::protect(*value));
            }
            bytes
        };
        pages.push(Sent::new(0x1a0, 0).row(1, shifted(&[0; 13])).row(3, shifted(&object)));
        pages.push(Sent::new(0x1b0, 0).text(1, &[b'@' | 0x20, b'@' | 1].repeat(10)));
        pages.push(Sent::new(0x100, 0).text(1, b"abcdef"));
        let screen = shown(pages);
        assert_eq!(screen.cell(1, 4).glyph, Glyph::Char('Z'));
        assert_eq!(screen.cell(1, 5).glyph, Glyph::Custom(Box::new([0x801; 10])));
    }

    #[test]
    fn broken_objects() {
        let mut seed = 7u32;
        for _ in 0..3000 {
            let mut random = || {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                seed >> 8 & 0x3ffff
            };
            let mut page = Sent::new(0x100, 0);
            for designation in 0..4 {
                page = page.row(26, triplets(designation, &std::array::from_fn::<_, 13, _>(|_| random())));
            }
            let linked: Vec<_> = (0..8).map(|_| random() | 4).collect();
            let other = Sent::new(0x1a0, 0).row(1, triplets(0, &linked)).row(3, triplets(0, &linked));
            shown(vec![other, page.row(28, triplets(0, &linked)).row(27, triplets(4, &linked))]);
        }
    }
}
