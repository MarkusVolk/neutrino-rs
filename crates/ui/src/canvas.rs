//! Drawing into a borrowed ARGB buffer (straight alpha, as the OSD planes take it).

use crate::{Image, Rect};
use std::sync::LazyLock;

/// Which corners of a box are round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corners {
    pub top_left: bool,
    pub top_right: bool,
    pub bottom_left: bool,
    pub bottom_right: bool,
}

impl Corners {
    pub const ALL: Self = Self::new(true, true);
    pub const TOP: Self = Self::new(true, false);
    pub const BOTTOM: Self = Self::new(false, true);

    const fn new(top: bool, bottom: bool) -> Self {
        Self { top_left: top, top_right: top, bottom_left: bottom, bottom_right: bottom }
    }
}

/// What a box is filled with.
#[derive(Clone, Copy, Debug)]
pub enum Paint<'p> {
    Solid(u32),
    /// One colour per line of the box, see [`crate::theme::Gradient::lines`].
    Lines(&'p [u32]),
}

impl Paint<'_> {
    fn at(&self, line: i32) -> u32 {
        match self {
            Paint::Solid(c) => *c,
            Paint::Lines(l) => l.get(line as usize).or(l.last()).copied().unwrap_or_default(),
        }
    }
}

impl From<u32> for Paint<'_> {
    fn from(c: u32) -> Self {
        Paint::Solid(c)
    }
}

/// Two colours by weight; the weights are alpha * share, 255 * 255 in sum at most.
#[inline]
fn weigh(a: u32, wa: u32, b: u32, wb: u32) -> u32 {
    let w = wa + wb;
    let alpha = (w + 127) / 255;
    if alpha == 0 {
        return 0;
    }
    let ch = |s: u32| (((a >> s & 0xff) * wa + (b >> s & 0xff) * wb + w / 2) / w) << s;
    alpha << 24 | ch(16) | ch(8) | ch(0)
}

/// `color` in place of `share` (of 255) of the ground.
#[inline]
pub fn mix(ground: u32, color: u32, share: u32) -> u32 {
    match share {
        0 => ground,
        255 => color,
        _ => weigh(ground, (ground >> 24) * (255 - share), color, (color >> 24) * share),
    }
}

/// `color` laid over the ground by its own alpha.
#[inline]
pub fn over(ground: u32, color: u32) -> u32 {
    let a = color >> 24;
    match a {
        0 => ground,
        255 => color,
        _ => weigh(ground, (ground >> 24) * (255 - a), color, a * 255),
    }
}

/// Light adds up in linear values: mixed without this, light text on a dark
/// ground comes out too thin.
struct Linear {
    to: [u16; 256],
    from: [u8; 4096],
}

static LINEAR: LazyLock<Linear> = LazyLock::new(|| Linear {
    to: std::array::from_fn(|i| ((i as f32 / 255.0).powf(2.2) * 4095.0).round() as u16),
    from: std::array::from_fn(|i| ((i as f32 / 4095.0).powf(1.0 / 2.2) * 255.0).round() as u8),
});

/// The colour of a text. Remembers the mixtures with the last ground, so that
/// text on an even ground costs one table look-up per pixel.
pub struct Ink {
    color: u32,
    ground: u32,
    known: [u64; 4],
    mixed: [u32; 256],
}

impl Ink {
    pub fn new(color: u32) -> Self {
        Self { color: color | 0xff00_0000, ground: 0, known: [0; 4], mixed: [0; 256] }
    }

    #[inline]
    fn on(&mut self, ground: u32, cover: u8) -> u32 {
        if ground != self.ground {
            self.ground = ground;
            self.known = [0; 4];
        }
        let (i, word, bit) = (cover as usize, cover as usize / 64, 1u64 << (cover % 64));
        if self.known[word] & bit == 0 {
            self.known[word] |= bit;
            self.mixed[i] = self.mix(cover as u32);
        }
        self.mixed[i]
    }

