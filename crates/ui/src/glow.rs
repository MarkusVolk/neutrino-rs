//! The picture of the radio mode in motion: its orbits glow with the sound, and now and then the light runs along them,
//! behind the writing.

use crate::orbits::{EVERY, Light, RUNS};
use crate::{Canvas, Image, Rect, Tint};
use std::rc::Rc;
use std::time::Duration;

/// Less than this is not seen.
const STEP: u8 = 5;
/// What the green gets at most, as a share of what there is.
const LOUDEST: f32 = 0.5;

pub struct Glow {
    scene: Rc<Image>,
    light: Light,
    /// The part of the picture with the orbits.
    orbits: Rect,
    /// The pixels that glow, line by line, and what the loudest sound adds to each of them.
    runs: Vec<Run>,
    adds: Vec<u32>,
    /// How much of a light each pixel lets through, where its colour does not tell.
    seen: Option<Vec<u8>>,
    /// How loud it is, as drawn last.
    level: u8,
}

/// Pixels beside each other.
struct Run {
    x: i32,
    y: i32,
    w: i32,
    /// Where they are in the list.
    at: usize,
}

/// How much of a light behind it a pixel lets through: nothing the yellow writing does.
fn seen(pixel: u32) -> f32 {
    let [_, r, g, _] = pixel.to_be_bytes();
    let yellow = f32::from(r).min(f32::from(g) * 1.5);
    1.0 - ((yellow - 130.0) / 70.0).clamp(0.0, 1.0)
}

/// What the loudest sound adds: to the green of the orbits, less where the red around the writing lies over them, and
/// nothing to the writing. No colour gets more than it has room for, so that a sum needs no look at it.
fn full(pixel: u32) -> u32 {
    let [_, r, g, b] = pixel.to_be_bytes().map(u32::from);
    let is_green = ((g as f32 * 1.3 - r as f32) / g.max(1) as f32).clamp(0.0, 1.0);
    let more = (g as f32 * is_green * seen(pixel) * LOUDEST) as u32;
    // black is not free of traces
    if more < 6 {
        return 0;
    }
    (more / 4).min(255 - r) << 16 | more.min(255 - g) << 8 | (more / 3).min(255 - b)
}

/// As much of it as the pixel has room for.
fn room(add: u32, pixel: u32) -> u32 {
    let of = |shift: u32| (add >> shift & 0xff).min(255 - (pixel >> shift & 0xff)) << shift;
    of(16) | of(8) | of(0)
}

/// The share of it at this level, red and blue in one go.
fn brighter(pixel: u32, full: u32, level: u8) -> u32 {
    let level = u32::from(level);
    let red_blue = ((full & 0xff_00ff) * level) >> 8 & 0xff_00ff;
    let green = ((full >> 8 & 0xff) * level) & 0xff00;
    pixel + red_blue + green
}

/// What is left of `whole` without the holes.
fn without(whole: Rect, holes: &[Rect]) -> Vec<Rect> {
    let mut parts = vec![whole];
    for hole in holes {
        let split = |part: Rect| {
            let hole = hole.intersect(&part);
            if hole.is_empty() {
                return vec![part];
            }
            let (right, bottom) = (part.right() - hole.right(), part.bottom() - hole.bottom());
            vec![
                Rect::new(part.x, part.y, part.w, hole.y - part.y),
                Rect::new(part.x, hole.bottom(), part.w, bottom),
                Rect::new(part.x, hole.y, hole.x - part.x, hole.h),
                Rect::new(hole.right(), hole.y, right, hole.h),
            ]
        };
        parts = parts.into_iter().flat_map(split).filter(|part| !part.is_empty()).collect();
    }
    parts
}

