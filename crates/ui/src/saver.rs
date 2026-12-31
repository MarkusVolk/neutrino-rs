//! What moves on the screen while nobody looks, so that nothing burns in: the time in the atom of the other pictures. It
//! fades away and comes back at another place, and a light runs along the orbits.

use crate::orbits::{Light, RUNS, atom};
use crate::{Action, Canvas, Image, Rect, Reply, Screen, Skin};
use std::rc::Rc;
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(20);
const FADES: Duration = Duration::from_millis(500);
/// The light starts so long after it came to a place.
const LIGHT: Duration = Duration::from_millis(900);
/// And again so long after its last start.
const EVERY: Duration = Duration::from_secs(4);

pub struct SaverScreen {
    skin: Rc<Skin>,
    size: (i32, i32),
    time: String,
    text: String,
    /// The place in thousandths of what is free.
    at: (i32, i32),
    colour: u32,
    /// How long it is there, and has been.
    stays: Option<Duration>,
    since: Duration,
    /// Made for the time, the text and the colour.
    scene: Option<Scene>,
    /// How much of it there was when it was drawn last, of 255.
    shown: u32,
    stale: bool,
}

struct Scene {
    atom: Image,
    /// What is before the light.
    writing: Image,
    /// Both, without a light.
    whole: Image,
    light: Light,
}

/// Each value becomes the mean of those around it, in both directions.
fn blur(values: &mut [f32], w: usize, radius: usize) {
    let h = values.len() / w;
    let mut line = Vec::new();
    for (lines, n, step, next) in [(h, w, 1, w), (w, h, w, 1)] {
        for first in (0..lines).map(|i| i * next) {
            line.clear();
            line.extend((0..n).map(|i| values[first + i * step]));
            let mut sum: f32 = line.iter().take(radius).sum();
            for i in 0..n {
                sum += line.get(i + radius).unwrap_or(&0.0);
                values[first + i * step] = sum.max(0.0) / (2 * radius + 1) as f32;
                sum -= i.checked_sub(radius).map_or(0.0, |i| line[i]);
            }
        }
    }
}

/// How much of each pixel the writing covers.
fn covered(w: usize, h: usize, draw: impl FnOnce(&mut Canvas)) -> Vec<f32> {
    let mut pixels = vec![0xff00_0000; w * h];
    draw(&mut Canvas::new(&mut pixels, w, h, w));
    pixels.into_iter().map(|pixel| (pixel & 0xff) as f32 / 255.0).collect()
}

impl Scene {
    fn new(skin: &Skin, (w, h): (i32, i32), time: &str, text: &str, colour: u32) -> Self {
        let (large, small) = (skin.fonts.face(h / 7, true), skin.fonts.face(h / 30, false));
        let width = w * 45 / 100;
        let orbits = width * 9 / 16;
        let (w, h) = (width as usize, (orbits + if text.is_empty() { 0 } else { small.height() }) as usize);
        let sharp = covered(w, h, |canvas| {
            let (x, y) = ((width - large.width(time)) / 2, (orbits - large.height()) / 2);
            large.draw(canvas, x.max(0), large.baseline(y, large.height()), width, time, !0);
        });
        let title = covered(w, h, |canvas| {
            let x = (width - small.width(text)) / 2;
            small.draw(canvas, x.max(0), small.baseline(orbits, small.height()), width, text, !0);
        });
        let mut glow = sharp.clone();
        let mut inside = sharp.clone();
        for _ in 0..3 {
            blur(&mut glow, w, (large.height() / 14).max(1) as usize);
        }
        blur(&mut inside, w, (large.height() / 45).max(1) as usize);

        let [_, r, g, b] = colour.to_be_bytes().map(f32::from);
        let most = r.max(g).max(b).max(1.0);
        let [_, tr, tg, tb] = skin.theme.infobar_head_text.to_be_bytes().map(|c| f32::from(c) * 0.7);
        let pixel = |i: usize| {
            let (sharp, title) = (sharp[i], title[i]);
            let glow = (glow[i] * 1.3).min(0.85) * (1.0 - sharp) * (1.0 - title);
            let alpha = sharp + glow + title * (1.0 - sharp);
            if alpha < 0.004 {
                return 0;
            }
            // brighter at the edges, like a tube
            let edge = ((1.0 - inside[i]) * 2.0).clamp(0.0, 1.0);
            let of = |c: f32, title_c: f32| {
                let face = c * 0.86 + (c * 0.9 + 32.0 - c * 0.86) * edge;
                let deep = c * (c / most).powf(1.5) * 0.8;
                ((face.min(255.0) * sharp + deep * glow + title_c * title * (1.0 - sharp)) / alpha) as u8
            };
            u32::from_be_bytes([(alpha.min(1.0) * 255.0) as u8, of(r, tr), of(g, tg), of(b, tb)])
        };
        let writing = Image::new(w, h, (0..w * h).map(pixel).collect());
        let tint = skin.pictures.tint();
        let mut atom = atom(w, h);
        if let Some(tint) = tint {
            atom = tint.image(&atom);
        }
        let mut whole = atom.pixels().to_vec();
        Canvas::new(&mut whole, w, h, w).blit(&writing, 0, 0);
        Self { light: Light::new(&atom, tint), atom, writing, whole: Image::new(w, h, whole) }
    }