    fn mix(&self, cover: u32) -> u32 {
        let wg = (self.ground >> 24) * (255 - cover);
        let wt = 255 * cover;
        let w = wg + wt;
        if w == 0 {
            return 0;
        }
        let l = &*LINEAR;
        let ch = |s: u32| {
            let g = l.to[(self.ground >> s & 0xff) as usize] as u32;
            let t = l.to[(self.color >> s & 0xff) as usize] as u32;
            (l.from[((g * wg + t * wt) / w) as usize] as u32) << s
        };
        ((w + 127) / 255) << 24 | ch(16) | ch(8) | ch(0)
    }
}

/// How much of each pixel a shape covers, 0 to 255.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub cover: Box<[u8]>,
}

/// A borrowed picture buffer with a clip and the area drawn on since the last
/// [`Canvas::take_damage`].
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
    height: usize,
    stride: usize,
    clip: Rect,
    damage: Rect,
}

impl<'a> Canvas<'a> {
    /// `stride` counts pixels, not bytes. Panics if the buffer is too small.
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize, stride: usize) -> Self {
        assert!(
            stride >= width && (height == 0 || pixels.len() >= stride * (height - 1) + width),
            "buffer too small for {width}x{height}, stride {stride}"
        );
        Self {
            pixels,
            width,
            height,
            stride,
            clip: Rect::new(0, 0, width as i32, height as i32),
            damage: Rect::default(),
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn clip(&self) -> Rect {
        self.clip
    }

    /// Runs `draw` with the clip narrowed to `to`.
    pub fn clipped<R>(&mut self, to: Rect, draw: impl FnOnce(&mut Self) -> R) -> R {
        let old = self.clip;
        self.clip = old.intersect(&to);
        let r = draw(self);
        self.clip = old;
        r
    }

    /// The area changed since the last call, `None` if nothing was drawn.
    pub fn take_damage(&mut self) -> Option<Rect> {
        let d = std::mem::take(&mut self.damage);
        (!d.is_empty()).then_some(d)
    }

    /// All pixels and how many of them are from one line to the next, for those who draw by themselves and `note` it.
    pub fn pixels(&mut self) -> (&mut [u32], usize) {
        (self.pixels, self.stride)
    }

    /// Something was drawn there.
    pub fn note(&mut self, r: Rect) {
        self.touch(r);
    }

    /// The visible part of `r`, noted as changed.
    fn touch(&mut self, r: Rect) -> Option<Rect> {
        let c = r.intersect(&self.clip);
        if c.is_empty() {
            return None;
        }
        self.damage = self.damage.union(&c);
        Some(c)
    }

    /// Pixels `x` to `right` of line `y`; the range has to be inside the canvas.
    #[inline]
    fn span(&mut self, x: i32, right: i32, y: i32) -> &mut [u32] {
        let line = y as usize * self.stride;
        &mut self.pixels[line + x as usize..line + right as usize]
    }

    /// Sets the pixels of `r`, alpha included; what was there is gone.
    pub fn fill<'p>(&mut self, r: Rect, paint: impl Into<Paint<'p>>) {
        let paint = paint.into();
        let Some(c) = self.touch(r) else { return };
        for y in c.y..c.bottom() {
            self.span(c.x, c.right(), y).fill(paint.at(y - r.y));
        }
    }

    /// Like [`Canvas::fill`], with smooth round corners mixed with the ground.
    pub fn fill_round<'p>(&mut self, r: Rect, radius: i32, corners: Corners, paint: impl Into<Paint<'p>>) {
        let paint = paint.into();
        let radius = radius.min(r.w / 2).min(r.h / 2);
        if radius <= 0 {
            return self.fill(r, paint);
        }
        let Some(c) = self.touch(r) else { return };
        for y in c.y..c.bottom() {
            let color = paint.at(y - r.y);
            let row = (y - r.y).min(r.bottom() - 1 - y);
            let top = y - r.y < radius;
            let (left, right) = match (row < radius, top) {
                (false, _) => (false, false),
                (_, true) => (corners.top_left, corners.top_right),
                (_, false) => (corners.bottom_left, corners.bottom_right),
            };
            let from = c.x.max(r.x + if left { radius } else { 0 });
            let to = c.right().min(r.right() - if right { radius } else { 0 });
            if from < to {
                self.span(from, to, y).fill(color);
            }
            for i in 0..radius {
                let cover = corner_cover(radius, i, row);
                for (round, x) in [(left, r.x + i), (right, r.right() - 1 - i)] {
                    if round && x >= c.x && x < c.right() {
                        let p = &mut self.span(x, x + 1, y)[0];
                        *p = mix(*p, color, cover);
                    }
                }
            }
        }
    }

    /// Lays a colour over `r` by its alpha.
    pub fn blend(&mut self, r: Rect, color: u32) {
        match color >> 24 {
            0 => return,
            255 => return self.fill(r, color),
            _ => {}
        }
        let Some(c) = self.touch(r) else { return };
        // grounds are even most of the time
        let (mut ground, mut result) = (0, over(0, color));
        for y in c.y..c.bottom() {
            for p in self.span(c.x, c.right(), y) {
                if *p != ground {
                    ground = *p;
                    result = over(ground, color);
                }
                *p = result;
            }
        }
    }

    /// Lays an image over the canvas by its alpha.
    pub fn blit(&mut self, image: &Image, x: i32, y: i32) {
        self.blit_part(image, image.bounds(), x, y);
    }

    /// Lays the part `src` of an image over the canvas, its corner at `x`, `y`.
    pub fn blit_part(&mut self, image: &Image, src: Rect, x: i32, y: i32) {
        let part = src.intersect(&image.bounds());
        let (dx, dy) = (x - src.x, y - src.y);
        let Some(c) = self.touch(Rect::new(part.x + dx, part.y + dy, part.w, part.h)) else {
            return;
        };
        for line in c.y..c.bottom() {
            let s = image.line(line - dy);
            let s = &s[(c.x - dx) as usize..(c.right() - dx) as usize];
            for (p, &s) in self.span(c.x, c.right(), line).iter_mut().zip(s) {
                *p = over(*p, s);
            }
        }
    }

    /// Puts an image behind what is there already: it is seen where that shines through.
    pub fn blit_under(&mut self, image: &Image, x: i32, y: i32) {
        let Some(c) = self.touch(Rect::new(x, y, image.width(), image.height())) else { return };
        for line in c.y..c.bottom() {
            let s = &image.line(line - y)[(c.x - x) as usize..(c.right() - x) as usize];
            for (p, &s) in self.span(c.x, c.right(), line).iter_mut().zip(s) {
                *p = over(s, *p);
            }
        }
    }

    /// Colours the pixels a mask covers.
    pub fn stamp(&mut self, mask: &Mask, x: i32, y: i32, ink: &mut Ink) {
        let Some(c) = self.touch(Rect::new(x, y, mask.w, mask.h)) else {
            return;
        };
        for line in c.y..c.bottom() {
            let s = ((line - y) * mask.w) as usize;
            let s = &mask.cover[s + (c.x - x) as usize..s + (c.right() - x) as usize];
            for (p, &cover) in self.span(c.x, c.right(), line).iter_mut().zip(s) {
                match cover {
                    0 => {}
                    255 => *p = ink.color,
                    _ => *p = ink.on(*p, cover),
                }
            }
        }
    }
}

