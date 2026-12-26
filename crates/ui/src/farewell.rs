//! What the picture for the shutdown does before the box goes off: a light runs along the orbits, the sign turns once,
//! and all goes dark.

use crate::{Canvas, Image, Rect};
use std::f32::consts::TAU;
use std::time::Duration;

/// All places are those in a picture of this width.
const WIDTH: f32 = 1920.0;
const NUCLEUS: (f32, f32) = (960.0, 539.0);
/// Half of the length and of the width of an orbit, and its angle, in the order the light takes them.
const ORBITS: [(f32, f32, f32); 4] =
    [(443.0, 97.0, 90.0), (458.0, 94.0, 43.0), (478.0, 96.0, 0.0), (458.0, 94.0, 137.0)];
/// The middle of the sign, and half of the square it is in.
const SIGN: (f32, f32) = (1439.5, 867.5);
const HALF: f32 = 92.0;
/// The tube is so thick, as a part of the sign's width, when it is seen from the side.
const THICK: f32 = 0.14;
const CORES: usize = 4;
/// How far away the eye is.
const EYE: f32 = 420.0;

const RUNS: f32 = 1.7;
/// The sign lights up when it has turned.
const FLASH: f32 = 0.25;
const DARKENS: f32 = 0.35;
/// How long all of it takes.
pub const TAKES: Duration = Duration::from_millis(2_300);
pub const FRAME: Duration = Duration::from_millis(20);

/// The way of the light goes from point to point in steps of this length.
const STEP: f32 = 5.0;
/// So many points are behind it.
const TAIL: usize = 70;
/// How far its light goes.
const SHINES: f32 = 30.0;

pub struct Farewell {
    /// Without the sign.
    scene: Image,
    sign: Image,
    corner: (i32, i32),
    scale: f32,
    way: Vec<(f32, f32)>,
    /// Where the light and its tail were drawn.
    lit: Rect,
    /// What there is to be seen at all.
    seen: Rect,
    is_begun: bool,
    /// What gets dark at the end.
    whole: Option<Vec<u32>>,
}

/// Slow at both ends.
fn ease(at: f32) -> f32 {
    let at = at.clamp(0.0, 1.0);
    at * at * (3.0 - 2.0 * at)
}