    /// Draws a part, so much of 255, the picture with its corner at `x`, `y`.
    fn draw(&self, canvas: &mut Canvas, (x, y): (i32, i32), part: Rect, shown: u32) {
        if self.light.is_on() {
            let row = |y| &self.atom.line(y)[part.x as usize..part.right() as usize];
            let mut pixels: Vec<u32> = (part.y..part.bottom()).flat_map(row).copied().collect();
            self.light.shine(&mut pixels, part, |_, _| 1.0);
            let (w, h) = (part.w as usize, part.h as usize);
            Canvas::new(&mut pixels, w, h, w).blit_part(&self.writing, part, 0, 0);
            canvas.blit(&Image::new(w, h, pixels), x + part.x, y + part.y);
            return;
        }
        let part = part.moved(x, y).intersect(&canvas.clip());
        if part.is_empty() {
            return;
        }
        canvas.note(part);
        let (pixels, stride) = canvas.pixels();
        for (line, row) in (part.y..part.bottom()).zip(pixels[part.y as usize * stride..].chunks_mut(stride)) {
            let from = &self.whole.line(line - y)[(part.x - x) as usize..][..part.w as usize];
            for (to, pixel) in row[part.x as usize..part.right() as usize].iter_mut().zip(from) {
                // red and blue in one go
                let red_blue = (((pixel & 0xff_00ff) * (shown + 1)) >> 8) & 0xff_00ff;
                let green = (((pixel >> 8) & 0xff) * (shown + 1)) & 0xff00;
                *to = 0xff00_0000 | red_blue | green;
            }
        }
    }
}

impl SaverScreen {
    pub fn new(skin: Rc<Skin>, size: (i32, i32)) -> Self {
        Self {
            skin,
            size,
            time: String::new(),
            text: String::new(),
            at: (500, 500),
            colour: !0,
            stays: None,
            since: Duration::ZERO,
            scene: None,
            shown: 0,
            stale: true,
        }
    }

    /// The time, and a line below it that may be empty.
    pub fn set(&mut self, time: String, text: String) {
        if (&self.time, &self.text) != (&time, &text) {
            (self.time, self.text) = (time, text);
            self.scene = None;
        }
    }

    /// To another place, given by two numbers of any size, and in another colour. It fades away before the time is over.
    pub fn go(&mut self, place: (u32, u32), colour: u32, stays: Option<Duration>) {
        self.at = ((place.0 % 1000) as i32, (place.1 % 1000) as i32);
        let colour = colour | 0xff00_0000;
        if colour != self.colour {
            self.colour = colour;
            self.scene = None;
        }
        (self.stays, self.since) = (stays, Duration::ZERO);
        self.stale = true;
    }

    /// So long it has been there now.
    pub fn go_on(&mut self, since: Duration) {
        self.since = since;
    }

    /// When it fades away, if there is time for that.
    fn leaves(&self) -> Option<Duration> {
        self.stays.filter(|stays| *stays >= 4 * FADES).map(|stays| stays - FADES)
    }

    /// Which light is on or comes next, by its start.
    fn light(&self) -> Option<Duration> {
        let rounds = self.since.saturating_sub(LIGHT).as_nanos() / EVERY.as_nanos();
        let mut start = LIGHT + EVERY * rounds as u32;
        if self.since >= start + RUNS {
            start += EVERY;
        }
        // not one that would have to break off
        self.stays.is_none_or(|stays| start + RUNS <= self.leaves().unwrap_or(stays)).then_some(start)
    }

