//! Progress bars as the themes describe them.

use crate::theme::BarDesign;
use crate::{Canvas, Image, Rect, Theme};
use std::f32::consts::PI;

/// The bar full and empty; a part of each is shown.
pub(crate) struct Bar {
    full: Image,
    empty: Image,
}

impl Bar {
    pub fn new(t: &Theme, design: BarDesign, w: i32, h: i32) -> Option<Self> {
        // size of a dot and of the raster, as the old bars have them
        let (raster_x, raster_y) = match design {
            BarDesign::Off => return None,
            BarDesign::Mono | BarDesign::Colour => (1, 1),
            BarDesign::Matrix => (4, 4),
            BarDesign::VerticalLines => (4, 1),
            BarDesign::HorizontalLines => (1, 4),
        };
        let lit = |v: i32, raster: i32| raster == 1 || v % raster < 2;
        let mono = design == BarDesign::Mono;
        let draw = |color: &dyn Fn(i32) -> u32, shaded: bool| {
            let pixel = |i: i32| {
                let (x, y) = (i % w, i / w);
                if !lit(x, raster_x) || !lit(y, raster_y) {
                    return 0;
                }
                let c = color(x);
                if !shaded {
                    return c;
                }
                let s = ((y as f32 + 0.5) * PI / h as f32).sin() * 0.8 + 0.2;
                let ch = |b: u32| (((c >> b & 0xff) as f32 * s + 0.5) as u32) << b;
                c & 0xff00_0000 | ch(16) | ch(8) | ch(0)
            };
            Image::new(w as usize, h as usize, (0..w * h).map(pixel).collect())
        };
        let coloured = |x: i32| {
            let x = if t.bar_inverted { w - 1 - x } else { x };
            traffic_light(x as f32 / w as f32, t.bar_shares)
        };
        let grey = |x: i32| {
            let c = coloured(x);
            let g = ((c >> 16 & 0xff) + (c >> 8 & 0xff) + (c & 0xff)) / 3;
            0xff00_0000 | (g * 0x01_0101)
        };
        Some(if mono {
            Self { full: draw(&|_| t.bar_active, t.bar_gradient), empty: draw(&|_| t.bar_passive, t.bar_gradient) }
        } else {
            Self { full: draw(&coloured, t.bar_gradient), empty: draw(&grey, t.bar_gradient) }
        })
    }

    /// In a coloured design red where it is loud.
    pub fn of_volume(t: &Theme, w: i32, h: i32) -> Option<Self> {
        let theme = Theme { bar_shares: [85, 75, 100], bar_inverted: true, ..t.clone() };
        Self::new(&theme, t.bar, w, h)
    }

    pub fn width(&self) -> i32 {
        self.full.width()
    }

    pub fn height(&self) -> i32 {
        self.full.height()
    }

    pub fn draw(&self, canvas: &mut Canvas, x: i32, y: i32, thousandths: u16) {
        let (w, h) = (self.full.width(), self.full.height());
        let done = w * thousandths as i32 / 1000;
        canvas.blit_part(&self.full, Rect::new(0, 0, done, h), x, y);
        canvas.blit_part(&self.empty, Rect::new(done, 0, w - done, h), x + done, y);
    }
}

/// Red to yellow to green over the given shares of the length.
fn traffic_light(at: f32, shares: [u32; 3]) -> u32 {
    let [red, yellow, green] = shares.map(|s| s as f32);
    let at = at * (red + yellow + green).max(1.0);
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
    let (r, g) = if at < red {
        (1.0, at / red)
    } else if at < red + yellow {
        (1.0 - (at - red) / yellow / 2.0, 1.0)
    } else {
        let from = if yellow > 0.0 { 0.5 } else { 1.0 };
        (from - (at - red - yellow) / green.max(1.0) / 2.0, 1.0)
    };
    0xff00_0000 | ch(r) << 16 | ch(g) << 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_colours() {
        assert_eq!(traffic_light(0.0, [10, 0, 0]), 0xffff_0000);
        assert_eq!(traffic_light(0.0, [0, 70, 100]), 0xffff_ff00);
        assert_eq!(traffic_light(1.0, [0, 70, 100]), 0xff00_ff00);
    }

    #[test]
    fn the_volume_has_the_design_of_the_theme() {
        let is_plain = |bar| {
            let theme = Theme { bar, bar_gradient: false, ..Theme::default() };
            let volume = Bar::of_volume(&theme, 20, 4).unwrap();
            volume.full.pixels().iter().all(|pixel| *pixel == theme.bar_active)
        };
        assert!(is_plain(BarDesign::Mono) && !is_plain(BarDesign::Colour));
    }
}