impl Glow {
    /// `plain` is the picture before it got its colours, which tell what is what.
    pub fn new(scene: Rc<Image>, plain: Option<(Rc<Image>, Tint)>) -> Self {
        let (plain, tint) = plain.map_or((scene.clone(), None), |(plain, tint)| (plain, Some(tint)));
        let mut orbits = Rect::default();
        let (mut runs, mut adds) = (Vec::new(), Vec::new());
        for y in 0..scene.height() {
            let mut x = 0;
            let coloured = scene.line(y);
            let add = |(plain, to): (&u32, &u32)| match tint {
                Some(tint) => room(tint.colour(full(*plain)), *to),
                None => full(*plain),
            };
            for run in plain.line(y).chunk_by(|a, b| (full(*a) > 0) == (full(*b) > 0)) {
                let w = run.len() as i32;
                if full(run[0]) > 0 {
                    runs.push(Run { x, y, w, at: adds.len() });
                    adds.extend(run.iter().zip(&coloured[x as usize..]).map(add));
                    orbits = orbits.union(&Rect::new(x, y, w, 1));
                }
                x += w;
            }
        }
        let through = |pixel: &u32| (seen(*pixel) * 255.0) as u8;
        let seen = tint.map(|_| plain.pixels().iter().map(through).collect());
        Self { light: Light::new(&scene, tint), scene, orbits, runs, adds, seen, level: 0 }
    }

    pub fn is_of(&self, scene: &Rc<Image>) -> bool {
        Rc::ptr_eq(&self.scene, scene)
    }

    /// Whether the light is on its way at this time.
    pub fn is_lit(since: Duration) -> bool {
        since.as_nanos() % EVERY.as_nanos() < RUNS.as_nanos()
    }

    /// Puts what glows within a part over pixels that begin with its corner.
    fn glow(&self, pixels: &mut [u32], stride: usize, part: Rect) {
        let first = self.runs.partition_point(|run| run.y < part.y);
        for run in self.runs[first..].iter().take_while(|run| run.y < part.bottom()) {
            let (from, to) = (run.x.max(part.x), (run.x + run.w).min(part.right()));
            if from >= to {
                continue;
            }
            let n = (to - from) as usize;
            let scene = &self.scene.line(run.y)[from as usize..][..n];
            let adds = &self.adds[run.at + (from - run.x) as usize..][..n];
            let row = &mut pixels[(run.y - part.y) as usize * stride + (from - part.x) as usize..][..n];
            for ((to, pixel), full) in row.iter_mut().zip(scene).zip(adds) {
                *to = brighter(*pixel, *full, self.level);
            }
        }
    }

    fn put(&self, canvas: &mut Canvas, (x, y): (i32, i32), part: Rect) {
        let part = part.moved(x, y).intersect(&canvas.clip());
        if part.is_empty() {
            return;
        }
        canvas.note(part);
        let (pixels, stride) = canvas.pixels();
        self.glow(&mut pixels[part.y as usize * stride + part.x as usize..], stride, part.moved(-x, -y));
    }

    /// The light on its way over a part.
    fn shine(&self, canvas: &mut Canvas, (x, y): (i32, i32), part: Rect) {
        let row = |y| &self.scene.line(y)[part.x as usize..part.right() as usize];
        let mut pixels: Vec<u32> = (part.y..part.bottom()).flat_map(row).copied().collect();
        self.glow(&mut pixels, part.w as usize, part);
        let through = |i: usize, pixel: u32| {
            let Some(shares) = &self.seen else { return seen(pixel) };
            let (x, y) = (part.x as usize + i % part.w as usize, part.y as usize + i / part.w as usize);
            f32::from(shares[y * self.scene.width() as usize + x]) / 255.0
        };
        self.light.shine(&mut pixels, part, through);
        canvas.blit(&Image::new(part.w as usize, part.h as usize, pixels), x + part.x, y + part.y);
    }

    /// All of it, the picture with its corner at `x`, `y`.
    pub fn draw(&self, canvas: &mut Canvas, x: i32, y: i32) {
        canvas.blit(&self.scene, x, y);
        self.put(canvas, (x, y), self.orbits);
    }