/// The share of a pixel inside the arc, `col` and `row` from the corner.
fn corner_cover(radius: i32, col: i32, row: i32) -> u32 {
    let r = radius as f32;
    let (dx, dy) = (r - col as f32 - 0.5, r - row as f32 - 0.5);
    ((r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 255.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing() {
        assert_eq!(over(0xff00_0000, 0x80ff_ffff), 0xff80_8080);
        assert_eq!(over(0, 0x8012_3456), 0x8012_3456);
        assert_eq!(over(0x1234_5678, 0), 0x1234_5678);
        assert_eq!(mix(0xff00_0000, 0xffff_ffff, 255), 0xffff_ffff);
        // half in, half out of a translucent box over nothing: half its alpha, its colour
        assert_eq!(mix(0, 0xcc10_2030, 128) & 0xff_ffff, 0x10_2030);
        assert_eq!(mix(0, 0xcc10_2030, 128) >> 24, 0x66);
    }

    #[test]
    fn fill_clips_and_keeps_the_stride() {
        let mut px = vec![0u32; 12 * 8];
        let mut c = Canvas::new(&mut px, 10, 8, 12);
        c.fill(Rect::new(-5, 6, 100, 100), 7);
        assert_eq!(c.take_damage(), Some(Rect::new(0, 6, 10, 2)));
        assert_eq!(c.take_damage(), None);
        c.fill(Rect::new(50, 50, 5, 5), 7);
        assert_eq!(c.take_damage(), None);
        assert_eq!(px.iter().filter(|&&p| p == 7).count(), 20);
        assert_eq!(px[6 * 12 + 10], 0);
    }

    #[test]
    fn what_is_put_under_shines_through() {
        let mut px = vec![0u32, 0x80ff_ffff, 0xff12_3456, 0];
        let mut c = Canvas::new(&mut px, 4, 1, 4);
        let image = Image::new(3, 1, vec![0xff00_0000; 3]);
        c.blit_under(&image, 0, 0);
        c.blit_under(&image, 0, 0);
        assert_eq!(c.take_damage(), Some(Rect::new(0, 0, 3, 1)));
        assert_eq!(px, [0xff00_0000, 0xff80_8080, 0xff12_3456, 0]);
    }

    #[test]
    fn clips_nest() {
        let mut px = vec![0u32; 100];
        let mut c = Canvas::new(&mut px, 10, 10, 10);
        c.clipped(Rect::new(0, 0, 5, 5), |c| c.clipped(Rect::new(3, 3, 5, 5), |c| c.fill(Rect::new(0, 0, 10, 10), 1)));
        assert_eq!(c.clip(), c.bounds());
        assert_eq!(c.take_damage(), Some(Rect::new(3, 3, 2, 2)));
    }

    #[test]
    fn round_corners() {
        let mut px = vec![0u32; 400];
        let mut c = Canvas::new(&mut px, 20, 20, 20);
        let color = 0xffff_ffff;
        c.fill_round(Rect::new(0, 0, 20, 20), 8, Corners::TOP, color);
        assert_eq!(px[0], 0);
        assert_eq!(px[19], 0);
        assert_eq!(px[10], color);
        assert_eq!(px[380], color);
        // both sides are the same
        for y in 0..20 {
            for x in 0..10 {
                assert_eq!(px[y * 20 + x], px[y * 20 + 19 - x]);
            }
        }
    }

    #[test]
    fn lines_paint_from_the_top_of_the_box_even_if_clipped() {
        let mut px = vec![0u32; 16];
        let mut c = Canvas::new(&mut px, 4, 4, 4);
        c.fill(Rect::new(0, -1, 4, 4), Paint::Lines(&[1, 2, 3, 4]));
        assert_eq!([px[0], px[4], px[8], px[12]], [2, 3, 4, 0]);
    }

    #[test]
    fn blit_and_stamp_at_the_edges() {
        let img = Image::new(2, 2, vec![0xff00_0001, 0xff00_0002, 0xff00_0003, 0]);
        let mut px = vec![9u32; 9];
        let mut c = Canvas::new(&mut px, 3, 3, 3);
        c.blit(&img, -1, 0);
        c.blit(&img, 2, 2);
        assert_eq!(px, [0xff00_0002, 9, 9, 9, 9, 9, 9, 9, 0xff00_0001]);

        let mask = Mask { w: 2, h: 1, cover: vec![255, 0].into() };
        let mut c = Canvas::new(&mut px, 3, 3, 3);
        c.stamp(&mask, 1, 1, &mut Ink::new(0x55));
        assert_eq!(px[4], 0xff00_0055);
        assert_eq!(px[5], 9);
    }

    #[test]
    fn ink_follows_the_ground() {
        let mut ink = Ink::new(0xffffff);
        let a = ink.on(0xff00_0000, 128);
        let b = ink.on(0xffff_ffff, 128);
        assert!(a & 0xff > 0x80, "mixed in linear light");
        assert_eq!(b, 0xffff_ffff);
        assert_eq!(ink.on(0xff00_0000, 128), a);
        assert_eq!(ink.on(0, 128), 0x80ff_ffff);
    }
}
