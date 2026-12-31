//! The light that runs along the orbits of the atom in the pictures for the start and the shutdown.

use crate::{Canvas, Image, Rect, Tint};
use std::f32::consts::TAU;
use std::time::Duration;

/// All places are those in a picture of this width.
const WIDTH: f32 = 1920.0;
const NUCLEUS: (f32, f32) = (960.0, 539.0);
/// Half of the length and of the width of an orbit, and its angle, in the order the light takes them.
const ORBITS: [(f32, f32, f32); 4] =
    [(443.0, 97.0, 90.0), (458.0, 94.0, 43.0), (478.0, 96.0, 0.0), (458.0, 94.0, 137.0)];
/// The way of the light goes from point to point in steps of this length.
const STEP: f32 = 5.0;
/// So many points are behind it.
const TAIL: usize = 70;
/// How far its light goes.
const SHINES: f32 = 30.0;
/// How far an orbit glows.
const GLOWS: f32 = 30.0;
const CORES: usize = 4;
/// How long it takes.
pub const RUNS: Duration = Duration::from_millis(1_700);
/// From one light to the next, where it comes again and again.
pub const EVERY: Duration = Duration::from_secs(10);

/// The light alone, for any picture with the orbits.
pub struct Light {
    scale: f32,
    colour: [f32; 3],
    way: Vec<(f32, f32)>,
    /// Where it and its tail were drawn.
    lit: Rect,
    /// The point of the way it is at, beyond the last one when it is not there.
    head: usize,
}

pub struct Orbits {
    scene: Image,
    light: Light,
    is_begun: bool,
}

/// The points of an orbit, so far from each other.
fn orbit((long, wide, angle): (f32, f32, f32), step: f32) -> Vec<(f32, f32)> {
    let (sin, cos) = angle.to_radians().sin_cos();
    let of = |i: usize| {
        let (y, x) = (i as f32 / 3600.0 * TAU).sin_cos();
        let (x, y) = (long * x, wide * y);
        (NUCLEUS.0 + x * cos - y * sin, NUCLEUS.1 + x * sin + y * cos)
    };
    let mut points = vec![of(0)];
    for point in (1..3600).map(of) {
        let last = points[points.len() - 1];
        if (point.0 - last.0).hypot(point.1 - last.1) >= step {
            points.push(point);
        }
    }
    points
}

/// The orbits alone on black, as they are in the pictures, for a picture that is `w` wide with room below them.
pub fn atom(w: usize, h: usize) -> Image {
    let scale = w as f32 / WIDTH;
    let far = GLOWS * scale;
    // how far each pixel is from the nearest orbit, squared
    let mut away = vec![far * far; w * h];
    let all = Rect::new(0, 0, w as i32, h as i32);
    for (x, y) in ORBITS.into_iter().flat_map(|of| orbit(of, 0.8 / scale)) {
        let (x, y) = (x * scale, y * scale);
        let around = Rect::new((x - far) as i32, (y - far) as i32, 2 * far as i32 + 2, 2 * far as i32 + 2);
        let around = around.intersect(&all);
        for py in around.y..around.bottom() {
            for px in around.x..around.right() {
                let there = &mut away[py as usize * w + px as usize];
                *there = there.min((px as f32 + 0.5 - x).powi(2) + (py as f32 + 0.5 - y).powi(2));
            }
        }
    }
    let pixel = |away: f32| {
        let glow = (1.0 - away / (far * far)).powi(2);
        let line = (1.4 - away.sqrt()).clamp(0.0, 1.0);
        let of = |glows: f32, lines: f32| (glows * glow + lines * line) as u8;
        u32::from_be_bytes([255, of(0.0, 38.0), of(100.0, 60.0), of(10.0, 48.0)])
    };
    Image::new(w, h, away.into_iter().map(pixel).collect())
}