/// Along the orbits, from one to the next where they meet, and always ahead.
fn way() -> Vec<(f32, f32)> {
    let orbit = |(long, wide, angle): (f32, f32, f32)| {
        let (sin, cos) = angle.to_radians().sin_cos();
        let of = |i: usize| {
            let (y, x) = (i as f32 / 3600.0 * TAU).sin_cos();
            let (x, y) = (long * x, wide * y);
            (NUCLEUS.0 + x * cos - y * sin, NUCLEUS.1 + x * sin + y * cos)
        };
        let mut points = vec![of(0)];
        for point in (1..3600).map(of) {
            let last = points[points.len() - 1];
            if (point.0 - last.0).hypot(point.1 - last.1) >= STEP {
                points.push(point);
            }
        }
        points
    };
    let mut way: Vec<(f32, f32)> = Vec::new();
    let mut current = orbit(ORBITS[0]);
    for next in ORBITS.into_iter().skip(1).map(orbit) {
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

fn brighter(colour: u32, times: u32) -> u32 {
    let of = |shift: u32| (((colour >> shift & 0xff) * times) >> 8).min(255) << shift;
    0xff00_0000 | of(16) | of(8) | of(0)
}

impl Farewell {
    /// The picture is to fill the screen.
    pub fn new(mut scene: Image) -> Self {
        let scale = scene.width() as f32 / WIDTH;
        let half = (HALF * scale) as i32;
        let corner = ((SIGN.0 * scale) as i32 - half, (SIGN.1 * scale) as i32 - half);
        let square = Rect::new(corner.0, corner.1, 2 * half, 2 * half).intersect(&scene.bounds());
        let (w, h) = (scene.width() as usize, scene.height() as usize);
        let mut pixels = scene.pixels().to_vec();
        let mut sign = Vec::new();
        for y in square.y..square.bottom() {
            let row = &mut pixels[y as usize * w..][square.x as usize..square.right() as usize];
            sign.extend_from_slice(row);
            row.fill(0xff00_0000);
        }
        let sign = Image::new(square.w as usize, square.h as usize, sign);
        let mut seen = square;
        for (y, row) in pixels.chunks_exact(w).enumerate() {
            let is_seen = |c: &u32| c.to_be_bytes()[1..].iter().any(|c| *c > 6);
            if let (Some(from), Some(to)) = (row.iter().position(is_seen), row.iter().rposition(is_seen)) {
                seen = seen.union(&Rect::new(from as i32, y as i32, (to - from) as i32 + 1, 1));
            }
        }
        scene = Image::new(w, h, pixels);
        let way: Vec<_> = way().into_iter().map(|(x, y)| (x * scale, y * scale)).collect();
        Self {
            scene,
            sign,
            corner: (square.x, square.y),
            scale,
            way,
            lit: Rect::default(),
            seen,
            is_begun: false,
            whole: None,
        }
    }

    /// The light with its tail, as light on what is there.
    fn shine(&self, pixels: &mut [u32], part: Rect, head: usize) {
        let far = SHINES * self.scale;
        let mut light = vec![0.0_f32; pixels.len()];
        for i in 0..TAIL {
            // at the end of the way the tail comes after
            let Some(&(x, y)) = head.checked_sub(i).and_then(|at| self.way.get(at)) else { continue };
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
        for (pixel, light) in pixels.iter_mut().zip(light).filter(|(_, light)| *light > 0.004) {
            let [_, r, g, b] = pixel.to_be_bytes();
            let add = |c: u8, with: f32| (f32::from(c) + (255.0 - f32::from(c)) * with.min(1.0)) as u8;
            // white where it is brightest
            let white = light * light;
            *pixel = u32::from_be_bytes([255, add(r, white), add(g, light * 1.3), add(b, white.max(light * 0.45))]);
        }
    }

    fn part_of_scene(&self, part: Rect) -> Vec<u32> {
        let row = |y| &self.scene.line(y)[part.x as usize..part.right() as usize];
        (part.y..part.bottom()).flat_map(row).copied().collect()
    }

    /// Draws the moment; false when it is over.
    pub fn draw(&mut self, canvas: &mut Canvas, since: Duration) -> bool {
        let now = since.as_secs_f32();
        if !std::mem::replace(&mut self.is_begun, true) {
            canvas.fill(canvas.bounds(), 0xff00_0000);
            canvas.blit(&self.scene, 0, 0);
        }
        // the light leaves with its tail
        let last = self.way.len() - 1;
        let head = (now / RUNS * (last + TAIL) as f32) as usize;
        let far = (SHINES * self.scale) as i32 + 2;
        let mut lit = Rect::default();
        for (x, y) in &self.way[head.saturating_sub(TAIL).min(last)..=head.min(last)] {
            lit = lit.union(&Rect::new(*x as i32 - far, *y as i32 - far, 2 * far, 2 * far));
        }
        if head > last + TAIL {
            lit = Rect::default();
        }
        let part = self.lit.union(&lit).intersect(&self.scene.bounds());
        if !part.is_empty() {
            let mut pixels = self.part_of_scene(part);
            self.shine(&mut pixels, part, head);
            canvas.blit(&Image::new(part.w as usize, part.h as usize, pixels), part.x, part.y);
        }
        self.lit = lit;
        let end = TAKES.as_secs_f32();
        let dark = ((now - (end - DARKENS)) / DARKENS).clamp(0.0, 1.0);
        if dark > 0.0 {
            return self.darken(canvas, dark);
        }
        self.draw_sign(canvas, now);
        true
    }

    /// Turned about its upright axis, as a coin that spins.
    fn sign_turned(&self, angle: f32) -> Vec<u32> {
        let (w, h) = (self.sign.width(), self.sign.height());
        let middle = (SIGN.0 * self.scale - self.corner.0 as f32, SIGN.1 * self.scale - self.corner.1 as f32);
        let (sin, cos) = angle.sin_cos();
        let wide = ((cos * cos + THICK * THICK) / (1.0 + THICK * THICK)).sqrt().copysign(cos);
        let lean = sin / (EYE * self.scale);
        // a pixel covers so much of the sign beside its middle
        let covers = 1.0 / wide.abs() - 1.0;
        let samples = covers.ceil() as i32 + 1;
        // where a column comes from, and how much larger the sign is there
        let columns: Vec<_> = (0..w)
            .filter_map(|column| {
                let x = column as f32 + 0.5 - middle.0;
                let from = x / (wide - x * lean);
                let far = 1.0 + from * lean;
                let is_seen = from.abs() <= HALF * self.scale + covers && far > 0.0;
                is_seen.then_some((column as usize, from + middle.0 - 0.5, far))
            })
            .collect();
        let draw = |first: usize, rows: &mut [u32]| {
            for (row, line) in rows.chunks_mut(w as usize).enumerate() {
                let y = (first + row) as f32 + 0.5 - middle.1;
                for (column, from, far) in &columns {
                    let mut most = [0.0_f32; 3];
                    for k in 0..samples {
                        let aside = covers * (k as f32 / (samples - 1).max(1) as f32 - 0.5);
                        let colour = self.sign_colour(from + aside, y * far + middle.1 - 0.5);
                        most.iter_mut().zip(colour).for_each(|(most, c)| *most = most.max(c));
                    }
                    let [r, g, b] = most.map(|c| (c + 0.5) as u8);
                    line[*column] = u32::from_be_bytes([255, r, g, b]);
                }
            }
        };
        let mut pixels = vec![0xff00_0000; (w * h) as usize];
        // too much for one core within a frame
        let rows = (h as usize).div_ceil(CORES);
        std::thread::scope(|scope| {
            for (i, part) in pixels.chunks_mut(rows * w as usize).enumerate() {
                let draw = &draw;
                scope.spawn(move || draw(i * rows, part));
            }
        });
        pixels
    }

    /// Between the pixels; dark beside the sign.
    fn sign_colour(&self, x: f32, y: f32) -> [f32; 3] {
        let (left, top) = (x.floor(), y.floor());
        let (right, low) = (x - left, y - top);
        let mut sum = [0.0; 3];
        for (dx, dy, part) in [
            (0, 0, (1.0 - right) * (1.0 - low)),
            (1, 0, right * (1.0 - low)),
            (0, 1, (1.0 - right) * low),
            (1, 1, right * low),
        ] {
            let (x, y) = (left as i32 + dx, top as i32 + dy);
            if (0..self.sign.width()).contains(&x) && (0..self.sign.height()).contains(&y) {
                let [_, r, g, b] = self.sign.line(y)[x as usize].to_be_bytes();
                sum.iter_mut().zip([r, g, b]).for_each(|(sum, c)| *sum += f32::from(c) * part);
            }
        }
        sum
    }

    fn sign_at(&self, now: f32) -> Image {
        let (w, h) = (self.sign.width(), self.sign.height());
        let image = self.sign_turned(TAU * ease(now / RUNS));
        let flash = ease(1.0 - ((now - RUNS).abs() / FLASH).min(1.0));
        let times = 256 + (180.0 * flash) as u32;
        let pixels = image.iter().map(|colour| brighter(*colour, times)).collect();
        Image::new(w as usize, h as usize, pixels)
    }

    fn draw_sign(&self, canvas: &mut Canvas, now: f32) {
        canvas.blit(&self.sign_at(now), self.corner.0, self.corner.1);
    }

    fn darken(&mut self, canvas: &mut Canvas, dark: f32) -> bool {
        if dark >= 1.0 {
            canvas.fill(canvas.bounds(), 0xff00_0000);
            return false;
        }
        let part = self.seen;
        let whole = self.whole.get_or_insert_with(|| {
            let row = |y| &self.scene.line(y)[part.x as usize..part.right() as usize];
            let mut pixels: Vec<u32> = (part.y..part.bottom()).flat_map(row).copied().collect();
            let mut whole = Canvas::new(&mut pixels, part.w as usize, part.h as usize, part.w as usize);
            whole.blit(&self.sign, self.corner.0 - part.x, self.corner.1 - part.y);
            pixels
        });
        // two colours at once, this is most of the screen
        let times = (256.0 * (1.0 - dark).powi(2)) as u32;
        let darker =
            |c: u32| 0xff00_0000 | (((c & 0xff_00ff) * times) >> 8 & 0xff_00ff) | (((c >> 8 & 0xff) * times) & 0xff00);
        let pixels = whole.iter().map(|colour| darker(*colour)).collect();
        canvas.blit(&Image::new(part.w as usize, part.h as usize, pixels), part.x, part.y);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 1280;
    const H: usize = 720;

    #[test]
    fn it_ends_in_the_dark() {
        let ground = 0xff10_4010;
        let mut farewell = Farewell::new(Image::new(W, H, vec![ground; W * H]));
        let mut px = vec![0x1234_5678; W * H];
        let mut frame = |ms: u64| {
            let mut canvas = Canvas::new(&mut px, W, H, W);
            let goes_on = farewell.draw(&mut canvas, Duration::from_millis(ms));
            let damage = canvas.take_damage();
            (goes_on, damage, px.clone())
        };
        let (goes_on, damage, first) = frame(0);
        assert!(goes_on && damage == Some(Rect::new(0, 0, W as i32, H as i32)));
        // the light leaves nothing behind, and comes to its end before it gets dark
        let (_, _, moved) = frame(900);
        assert!(moved != first);
        let (goes_on, _, still) = frame(1940);
        let left = Rect::new(0, 0, W as i32 / 2, H as i32);
        let is_ground =
            |px: &[u32]| (0..left.h).all(|y| px[y as usize * W..][..left.w as usize].iter().all(|c| *c == ground));
        assert!(goes_on && is_ground(&still) && !(is_ground(&first) && is_ground(&moved)));
        let (goes_on, _, last) = frame(2300);
        assert!(!goes_on && last.iter().all(|c| *c == 0xff00_0000));
    }

    #[test]
    fn the_way_has_no_jumps() {
        let way = way();
        assert!(way.len() > 800);
        assert!(way.windows(2).all(|two| (two[0].0 - two[1].0).hypot(two[0].1 - two[1].1) < 2.5 * STEP));
    }

    #[test]
    fn the_sign_spins_and_never_vanishes() {
        let mut pixels = vec![0xff00_0000; W * H];
        let mut canvas = Canvas::new(&mut pixels, W, H, W);
        canvas.fill(Rect::new(940, 550, 40, 56), 0xff20_80ff);
        let farewell = Farewell::new(Image::new(W, H, pixels));
        let lit = |angle: f32| farewell.sign_turned(angle).iter().filter(|c| **c & 0xff > 0x80).count();
        let whole = lit(0.0);
        assert!(whole > 2000 && farewell.sign_turned(0.0) == farewell.sign.pixels());
        assert!((100..whole / 3).contains(&lit(TAU / 4.0)));
        assert!(lit(TAU / 2.0).abs_diff(whole) < whole / 10);
    }
}
