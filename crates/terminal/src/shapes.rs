//! Lines, blocks and the arrows of status lines fill their cells to the edges, which the letters of a font do not.

use nn_ui::{Canvas, Rect};

/// A colour between the two, `share` from 0 to 1.
fn mix(ground: u32, colour: u32, share: f32) -> u32 {
    let part = |shift: u32| {
        let (g, c) = ((ground >> shift & 0xff) as f32, (colour >> shift & 0xff) as f32);
        ((g + (c - g) * share + 0.5) as u32) << shift
    };
    0xff00_0000 | part(16) | part(8) | part(0)
}

/// Arms of a line, and whether it is a heavy one.
fn arms(letter: char) -> Option<(bool, [bool; 4])> {
    // up, down, left, right
    Some(match letter {
        '─' => (false, [false, false, true, true]),
        '━' => (true, [false, false, true, true]),
        '│' => (false, [true, true, false, false]),
        '┃' => (true, [true, true, false, false]),
        '┌' | '╭' => (false, [false, true, false, true]),
        '┐' | '╮' => (false, [false, true, true, false]),
        '└' | '╰' => (false, [true, false, false, true]),
        '┘' | '╯' => (false, [true, false, true, false]),
        '├' => (false, [true, true, false, true]),
        '┤' => (false, [true, true, true, false]),
        '┬' => (false, [false, true, true, true]),
        '┴' => (false, [true, false, true, true]),
        '┼' => (false, [true; 4]),
        _ => return None,
    })
}

/// False if it is a letter for the font. The ground is there already.
pub fn draw(canvas: &mut Canvas, letter: char, cell: Rect, colour: u32, ground: u32) -> bool {
    let Rect { x, y, w, h } = cell;
    let code = u32::from(letter);
    let mut fill = |left: i32, top: i32, width: i32, height: i32, colour: u32| {
        canvas.fill(Rect::new(x + left, y + top, width, height), colour);
    };
    match letter {
        '\u{e0b0}' | '\u{e0b2}' | '\u{e0b4}' | '\u{e0b6}' => {
            let right = matches!(letter, '\u{e0b0}' | '\u{e0b4}');
            let round = matches!(letter, '\u{e0b4}' | '\u{e0b6}');
            for row in 0..h {
                let half = h as f32 / 2.0;
                let off = ((row as f32 + 0.5 - half) / half).abs();
                let length = w as f32 * if round { (1.0 - off * off).max(0.0).sqrt() } else { 1.0 - off };
                let full = (length as i32).min(w);
                fill(if right { 0 } else { w - full }, row, full, 1, colour);
                if full < w {
                    let edge = mix(ground, colour, length - full as f32);
                    fill(if right { full } else { w - full - 1 }, row, 1, 1, edge);
                }
            }
        }
        '▀' => fill(0, 0, w, h / 2, colour),
        '█' => fill(0, 0, w, h, colour),
        '▐' => fill(w / 2, 0, w - w / 2, h, colour),
        '░' | '▒' | '▓' => fill(0, 0, w, h, mix(ground, colour, (code - 0x2590) as f32 / 4.0)),
        '▔' => fill(0, 0, w, (h / 8).max(1), colour),
        '▕' => fill(w - (w / 8).max(1), 0, (w / 8).max(1), h, colour),
        '▁'..='▇' => {
            let part = h * (code - 0x2580) as i32 / 8;
            fill(0, h - part, w, part, colour);
        }
        '▉'..='▏' => fill(0, 0, (w * (0x2590 - code) as i32 / 8).max(1), h, colour),
        '▖'..='▟' => {
            // upper left, upper right, lower left, lower right
            const QUARTERS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let quarters = QUARTERS[code as usize - 0x2596];
            let (left, top) = (w / 2, h / 2);
            let places = [(0, 0, left, top), (left, 0, w - left, top), (0, top, left, h - top)];
            for (at, (x, y, w, h)) in places.into_iter().chain([(left, top, w - left, h - top)]).enumerate() {
                if quarters >> at & 1 == 1 {
                    fill(x, y, w, h, colour);
                }
            }
        }
        // two columns of four dots
        '\u{2800}'..='\u{28ff}' => {
            const PLACES: [(i32, i32); 8] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
            for (at, (column, row)) in PLACES.into_iter().enumerate() {
                if code >> at & 1 == 1 {
                    let (left, right) = (w * column / 2, w * (column + 1) / 2);
                    let (top, bottom) = (h * row / 4, h * (row + 1) / 4);
                    fill(left, top, right - left, bottom - top, colour);
                }
            }
        }
        _ => {
            let Some((heavy, [up, down, left, right])) = arms(letter) else { return false };
            let thick = (w / 10).max(1) * if heavy { 2 } else { 1 };
            let (cx, cy) = ((w - thick) / 2, (h - thick) / 2);
            if up {
                fill(cx, 0, thick, cy + thick, colour);
            }
            if down {
                fill(cx, cy, thick, h - cy, colour);
            }
            if left {
                fill(0, cy, cx + thick, thick, colour);
            }
            if right {
                fill(cx, cy, w - cx, thick, colour);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(letter: char) -> Vec<String> {
        let mut pixels = vec![0xff00_0000; 32];
        let mut canvas = Canvas::new(&mut pixels, 4, 8, 4);
        assert!(draw(&mut canvas, letter, Rect::new(0, 0, 4, 8), 0xffff_ffff, 0xff00_0000));
        let line = |line: &[u32]| line.iter().map(|p| if *p == 0xff00_0000 { '.' } else { '#' }).collect();
        pixels.chunks(4).map(line).collect()
    }

    #[test]
    fn to_the_edges() {
        assert_eq!(drawn('▄')[3..5], ["....", "####"]);
        assert_eq!(drawn('▟')[3..5], ["..##", "####"]);
        assert_eq!(drawn('▌')[0], "##..");
        assert_eq!(drawn('⡀')[5..7], ["....", "##.."]);
        assert_eq!(drawn('┌')[2..5], ["....", ".###", ".#.."]);
        let mut nothing = [0; 1];
        assert!(!draw(&mut Canvas::new(&mut nothing, 1, 1, 1), 'a', Rect::new(0, 0, 1, 1), 0, 0));
    }
}