/// Along the orbits, from one to the next where they meet, and always ahead.
fn way() -> Vec<(f32, f32)> {
    let mut way: Vec<(f32, f32)> = Vec::new();
    let mut current = orbit(ORBITS[0], STEP);
    for next in ORBITS.into_iter().skip(1).map(|of| orbit(of, STEP)) {
        let half = current.len() * 9 / 20;
        let (mut leaves, mut enters) = (current.len(), 0);
        for (i, from) in current.iter().enumerate().skip(half) {
            let near = |to: &(f32, f32)| (to.0 - from.0).hypot(to.1 - from.1);
            let nearest = (0..next.len()).min_by(|a, b| near(&next[*a]).total_cmp(&near(&next[*b])));
            if let Some(at) = nearest.filter(|at| near(&next[*at]) < STEP) {
                (leaves, enters) = (i, at);
                break;
            }
        }
        way.extend(&current[..leaves]);
        let before = current[leaves.saturating_sub(4).min(current.len() - 1)];
        let here = next[enters];
        let ahead = next[(enters + 4) % next.len()];
        let is_ahead = (here.0 - before.0) * (ahead.0 - here.0) + (here.1 - before.1) * (ahead.1 - here.1) >= 0.0;
        current = next;
        current.rotate_left(enters);
        if !is_ahead {
            current.reverse();
        }
    }
    way.extend(current);
    way
}

/// Draws rows of a picture with all cores, as this is too much for one of them within a frame. `draw` gets the number
/// of the first row and some of them.
pub(crate) fn share_out(pixels: &mut [u32], stride: usize, draw: impl Fn(usize, &mut [u32]) + Sync) {
    let rows = (pixels.len() / stride).div_ceil(CORES).max(1);
    std::thread::scope(|scope| {
        for (i, part) in pixels.chunks_mut(rows * stride).enumerate() {
            let draw = &draw;
            scope.spawn(move || draw(i * rows, part));
        }
    });
}

/// Slow at both ends.
pub(crate) fn ease(at: f32) -> f32 {
    let at = at.clamp(0.0, 1.0);
    at * at * (3.0 - 2.0 * at)
}

/// Of the places in this picture.
pub fn scale(picture: &Image) -> f32 {
    picture.width() as f32 / WIDTH
}

impl Light {
    /// For a picture of this size and with these colours.
    pub fn new(picture: &Image, tint: Option<Tint>) -> Self {
        let scale = scale(picture);
        let way = way().into_iter().map(|(x, y)| (x * scale, y * scale)).collect();
        let colour = tint.map_or([0.0, 1.3, 0.45], |tint| tint.orbits().map(|part| part * 1.3));
        Self { scale, colour, way, lit: Rect::default(), head: usize::MAX }
    }

    /// Goes to a place on its way, from 0 to 1; its tail is gone, too, at the end. What changes in the picture by that.
    pub fn go(&mut self, at: f32) -> Rect {
        // the light leaves with its tail
        let last = self.way.len() - 1;
        self.head = (at * (last + TAIL) as f32) as usize;
        let far = (SHINES * self.scale) as i32 + 2;
        let mut lit = Rect::default();
        if self.head < last + TAIL {
            for (x, y) in &self.way[self.head.saturating_sub(TAIL).min(last)..=self.head.min(last)] {
                lit = lit.union(&Rect::new(*x as i32 - far, *y as i32 - far, 2 * far, 2 * far));
            }
        }
        let before = std::mem::replace(&mut self.lit, lit);
        before.union(&lit)
    }

    /// It or its tail is to be seen.
    pub fn is_on(&self) -> bool {
        !self.lit.is_empty()
    }

    /// The light with its tail, as light on the pixels of this part. Of it a share is `seen` at each of them.
    pub fn shine(&self, pixels: &mut [u32], part: Rect, seen: impl Fn(usize, u32) -> f32) {
        let far = SHINES * self.scale;
        let mut light = vec![0.0_f32; pixels.len()];
        for i in 0..TAIL {
            // at the end of the way the tail comes after
            let Some(&(x, y)) = self.head.checked_sub(i).and_then(|at| self.way.get(at)) else { continue };
            let fresh = 1.0 - i as f32 / TAIL as f32;
            let (far, power) = (far * (0.35 + 0.65 * fresh), fresh * fresh);
            let around = Rect::new((x - far) as i32, (y - far) as i32, 2 * far as i32 + 2, 2 * far as i32 + 2);
            let around = around.intersect(&part);
            for py in around.y..around.bottom() {
                for px in around.x..around.right() {
                    let away = ((px as f32 + 0.5 - x).powi(2) + (py as f32 + 0.5 - y).powi(2)) / (far * far);
                    if away < 1.0 {
                        let of = (1.0 - away).powi(4) * power;
                        let there = &mut light[((py - part.y) * part.w + px - part.x) as usize];
                        *there = there.max(of);
                    }
                }
            }
        }
        let lit = pixels.iter_mut().zip(light).enumerate().filter(|(_, (_, light))| *light > 0.004);
        for (i, (pixel, light)) in lit {
            let light = light * seen(i, *pixel);
            let [_, r, g, b] = pixel.to_be_bytes();
            let add = |c: u8, with: f32| (f32::from(c) + (255.0 - f32::from(c)) * with.min(1.0)) as u8;
            // white where it is brightest
            let white = light * light;
            let [with_r, with_g, with_b] = self.colour.map(|part| white.max(light * part));
            *pixel = u32::from_be_bytes([255, add(r, with_r), add(g, with_g), add(b, with_b)]);
        }
    }
}

