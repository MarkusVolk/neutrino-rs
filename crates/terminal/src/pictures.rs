//! Pictures are kept in pieces of the size of a cell. The cells have letters that nobody types, one for each piece, so
//! the pieces scroll and go as text does.

use crate::sixel::{Picture, Sixel};
use nn_ui::{Canvas, Rect};
use std::collections::VecDeque;

/// Of the last of the private planes, as the fonts with icons use the one before.
const FIRST: u32 = 0x10_0000;
const PIECES: u32 = 0xfffe;

struct Kept {
    /// The number of its first piece.
    first: u32,
    columns: u32,
    rows: u32,
    picture: Picture,
}

impl Kept {
    /// The place of a piece in it.
    fn place(&self, piece: u32) -> Option<(usize, usize)> {
        let at = (piece + PIECES - self.first) % PIECES;
        (at < self.columns * self.rows).then(|| ((at % self.columns) as usize, (at / self.columns) as usize))
    }
}

pub struct Pictures {
    cell: (usize, usize),
    /// More pixels are not kept.
    most: usize,
    next: u32,
    kept: VecDeque<Kept>,
}

pub fn is_piece(letter: char) -> bool {
    (FIRST..FIRST + PIECES).contains(&u32::from(letter))
}

impl Pictures {
    pub fn new(cell: (usize, usize), screen: (usize, usize)) -> Self {
        Self { cell, most: 2 * screen.0 * screen.1, next: 0, kept: VecDeque::new() }
    }

    /// The answer are the letters for its rows.
    pub fn keep(&mut self, picture: Picture) -> Vec<Vec<char>> {
        let columns = picture.width.div_ceil(self.cell.0) as u32;
        let rows = picture.height.div_ceil(self.cell.1) as u32;
        let first = self.next;
        self.next = (first + columns * rows) % PIECES;
        self.kept.push_back(Kept { first, columns, rows, picture });
        let pixels = |kept: &VecDeque<Kept>| kept.iter().map(|kept| kept.picture.pixels.len()).sum::<usize>();
        let pieces = |kept: &VecDeque<Kept>| kept.iter().map(|kept| kept.columns * kept.rows).sum::<u32>();
        while self.kept.len() > 1 && (pixels(&self.kept) > self.most || pieces(&self.kept) > PIECES) {
            self.kept.pop_front();
        }
        let letter = |at: u32| char::from_u32(FIRST + (first + at) % PIECES).unwrap_or(' ');
        (0..rows).map(|row| (0..columns).map(|column| letter(row * columns + column)).collect()).collect()
    }

    /// Draws the piece with its corner at `x`, `y`.
    pub fn draw(&self, canvas: &mut Canvas, letter: char, x: i32, y: i32) {
        let piece = u32::from(letter) - FIRST;
        let Some((kept, (column, row))) = self.kept.iter().rev().find_map(|kept| Some((kept, kept.place(piece)?)))
        else {
            return;
        };
        let picture = &kept.picture;
        let (left, top) = (column * self.cell.0, row * self.cell.1);
        let (right, bottom) = ((left + self.cell.0).min(picture.width), (top + self.cell.1).min(picture.height));
        for (at, line) in picture.pixels.chunks_exact(picture.width).enumerate().take(bottom).skip(top) {
            for (dx, run) in line[left..right].chunk_by(|a, b| a == b).scan(0, |x, run| {
                *x += run.len();
                Some((*x - run.len(), run))
            }) {
                if run[0] != 0 {
                    canvas.fill(Rect::new(x + dx as i32, y + (at - top) as i32, run.len() as i32, 1), run[0]);
                }
            }
        }
    }
}

/// What the output of the program consists of.
#[derive(Debug, PartialEq, Eq)]
pub enum Part<'b> {
    Text(&'b [u8]),
    Picture(Picture),
}

enum Within {
    Text,
    /// ESC came.
    Escape,
    /// The head of a device control string.
    Head(Vec<u8>),
    Sixel(Box<Sixel>),
}

/// Takes the pictures out of the output, wherever that is cut.
pub struct Splitter {
    within: Within,
    most: (usize, usize),
    ground: u32,
}

const ESC: u8 = 0x1b;

