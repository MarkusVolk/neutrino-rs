//! DVB subtitles, EN 300 743: bitmaps with 4, 16 or 256 colours in regions of a page.
//! Not decoded, as in the old program: characters instead of pixels, zlib pictures, depth for 3D.

use crate::pes::Pes;
use crate::{Cue, Pts};
use std::collections::HashMap;
use std::time::Duration;

/// Pixels of all regions of a page together; a broken stream must not eat the memory.
const PIXELS_MAX: usize = 4 * 1920 * 1080;

/// A page of subtitles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The size of the screen that the positions are meant for.
    pub width: u32,
    pub height: u32,
    pub parts: Vec<Bitmap>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Premultiplied, 0xAARRGGBB.
    pub pixels: Vec<u32>,
}

impl Picture {
    /// Where a part belongs on a screen of another size: x, y, width, height.
    pub fn place(&self, part: &Bitmap, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let across = |x: u32| (u64::from(x) * u64::from(width) / u64::from(self.width)) as u32;
        let down = |y: u32| (u64::from(y) * u64::from(height) / u64::from(self.height)) as u32;
        let (x, y) = (across(part.x), down(part.y));
        // from edge to edge, so that parts that touch still do
        (x, y, across(part.x + part.width) - x, down(part.y + part.height) - y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Display {
    width: u32,
    height: u32,
    /// Of the window that the positions count from.
    left: u32,
    top: u32,
}

impl Default for Display {
    fn default() -> Self {
        Self { width: 720, height: 576, left: 0, top: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Depth {
    Two,
    Four,
    Eight,
}

#[derive(Debug)]
struct Region {
    width: usize,
    height: usize,
    depth: Depth,
    clut: u8,
    /// Object, left, top.
    objects: Vec<(u16, usize, usize)>,
    pixels: Vec<u8>,
}

#[derive(Clone, Debug)]
struct Clut {
    two: [u32; 4],
    four: [u32; 16],
    eight: [u32; 256],
}

impl Default for Clut {
    /// What a decoder uses for entries that were not sent, EN 300 743 chapter 10.
    fn default() -> Self {
        let bit = |i: usize, bit: usize, value: u32| if i & bit != 0 { value } else { 0 };
        let primary = |i: usize, value: u32| [1, 2, 4].map(|b| bit(i, b, value));
        let four = |i: usize| match i {
            0 => 0,
            1..8 => color(primary(i, 255), 255),
            _ => color(primary(i, 127), 255),
        };
        let eight = |i: usize| {
            let steps = |low, high, base| [1, 2, 4].map(|b| base + bit(i, b, low) + bit(i, b << 4, high));
            match i & 0x88 {
                _ if i == 0 => 0,
                _ if i < 8 => color(primary(i, 255), 63),
                0 => color(steps(85, 170, 0), 255),
                8 => color(steps(85, 170, 0), 127),
                0x80 => color(steps(43, 85, 127), 255),
                _ => color(steps(43, 85, 0), 255),
            }
        };
        Self {
            two: [0, 0xffff_ffff, 0xff00_0000, 0xff7f_7f7f],
            four: std::array::from_fn(four),
            eight: std::array::from_fn(eight),
        }
    }
}

impl Clut {
    fn get(&self, depth: Depth, pixel: u8) -> u32 {
        match depth {
            Depth::Two => self.two[usize::from(pixel & 3)],
            Depth::Four => self.four[usize::from(pixel & 15)],
            Depth::Eight => self.eight[usize::from(pixel)],
        }
    }
}

#[derive(Debug, Default)]
struct Page {
    timeout: Duration,
    /// Region, left, top.
    placed: Vec<(u8, u32, u32)>,
}

/// Decodes the subtitles of one language.
#[derive(Debug)]
pub struct Decoder {
    composition: u16,
    ancillary: u16,
    display: Display,
    /// Of the display set that is being received.
    page: Option<Page>,
    regions: HashMap<u8, Region>,
    cluts: HashMap<u8, Clut>,
}

impl Decoder {
    /// The two pages from the subtitling descriptor: a PID can carry several languages.
    pub fn new(composition: u16, ancillary: u16) -> Self {
        let (regions, cluts) = (HashMap::new(), HashMap::new());
        Self { composition, ancillary, display: Display::default(), page: None, regions, cluts }
    }

    /// After a zap or a jump.
    pub fn reset(&mut self) {
        *self = Self::new(self.composition, self.ancillary);
    }

    pub fn push(&mut self, pes: &Pes) -> Vec<Cue<Picture>> {
        let mut cues = Vec::new();
        let Some(mut data) = pes.data.strip_prefix(&[0x20, 0]) else { return cues };
        while let [0x0f, kind, page_high, page_low, high, low, rest @ ..] = data {
            let Some((segment, next)) = rest.split_at_checked(usize::from(u16::from_be_bytes([*high, *low]))) else {
                break;
            };
            data = next;
            let page = u16::from_be_bytes([*page_high, *page_low]);
            // what several languages share is on the ancillary page
            if page == self.composition || page == self.ancillary && matches!(kind, 0x12 | 0x13) {
                self.segment(*kind, segment);
                if *kind == 0x80 {
                    cues.extend(self.finish(pes.pts));
                }
            }
        }
        // some senders leave out the end segment
        cues.extend(self.finish(pes.pts));
        cues
    }

    fn segment(&mut self, kind: u8, data: &[u8]) {
        // a broken segment is left out, as far as it was not used already
        let _ = match kind {
            0x10 => self.page_composition(data),
            0x11 => self.region_composition(data),
            0x12 => self.clut(data),
            0x13 => self.object(data),
            0x14 => self.display_definition(data),
            _ => None,
        };
    }

    fn display_definition(&mut self, data: &[u8]) -> Option<()> {
        let mut data = Bits::new(data);
        data.take(4)?;
        let window = data.take(1)? == 1;
        data.take(3)?;
        let (width, height) = (data.take(16)? + 1, data.take(16)? + 1);
        let mut display = Display { width, height, left: 0, top: 0 };
        if window {
            display.left = data.take(16)?;
            data.take(16)?;
            display.top = data.take(16)?;
        }
        self.display = display;
        Some(())
    }

    fn page_composition(&mut self, data: &[u8]) -> Option<()> {
        let (&[timeout, state], regions) = data.split_first_chunk()?;
        // a mode change or a point to begin at: everything that is needed follows
        if state >> 2 & 3 != 0 {
            self.regions.clear();
            self.cluts.clear();
        }
        let position = |entry: &[u8; 6]| {
            let number = |at: usize| u32::from(u16::from_be_bytes([entry[at], entry[at + 1]]));
            (entry[0], number(2), number(4))
        };
        self.page = Some(Page {
            timeout: Duration::from_secs(timeout.into()),
            placed: regions.as_chunks::<6>().0.iter().map(position).collect(),
        });
        Some(())
    }

    fn region_composition(&mut self, data: &[u8]) -> Option<()> {
        let mut bits = Bits::new(data);
        let id = bits.take(8)? as u8;
        bits.take(4)?;
        let fill = bits.take(1)? == 1;
        bits.take(3)?;
        let (width, height) = (bits.take(16)? as usize, bits.take(16)? as usize);
        bits.take(3)?;
        let depth = match bits.take(3)? {
            1 => Depth::Two,
            2 => Depth::Four,
            3 => Depth::Eight,
            _ => return None,
        };
        bits.take(2)?;
        let clut = bits.take(8)? as u8;
        let (eight, four, two) = (bits.take(8)?, bits.take(4)?, bits.take(2)?);
        let ground = match depth {
            Depth::Two => two,
            Depth::Four => four,
            Depth::Eight => eight,
        } as u8;

        let mut objects = Vec::new();
        let mut rest = data.get(10..)?;
        while let [id_high, id_low, x_high, x_low, y_high, y_low, next @ ..] = rest {
            let place = |high: &u8, low: &u8| usize::from(u16::from_be_bytes([high & 0xf, *low]));
            objects.push((u16::from_be_bytes([*id_high, *id_low]), place(x_high, x_low), place(y_high, y_low)));
            // characters have two colours of their own
            rest = if matches!(x_high >> 6, 1 | 2) { next.get(2..).unwrap_or_default() } else { next };
        }

        let old = self.regions.remove(&id);
        let used: usize = self.regions.values().map(|region| region.pixels.len()).sum();
        let size = width * height;
        if size == 0 || used + size > PIXELS_MAX {
            return None;
        }
        // what was painted stays, unless the region is new or to be filled
        let pixels = match old {
            Some(old) if !fill && (old.width, old.height, old.depth) == (width, height, depth) => old.pixels,
            _ => vec![ground; size],
        };
        self.regions.insert(id, Region { width, height, depth, clut, objects, pixels });
        Some(())
    }

    fn clut(&mut self, data: &[u8]) -> Option<()> {
        let (&[id, _], mut rest) = data.split_first_chunk()?;
        let clut = self.cluts.entry(id).or_default();
        while let [entry, flags, next @ ..] = rest {
            let (y, cr, cb, t);
            (y, cr, cb, t, rest) = match next {
                [y, cr, cb, t, next @ ..] if flags & 1 != 0 => (*y, *cr, *cb, *t, next),
                [a, b, next @ ..] if flags & 1 == 0 => {
                    let short = u16::from_be_bytes([*a, *b]);
                    let [cr, cb] = [6, 2].map(|shift| ((short >> shift) as u8 & 0xf) << 4);
                    (a & 0xfc, cr, cb, b << 6, next)
                }
                _ => return None,
            };
            let color = if y == 0 { 0 } else { color(rgb(y, cr, cb), 255 - u32::from(t)) };
            let entry = usize::from(*entry);
            if flags & 0x80 != 0 && entry < 4 {
                clut.two[entry] = color;
            }
            if flags & 0x40 != 0 && entry < 16 {
                clut.four[entry] = color;
            }
            if flags & 0x20 != 0 {
                clut.eight[entry] = color;
            }
        }
        Some(())
    }

    fn object(&mut self, data: &[u8]) -> Option<()> {
        let (&[id_high, id_low, flags, top_high, top_low, bottom_high, bottom_low], pixels) =
            data.split_first_chunk()?;
        if flags >> 2 & 3 != 0 {
            return None;
        }
        let id = u16::from_be_bytes([id_high, id_low]);
        let keep_one = flags & 2 != 0;
        let (top, rest) = pixels.split_at_checked(u16::from_be_bytes([top_high, top_low]).into())?;
        let bottom = match u16::from_be_bytes([bottom_high, bottom_low]) {
            // both fields are the same
            0 => top,
            length => rest.get(..length.into())?,
        };
        for region in self.regions.values_mut() {
            for &(object, x, y) in &region.objects {
                if object == id {
                    let (width, height) = (region.width, region.height);
                    let mut painter =
                        Painter { pixels: &mut region.pixels, width, height, depth: region.depth, keep_one, x, y };
                    painter.field(top);
                    (painter.x, painter.y) = (x, y + 1);
                    painter.field(bottom);
                }
            }
        }
        Some(())
    }

    fn finish(&mut self, start: Option<Pts>) -> Option<Cue<Picture>> {
        let page = self.page.take()?;
        let Display { width, height, left, top } = self.display;
        let default = Clut::default();
        let parts: Vec<_> = page
            .placed
            .iter()
            .filter_map(|(id, x, y)| {
                let region = self.regions.get(id)?;
                let clut = self.cluts.get(&region.clut).unwrap_or(&default);
                let pixels: Vec<u32> = region.pixels.iter().map(|&pixel| clut.get(region.depth, pixel)).collect();
                let (x, y) = (x + left, y + top);
                (pixels.iter().any(|&pixel| pixel != 0)).then_some(Bitmap {
                    x,
                    y,
                    width: region.width as u32,
                    height: region.height as u32,
                    pixels,
                })
            })
            .collect();
        let show = (!parts.is_empty()).then_some(Picture { width, height, parts });
        Some(Cue { start, timeout: Some(page.timeout), show })
    }
}

struct Painter<'a> {
    pixels: &'a mut [u8],
    width: usize,
    height: usize,
    depth: Depth,
    /// Pixels of the colour 1 leave what is there.
    keep_one: bool,
    x: usize,
    y: usize,
}

impl Painter<'_> {
    /// Every other line of an object.
    fn field(&mut self, data: &[u8]) {
        let left = self.x;
        // how pixels with fewer bits than the region has are to be understood
        let mut two_to_four = [0, 7, 8, 15];
        let mut two_to_eight = [0, 0x77, 0x88, 0xff];
        let mut four_to_eight: [u8; 16] = std::array::from_fn(|i| i as u8 * 0x11);
        let mut bits = Bits::new(data);
        while let Some(kind) = bits.take(8) {
            let done = match kind {
                0x10 => match self.depth {
                    Depth::Two => self.two(&mut bits, None),
                    Depth::Four => self.two(&mut bits, Some(&two_to_four)),
                    Depth::Eight => self.two(&mut bits, Some(&two_to_eight)),
                },
                0x11 => match self.depth {
                    Depth::Two => None,
                    Depth::Four => self.four(&mut bits, None),
                    Depth::Eight => self.four(&mut bits, Some(&four_to_eight)),
                },
                0x12 if self.depth == Depth::Eight => self.eight(&mut bits),
                0x20 => bits.fill(&mut two_to_four, 4),
                0x21 => bits.fill(&mut two_to_eight, 8),
                0x22 => bits.fill(&mut four_to_eight, 8),
                0xf0 => {
                    self.x = left;
                    self.y += 2;
                    Some(())
                }
                _ => None,
            };
            if done.is_none() {
                break;
            }
            bits.align();
        }
    }

    fn run(&mut self, length: u32, color: u32, map: Option<&[u8]>) {
        let length = length as usize;
        if self.y < self.height && self.x < self.width && !(self.keep_one && color == 1) {
            let color = map.map_or(color as u8, |map| map[color as usize]);
            let line = self.y * self.width;
            self.pixels[line + self.x..line + (self.x + length).min(self.width)].fill(color);
        }
        self.x += length;
    }

    fn two(&mut self, bits: &mut Bits, map: Option<&[u8]>) -> Option<()> {
        loop {
            let (length, color) = match bits.take(2)? {
                0 if bits.take(1)? == 1 => (bits.take(3)? + 3, bits.take(2)?),
                0 if bits.take(1)? == 1 => (1, 0),
                0 => match bits.take(2)? {
                    0 => return Some(()),
                    1 => (2, 0),
                    2 => (bits.take(4)? + 12, bits.take(2)?),
                    _ => (bits.take(8)? + 29, bits.take(2)?),
                },
                color => (1, color),
            };
            self.run(length, color, map);
        }
    }

    fn four(&mut self, bits: &mut Bits, map: Option<&[u8]>) -> Option<()> {
        loop {
            let (length, color) = match bits.take(4)? {
                0 if bits.take(1)? == 0 => match bits.take(3)? {
                    0 => return Some(()),
                    length => (length + 2, 0),
                },
                0 if bits.take(1)? == 0 => (bits.take(2)? + 4, bits.take(4)?),
                0 => match bits.take(2)? {
                    0 => (1, 0),
                    1 => (2, 0),
                    2 => (bits.take(4)? + 9, bits.take(4)?),
                    _ => (bits.take(8)? + 25, bits.take(4)?),
                },
                color => (1, color),
            };
            self.run(length, color, map);
        }
    }

    fn eight(&mut self, bits: &mut Bits) -> Option<()> {
        loop {
            let (length, color) = match bits.take(8)? {
                0 if bits.take(1)? == 0 => match bits.take(7)? {
                    0 => return Some(()),
                    length => (length, 0),
                },
                0 => (bits.take(7)?, bits.take(8)?),
                color => (1, color),
            };
            self.run(length, color, None);
        }
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn take(&mut self, count: usize) -> Option<u32> {
        let end = self.at + count;
        if end > self.data.len() * 8 {
            return None;
        }
        let bit = |at: usize| u32::from(self.data[at / 8] >> (7 - at % 8) & 1);
        let value = (self.at..end).fold(0, |value, at| value << 1 | bit(at));
        self.at = end;
        Some(value)
    }

    fn fill(&mut self, table: &mut [u8], count: usize) -> Option<()> {
        for entry in table {
            *entry = self.take(count)? as u8;
        }
        Some(())
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
}

/// ITU-R BT.601, also for HD, as all decoders do it.
fn rgb(y: u8, cr: u8, cb: u8) -> [u32; 3] {
    let y = (i32::from(y) - 16) * 1192;
    let (cr, cb) = (i32::from(cr) - 128, i32::from(cb) - 128);
    [y + 1634 * cr, y - 833 * cr - 401 * cb, y + 2066 * cb].map(|c| ((c + 512) >> 10).clamp(0, 255) as u32)
}

fn color(rgb: [u32; 3], alpha: u32) -> u32 {
    let [r, g, b] = rgb.map(|c| (c * alpha + 127) / 255);
    alpha << 24 | r << 16 | g << 8 | b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(kind: u8, page: u16, data: &[u8]) -> Vec<u8> {
        let [high, low] = page.to_be_bytes();
        let [long, short] = (data.len() as u16).to_be_bytes();
        [&[0x0f, kind, high, low, long, short], data].concat()
    }

    fn data(segments: &[Vec<u8>]) -> Vec<u8> {
        [&[0x20, 0][..], &segments.concat(), &[0xff]].concat()
    }

    fn page(timeout: u8, state: u8, regions: &[(u8, u16, u16)]) -> Vec<u8> {
        let mut data = vec![timeout, state << 2];
        for (id, x, y) in regions {
            data.extend([&[*id, 0][..], &x.to_be_bytes(), &y.to_be_bytes()].concat());
        }
        segment(0x10, 1, &data)
    }

    /// `depth` as it is coded, 1 to 3.
    fn region(id: u8, fill: bool, size: (u16, u16), depth: u8, ground: u8, objects: &[(u16, u16, u16)]) -> Vec<u8> {
        let mut data = vec![id, if fill { 8 } else { 0 }];
        data.extend([size.0.to_be_bytes(), size.1.to_be_bytes()].concat());
        data.extend([depth << 5 | depth << 2, 0, ground, ground << 4 | (ground & 3) << 2]);
        for (id, x, y) in objects {
            data.extend([id.to_be_bytes(), x.to_be_bytes(), y.to_be_bytes()].concat());
        }
        segment(0x11, 1, &data)
    }

    fn object(id: u16, flags: u8, top: &[u8], bottom: &[u8]) -> Vec<u8> {
        let lengths = [(top.len() as u16).to_be_bytes(), (bottom.len() as u16).to_be_bytes()].concat();
        segment(0x13, 1, &[&id.to_be_bytes()[..], &[flags], &lengths, top, bottom].concat())
    }

    fn end() -> Vec<u8> {
        segment(0x80, 1, &[])
    }

    fn decode(decoder: &mut Decoder, segments: &[Vec<u8>]) -> Vec<Cue<Picture>> {
        decoder.push(&Pes { pts: Some(Pts::new(900)), data: &data(segments) })
    }

    /// Numbers of the default colours with 4 bits.
    fn pixels(cue: &Cue<Picture>) -> Vec<usize> {
        let clut = Clut::default();
        let part = &cue.show.as_ref().unwrap().parts[0];
        part.pixels.iter().map(|pixel| clut.four.iter().position(|color| color == pixel).unwrap()).collect()
    }

    fn bits(text: &str) -> Vec<u8> {
        let text: Vec<u8> = text.bytes().filter(|b| *b != b' ').collect();
        text.chunks(8).map(|byte| (0..8).fold(0, |v, i| v << 1 | u8::from(byte.get(i) == Some(&b'1')))).collect()
    }

    #[test]
    fn a_page() {
        let mut decoder = Decoder::new(1, 1);
        // one pixel, three of nothing, four of colour 9, one of nothing, two of nothing, end
        let top =
            [vec![0x11], bits("0011 0000 0001 0000 10 00 1001 0000 1100 0000 1101 0000 0000"), vec![0xf0]].concat();
        let bottom = [vec![0x11], bits("0000 1110 0011 0111 0000 0000"), vec![0xf0]].concat();
        let set = [
            page(5, 2, &[(7, 100, 400)]),
            region(7, true, (12, 4), 2, 2, &[(3, 1, 0)]),
            object(3, 0, &top, &bottom),
            end(),
        ];
        let cues = decode(&mut decoder, &set);
        assert_eq!(cues.len(), 1);
        assert_eq!((cues[0].start, cues[0].timeout), (Some(Pts::new(900)), Some(Duration::from_secs(5))));
        let picture = cues[0].show.as_ref().unwrap();
        assert_eq!((picture.width, picture.height), (720, 576));
        assert_eq!((picture.parts[0].x, picture.parts[0].y, picture.parts[0].width), (100, 400, 12));
        let lines = [[2, 3, 0, 0, 0, 9, 9, 9, 9, 0, 0, 0], [2, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7], [2; 12], [2; 12]];
        assert_eq!(pixels(&cues[0]), lines.concat());
        // the next page keeps what is painted and adds to it
        let set = [
            page(5, 0, &[(7, 0, 0)]),
            region(7, false, (12, 4), 2, 1, &[(4, 11, 2)]),
            object(4, 0, &[0x11, 0x50, 0], &[]),
        ];
        let cues = decode(&mut decoder, &set);
        let last = [[2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 5]; 2];
        assert_eq!(pixels(&cues[0]), [lines[0], lines[1], last[0], last[1]].concat());
        // and an empty one clears
        assert_eq!(decode(&mut decoder, &[page(5, 0, &[]), end()])[0].show, None);
        // nothing without a page
        assert_eq!(decode(&mut decoder, &[end()]), vec![]);
    }

    #[test]
    fn strings_of_all_depths() {
        let mut decoder = Decoder::new(1, 1);
        // 2 bits: one of 1, one, two and 3 of 0, then 12 of 2
        let two = [vec![0x10], bits("01 00 01 00 00 01 00 1 000 00 00 00 10 0000 10 00 00 00")].concat();
        let set = [page(5, 2, &[(0, 0, 0)]), region(0, true, (20, 1), 2, 3, &[(0, 0, 0)]), object(0, 0, &two, &[])];
        let want = [vec![7], vec![0; 6], vec![8; 12], vec![3]].concat();
        // both fields come from the same data, but there is only one line
        assert_eq!(pixels(&decode(&mut decoder, &set)[0]), want);
        // with a table of its own, and colour 1 left out
        let mapped = [vec![0x20, 0x12, 0x34], two.clone()].concat();
        let set = [page(5, 2, &[(0, 0, 0)]), region(0, true, (20, 1), 2, 3, &[(0, 0, 0)]), object(0, 2, &mapped, &[])];
        let want = [vec![3], vec![1; 6], vec![3; 13]].concat();
        assert_eq!(pixels(&decode(&mut decoder, &set)[0]), want);
        // 8 bits
        let eight = [0x12, 0xff, 0x00, 0x02, 0x00, 0x83, 0x11, 0x00, 0x00, 0xf0];
        let set = [page(5, 2, &[(0, 0, 0)]), region(0, true, (7, 1), 3, 0x22, &[(0, 0, 0)]), object(0, 0, &eight, &[])];
        let clut = Clut::default().eight;
        let want = [0xff, 0, 0, 0x11, 0x11, 0x11, 0x22].map(|i: usize| clut[i]);
        assert_eq!(decode(&mut decoder, &set)[0].show.as_ref().unwrap().parts[0].pixels, want);
        // the longest runs, cut at the edge
        let long = [vec![0x11], bits("0000 1111 11111111 0100")].concat();
        let set = [page(5, 2, &[(0, 0, 0)]), region(0, true, (300, 1), 2, 1, &[(0, 0, 0)]), object(0, 0, &long, &[])];
        assert_eq!(pixels(&decode(&mut decoder, &set)[0]), [vec![4; 280], vec![1; 20]].concat());
    }

    #[test]
    fn colors() {
        let set = |entry: &[u8]| {
            let clut = segment(0x12, 2, &[&[0, 0][..], entry].concat());
            [page(5, 2, &[(0, 0, 0)]), region(0, true, (1, 1), 2, 6, &[]), clut, end()]
        };
        let color = |entry: &[u8]| {
            let cue = decode(&mut Decoder::new(1, 2), &set(entry)).remove(0);
            cue.show.map(|picture| picture.parts[0].pixels[0])
        };
        assert_eq!(color(&[6, 0x5f, 235, 128, 128, 0]), Some(0xffff_ffff));
        assert_eq!(color(&[6, 0x5f, 81, 240, 90, 0]), Some(0xfffe_0000));
        assert_eq!(color(&[6, 0x5f, 235, 128, 128, 127]), Some(0x8080_8080));
        // Y 0 is transparent whatever the rest says
        assert_eq!(color(&[6, 0x5f, 0, 128, 128, 0]), None);
        // the short form: Y 57, Cr 8, Cb 8, T 0
        assert_eq!(color(&[6, 0x5e, 57 << 2 | 2, 8 << 2]), Some(0xfff7_f7f7));
        // not for this depth, and a page that is not ours
        assert_eq!(color(&[6, 0x3f, 0, 128, 128, 0]), Some(0xff00_ffff));
        let cue = decode(&mut Decoder::new(1, 3), &set(&[6, 0x5f, 0, 128, 128, 0])).remove(0);
        assert_eq!(cue.show.unwrap().parts[0].pixels, [0xff00_ffff]);
        assert_eq!(decode(&mut Decoder::new(9, 2), &set(&[])), vec![]);
    }

    #[test]
    fn screens_of_other_sizes() {
        let define = segment(0x14, 1, &[8, 0x07, 0x7f, 0x04, 0x37, 0, 100, 7, 0, 0, 50, 4, 0]);
        let set = [define, page(5, 2, &[(0, 10, 20)]), region(0, true, (30, 6), 1, 1, &[]), end()];
        let picture = decode(&mut Decoder::new(1, 1), &set).remove(0).show.unwrap();
        let part = &picture.parts[0];
        assert_eq!((picture.width, picture.height, part.x, part.y), (1920, 1080, 110, 70));
        assert_eq!(picture.place(part, 1920, 1080), (110, 70, 30, 6));
        assert_eq!(picture.place(part, 1280, 720), (73, 46, 20, 4));
    }

    #[test]
    fn broken_streams() {
        let mut decoder = Decoder::new(1, 1);
        let huge: Vec<_> = (0..=255).map(|id| region(id, true, (0xffff, 0xffff), 3, 1, &[])).collect();
        assert_eq!(decode(&mut decoder, &[vec![page(5, 2, &[(0, 0, 0)])], huge].concat())[0].show, None);
        // cut everywhere, and with bits turned around
        let set = [
            segment(0x14, 1, &[8, 2, 0xcf, 2, 0x3f, 0, 1, 0, 9, 0, 1, 0, 9]),
            page(5, 2, &[(7, 0xffff, 0xffff)]),
            region(7, true, (12, 4), 2, 2, &[(3, 0xfff, 0xfff), (3, 0, 0)]),
            segment(0x12, 1, &[0, 0, 6, 0x5f, 81, 240, 90, 0, 5, 0x5e, 1, 2]),
            object(3, 0, &[0x11, 0x0d, 0x12, 0x20, 0x12, 0x10, 0x34], &[0x11, 0x0e, 0x37, 0]),
            end(),
        ];
        let good = data(&set);
        for at in 0..good.len() {
            let mut decoder = Decoder::new(1, 1);
            decoder.push(&Pes { pts: None, data: &good[..at] });
            for mask in [0xff, 0x80, 0x10, 1] {
                let mut bad = good.clone();
                bad[at] ^= mask;
                for cue in decoder.push(&Pes { pts: None, data: &bad }) {
                    if let Some(picture) = cue.show {
                        for part in &picture.parts {
                            picture.place(part, 1280, 720);
                        }
                    }
                }
            }
        }
    }
}