impl Orbits {
    /// The picture is to fill the screen, and has these colours already.
    pub fn new(scene: Image, tint: Option<Tint>) -> Self {
        Self { light: Light::new(&scene, tint), scene, is_begun: false }
    }

    pub fn scene(&self) -> &Image {
        &self.scene
    }

    /// Draws the light on its way, from 0 to 1.
    pub fn draw(&mut self, canvas: &mut Canvas, at: f32) {
        if !std::mem::replace(&mut self.is_begun, true) {
            canvas.fill(canvas.bounds(), 0xff00_0000);
            canvas.blit(&self.scene, 0, 0);
        }
        let part = self.light.go(at).intersect(&self.scene.bounds());
        if !part.is_empty() {
            let row = |y| &self.scene.line(y)[part.x as usize..part.right() as usize];
            self.shine(canvas, part, (part.y..part.bottom()).flat_map(row).copied().collect());
        }
    }

    fn shine(&self, canvas: &mut Canvas, part: Rect, mut pixels: Vec<u32>) {
        self.light.shine(&mut pixels, part, |_, _| 1.0);
        canvas.blit(&Image::new(part.w as usize, part.h as usize, pixels), part.x, part.y);
    }

    /// The same while the picture comes out of another one that is black outside of `seen`: so much of 256 is there.
    pub fn draw_from(&mut self, canvas: &mut Canvas, at: f32, before: &Image, seen: Rect, share: u32) {
        if !std::mem::replace(&mut self.is_begun, true) {
            canvas.fill(canvas.bounds(), 0xff00_0000);
        }
        let scene = &self.scene;
        let mix = |y: i32, from: i32, row: &mut [u32]| {
            let columns = from as usize..from as usize + row.len();
            let pairs = before.line(y)[columns.clone()].iter().zip(&scene.line(y)[columns]);
            // two colours at once, this is most of the screen
            let of = |a: u32, b: u32| ((a & 0xff_00ff) * (256 - share) + (b & 0xff_00ff) * share) >> 8 & 0xff_00ff;
            for (to, (a, b)) in row.iter_mut().zip(pairs) {
                *to = 0xff00_0000 | of(*a, *b) | (of(a >> 8, b >> 8) & 0xff) << 8;
            }
        };
        let lit = self.light.go(at).intersect(&scene.bounds());
        let seen = seen.intersect(&canvas.bounds());
        canvas.note(seen);
        let (pixels, stride) = canvas.pixels();
        let rows = &mut pixels[seen.y as usize * stride..][..seen.h as usize * stride];
        share_out(rows, stride, |first, rows| {
            for (y, line) in (seen.y + first as i32..).zip(rows.chunks_mut(stride)) {
                mix(y, seen.x, &mut line[seen.x as usize..seen.right() as usize]);
            }
        });
        if !lit.is_empty() {
            let mut pixels = vec![0; (lit.w * lit.h) as usize];
            for (y, row) in (lit.y..).zip(pixels.chunks_mut(lit.w as usize)) {
                mix(y, lit.x, row);
            }
            self.shine(canvas, lit, pixels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_has_no_jumps() {
        let way = way();
        assert!(way.len() > 800);
        assert!(way.windows(2).all(|two| (two[0].0 - two[1].0).hypot(two[0].1 - two[1].1) < 2.5 * STEP));
    }
}