impl Splitter {
    pub fn new(most: (usize, usize), ground: u32) -> Self {
        Self { within: Within::Text, most, ground }
    }

    pub fn split(&mut self, bytes: &[u8], mut take: impl FnMut(Part)) {
        // where the text begins that was not handed on yet
        let mut from = 0;
        for (at, &byte) in bytes.iter().enumerate() {
            match &mut self.within {
                Within::Text => {
                    if byte == ESC {
                        take(Part::Text(&bytes[from..at]));
                        self.within = Within::Escape;
                    }
                    continue;
                }
                Within::Escape if byte == b'P' => self.within = Within::Head(Vec::new()),
                Within::Escape => {
                    take(Part::Text(&[ESC, byte]));
                    self.within = Within::Text;
                }
                Within::Head(head) if (b'0'..=b';').contains(&byte) && head.len() < 64 => head.push(byte),
                Within::Head(head) if byte == b'q' => {
                    self.within = Within::Sixel(Box::new(Sixel::new(head, self.most)));
                }
                Within::Head(head) => {
                    // another string, which the parser knows how to skip
                    take(Part::Text(&[&[ESC, b'P'], &head[..]].concat()));
                    self.within = Within::Text;
                    from = at;
                    if byte == ESC {
                        self.within = Within::Escape;
                    }
                    continue;
                }
                Within::Sixel(_) if byte == 0x18 || byte == 0x1a => self.within = Within::Text,
                Within::Sixel(_) if byte == ESC => {
                    // the backslash that follows does nothing by itself
                    if let Within::Sixel(sixel) = std::mem::replace(&mut self.within, Within::Escape)
                        && let Some(picture) = sixel.finish(self.ground)
                    {
                        take(Part::Picture(picture));
                    }
                }
                Within::Sixel(sixel) => sixel.feed(byte),
            }
            from = at + 1;
        }
        if matches!(self.within, Within::Text) {
            take(Part::Text(&bytes[from..]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(chunks: &[&[u8]]) -> (String, Vec<Picture>) {
        let (mut text, mut pictures) = (Vec::new(), Vec::new());
        let mut splitter = Splitter::new((10, 10), 1);
        for chunk in chunks {
            splitter.split(chunk, |part| match part {
                Part::Text(bytes) => text.extend_from_slice(bytes),
                Part::Picture(picture) => pictures.push(picture),
            });
        }
        (String::from_utf8(text).unwrap(), pictures)
    }

    #[test]
    fn wherever_it_is_cut() {
        let whole = b"one\x1b[1mtwo\x1bP0;1q#1~~\x1b\\three\x1bP$qm\x1b\\four";
        let (text, pictures) = parts(&[whole]);
        assert_eq!(text, "one\x1b[1mtwo\x1b\\three\x1bP$qm\x1b\\four");
        assert_eq!((pictures.len(), pictures[0].width, pictures[0].height), (1, 2, 6));
        for at in 0..whole.len() {
            let (before, after) = whole.split_at(at);
            assert_eq!(parts(&[before, after]), (text.clone(), pictures.clone()), "{at}");
        }
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(parts(&bytes), (text, pictures));
    }

    #[test]
    fn pieces() {
        let mut pictures = Pictures::new((2, 3), (10, 10));
        let picture = |colour| Picture { width: 3, height: 4, pixels: vec![colour; 12] };
        let first = pictures.keep(picture(0xff00_0001));
        assert_eq!((first.len(), first[0].len()), (2, 2));
        let second = pictures.keep(picture(0xff00_0002));
        let mut pixels = vec![0; 16];
        let mut canvas = Canvas::new(&mut pixels, 4, 4, 4);
        pictures.draw(&mut canvas, first[0][0], 0, 0);
        // only a corner of it is there
        pictures.draw(&mut canvas, second[1][1], 2, 0);
        assert_eq!(pixels[..8], [0xff00_0001, 0xff00_0001, 0xff00_0002, 0, 0xff00_0001, 0xff00_0001, 0, 0]);
        // so many are not kept
        for _ in 0..20 {
            pictures.keep(picture(3));
        }
        assert!(pictures.kept.len() <= 17);
    }
}