    /// How long nothing changes by itself.
    pub fn rests(&self) -> Option<Duration> {
        let leaves = self.leaves();
        if self.since < FADES && (self.stays.is_none() || leaves.is_some()) {
            return Some(FRAME);
        }
        let next = self.light().into_iter().chain(leaves).min()?;
        Some(next.saturating_sub(self.since).max(FRAME))
    }

    fn share(&self) -> u32 {
        let leaves = self.leaves();
        if self.stays.is_some() && leaves.is_none() {
            return 255;
        }
        let gone = leaves.map_or(Duration::ZERO, |leaves| self.since.saturating_sub(leaves));
        let there = self.since.min(FADES).min(FADES.saturating_sub(gone));
        (there.as_millis() * 255 / FADES.as_millis()) as u32
    }
}

impl Screen for SaverScreen {
    /// Whoever shows it takes it away with the first key.
    fn on_action(&mut self, _: Action) -> Reply {
        Reply::Close
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let shown = self.share();
        let light = self.light().and_then(|start| self.since.checked_sub(start));
        self.stale |= self.scene.is_none();
        let scene =
            self.scene.get_or_insert_with(|| Scene::new(&self.skin, self.size, &self.time, &self.text, self.colour));
        let bounds = scene.atom.bounds();
        let x = (self.size.0 - bounds.w).max(0) * self.at.0 / 1000;
        let y = (self.size.1 - bounds.h).max(0) * self.at.1 / 1000;
        let lit = scene.light.go(light.map_or(1.0, |light| light.as_secs_f32() / RUNS.as_secs_f32()));
        let stale = std::mem::take(&mut self.stale);
        if stale {
            canvas.fill(canvas.bounds(), 0xff00_0000);
        }
        let is_whole = stale || shown != self.shown;
        self.shown = shown;
        let part = if is_whole { bounds } else { lit.intersect(&bounds) };
        if !part.is_empty() {
            scene.draw(canvas, (x, y), part, shown);
        }
    }

    fn invalidate(&mut self) {
        self.stale = true;
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    #[test]
    fn stays_on_the_screen_wherever_it_is() {
        let Some(skin) = skins().next() else { return };
        let mut screen = SaverScreen::new(skin, (1280, 720));
        let mut stage = Stage::new();
        let long = "What is on ".repeat(40);
        screen.set("20:15".into(), long.clone());
        for place in [(0, 0), (999, 999), (u32::MAX, 7)] {
            screen.go(place, 0xff_00_00, Some(Duration::from_secs(10)));
            assert!(stage.draw(&mut screen).is_some());
            // fades, the light, and the rest
            for ms in [200, 500, 1200, 1220, 2000, 3000, 5500, 9700] {
                screen.go_on(Duration::from_millis(ms));
                assert!(stage.draw(&mut screen).is_some(), "{ms}");
                stage.assert_fresh(&mut screen);
            }
        }
        screen.go((1, 1), 0xff_00_00, None);
        screen.go_on(Duration::from_secs(4));
        stage.draw(&mut screen);
        screen.set("20:15".into(), long);
        assert_eq!(stage.draw(&mut screen), None);
        screen.set("20:16".into(), String::new());
        assert!(stage.draw(&mut screen).is_some());
        stage.assert_fresh(&mut screen);
    }

    #[test]
    fn it_rests_when_nothing_moves() {
        let Some(skin) = skins().next() else { return };
        let mut screen = SaverScreen::new(skin, (1280, 720));
        let ms = Duration::from_millis;
        let mut rests = |stays: Option<u64>, since| {
            screen.go((0, 0), 0, stays.map(ms));
            screen.go_on(ms(since));
            (screen.rests(), screen.share())
        };
        assert_eq!(rests(Some(10_000), 0), (Some(FRAME), 0));
        assert_eq!(rests(Some(10_000), 600), (Some(ms(300)), 255));
        assert_eq!(rests(Some(10_000), 1000), (Some(FRAME), 255));
        assert_eq!(rests(Some(10_000), 2600), (Some(ms(2300)), 255));
        // after the second one it only leaves
        assert_eq!(rests(Some(10_000), 6600), (Some(ms(2900)), 255));
        assert_eq!(rests(Some(10_000), 10_000), (Some(FRAME), 0));
        // no time for anything
        assert_eq!(rests(Some(1000), 0), (None, 255));
        // it never leaves, but the light comes again
        assert_eq!(rests(None, 2600), (Some(ms(2300)), 255));
    }
}