    /// Draws what is new at this time and with the sound so loud, but not in the `holes`, where something is before it.
    pub fn go(&mut self, canvas: &mut Canvas, corner: (i32, i32), since: Duration, level: u8, holes: &[Rect]) {
        let holes: Vec<Rect> = holes.iter().map(|hole| hole.moved(-corner.0, -corner.1)).collect();
        if level.abs_diff(self.level) >= STEP || level == 0 && self.level > 0 {
            self.level = level;
            for part in without(self.orbits, &holes) {
                self.put(canvas, corner, part);
            }
        }
        let into = (since.as_nanos() % EVERY.as_nanos()) as f32 / RUNS.as_nanos() as f32;
        let lit = self.light.go(into.min(1.0)).intersect(&self.scene.bounds());
        if !lit.is_empty() {
            for part in without(lit, &holes) {
                self.shine(canvas, corner, part);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 640;
    const H: usize = 360;
    const GREEN: u32 = 0xff00_6004;
    const YELLOW: u32 = 0xffff_b000;

    /// Green, with a yellow field in the middle and black at the edge.
    fn scene() -> Rc<Image> {
        let colour = |i: usize| match (i % W, i / W) {
            (280..360, 150..210) => YELLOW,
            (20..620, 20..340) => GREEN,
            _ => 0xff00_0000,
        };
        Rc::new(Image::new(W, H, (0..W * H).map(colour).collect()))
    }

    #[test]
    fn it_glows_behind_the_writing_and_beside_the_holes() {
        let scene = scene();
        let mut glow = Glow::new(scene.clone(), None);
        assert_eq!(glow.orbits, Rect::new(20, 20, 600, 320));
        let mut px = vec![0; W * H];
        let hole = Rect::new(0, 300, W as i32, 60);
        let mut canvas = Canvas::new(&mut px, W, H, W);
        glow.draw(&mut canvas, 0, 0);
        assert_eq!(canvas.pixels().0, scene.pixels(), "silence leaves the picture as it is");
        canvas.take_damage();
        let quiet = Duration::from_secs(5);
        glow.go(&mut canvas, (0, 0), quiet, 0, &[hole]);
        assert_eq!(canvas.take_damage(), None, "nothing is new");
        glow.go(&mut canvas, (0, 0), quiet, 200, &[hole]);
        assert!(canvas.take_damage().unwrap().bottom() <= hole.y);
        let at = |px: &[u32], x: usize, y: usize| px[y * W + x];
        let now = canvas.pixels().0;
        assert!(at(now, 100, 100) >> 8 & 0xff > 0x60);
        assert_eq!((at(now, 300, 180), at(now, 100, 320), at(now, 5, 5)), (YELLOW, GREEN, 0xff00_0000));
        // the light passes, and never over the writing
        let mut lit = 0;
        for ms in (10_000..11_760).step_by(20) {
            glow.go(&mut canvas, (0, 0), Duration::from_millis(ms), 0, &[hole]);
            let now = canvas.pixels().0;
            assert!((150..210).all(|y| (280..360).all(|x| at(now, x, y) == YELLOW)), "{ms}");
            lit = lit.max((0..W * H).filter(|i| now[*i] != scene.pixels()[*i]).count());
        }
        assert!(lit > 100);
        assert_eq!(canvas.pixels().0, scene.pixels());
    }

    #[test]
    fn with_other_colours_the_writing_is_known_from_the_plain_picture() {
        let plain = scene();
        let theme = crate::theme::Theme::parse("menu_Head_red=0\nmenu_Head_green=0\nmenu_Head_blue=50");
        let tint = Tint::of(&theme).unwrap();
        let scene = Rc::new(tint.image(&plain));
        let mut glow = Glow::new(scene.clone(), Some((plain, tint)));
        assert_eq!(glow.orbits, Rect::new(20, 20, 600, 320));
        let mut px = scene.pixels().to_vec();
        let mut canvas = Canvas::new(&mut px, W, H, W);
        glow.go(&mut canvas, (0, 0), Duration::from_millis(600), 200, &[]);
        let (now, before) = (canvas.pixels().0, scene.pixels());
        let blue = |px: &[u32], i: usize| px[i] & 0xff;
        assert!(blue(now, 100 * W + 100) > blue(before, 100 * W + 100));
        for y in 150..210 {
            assert_eq!(now[y * W + 280..y * W + 360], before[y * W + 280..y * W + 360]);
        }
    }

    #[test]
    fn holes_are_left_out() {
        let whole = Rect::new(0, 0, 100, 100);
        let holes = [Rect::new(10, 10, 20, 20), Rect::new(20, 20, 200, 30), Rect::new(300, 0, 5, 5)];
        let parts = without(whole, &holes);
        for y in 0..100 {
            for x in 0..100 {
                let point = Rect::new(x, y, 1, 1);
                let covered = parts.iter().filter(|part| !part.intersect(&point).is_empty()).count();
                let is_hole = holes.iter().any(|hole| !hole.intersect(&point).is_empty());
                assert_eq!(covered, usize::from(!is_hole), "{x} {y}");
            }
        }
    }
}
