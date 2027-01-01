//! A record that turns while music plays, seen from above. Only its label is drawn anew for that.

use crate::pictures::Known;
use crate::{Canvas, Image, Rect, Skin, Tint};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

/// All places are those in a picture of this width.
const WIDTH: i32 = 1920;
const HEIGHT: i32 = 1080;
const SPINDLE: (f32, f32) = (630.0, 540.0);
const LABEL: f32 = 148.0;
/// The hole in the label.
const HOLE: f32 = 9.0;
const PIVOT: (f32, f32) = (1335.0, 225.0);
/// Tenths of a degree from how the arm is drawn to the first groove, and from there to the last one.
const FIRST: i32 = 94;
const ALL: i32 = 179;
const WINDOW: Rect = Rect::new(1252, 743, 598, 236);
/// Where the sound is drawn.
const WAVE: Rect = Rect::new(1130, 440, 790, 240);
/// So many points make its line.
pub const POINTS: usize = 160;
/// How far its light goes, in tenths of a pixel.
const SHINE: usize = 260;

/// The field for the writing on a label: its upper edge and its rows, in hundredths of the radius.
const FIELD: (i32, i32) = (-64, 18);

/// A logo on a label stands above the hole: its lower edge, and how far from the middle its corners may be, in hundredths
/// of the radius.
const LOGO: (f32, f32) = (14.0, 88.0);

/// How many pictures make a turn, and how long each one stays: about 33 turns a minute.
const STEPS: usize = 88;
pub const STEP: Duration = Duration::from_millis(20);
/// The others are these, turned by a quarter, a half and three quarters.
const KEPT: usize = STEPS / 4;

/// The picture without its arm, the arm, and the label of a title without a cover.
const FILES: [&str; 3] = ["turntable.jpg", "turntable_arm.png", "turntable_label.png"];
/// Where the arm is in the picture.
const ARM: Rect = Rect::new(744, 35, 777, 839);
/// Of the lines in the window, before the theme.
const COLOURS: [u32; 3] = [0xff_ff_c0_28, 0xff_46_e0_60, 0xff_5c_b4_ff];

pub struct Turntable {
    skin: Rc<Skin>,
    /// The colours it was made with.
    tint: Option<Tint>,
    /// The folder with the pictures.
    dir: PathBuf,
    /// The room for it, and what it takes of that.
    room: Rect,
    place: Rect,
    scene: Option<Rc<Image>>,
    /// What the label shows, instead of its own picture.
    cover: Option<PathBuf>,
    /// Which file it was made from.
    label: Option<(PathBuf, Image)>,
    /// The same with the title on it, if it has none of its own.
    printed: Option<Image>,
    /// The label at the first steps.
    turned: Vec<Image>,
    /// Those for another label are being made.
    coming: Option<Receiver<Vec<Image>>>,
    step: usize,
    arm: Option<Arc<Image>>,
    lying: Option<Lying>,
    /// It moves on when this is made.
    moving: Option<Receiver<Lying>>,
    /// Where it still has to be drawn since it moved, a part at a time.
    parts: Vec<Rect>,
    angle: i32,
    lines: [String; 3],
    /// The sound, from -1 to 1, and the light of its line by the distance.
    wave: Vec<f32>,
    shine: Vec<[u32; 3]>,
    stale: Stale,
}

/// The arm at an angle, and its corner.
struct Lying {
    angle: i32,
    image: Image,
    corner: (i32, i32),
}

/// In so many parts the arm is drawn when it moves, as all at once would hold up the record.
const PARTS: i32 = 8;

#[derive(Default)]
struct Stale {
    all: bool,
    label: bool,
    lines: bool,
    wave: bool,
}

/// `size` large, the point `from` of the image at `to`, turned by so many degrees against the clock.
fn turned(image: &Image, size: (i32, i32), from: (f32, f32), to: (f32, f32), degrees: f32) -> Image {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (w, h) = (image.width(), image.height());
    let source = image.pixels();
    let at = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= w || y >= h { 0 } else { source[(y * w + x) as usize] }
    };
    let mut pixels = Vec::with_capacity((size.0 * size.1) as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let (dx, dy) = (x as f32 + 0.5 - to.0, y as f32 + 0.5 - to.1);
            let sx = from.0 + dx * cos - dy * sin - 0.5;
            let sy = from.1 + dx * sin + dy * cos - 0.5;
            let (left, top) = (sx.floor(), sy.floor());
            let (fx, fy) = (((sx - left) * 256.0) as u32, ((sy - top) * 256.0) as u32);
            let (left, top) = (left as i32, top as i32);
            let parts = [
                (at(left, top), (256 - fx) * (256 - fy)),
                (at(left + 1, top), fx * (256 - fy)),
                (at(left, top + 1), (256 - fx) * fy),
                (at(left + 1, top + 1), fx * fy),
            ];
            // weighed by alpha
            let alpha: u32 = parts.iter().map(|(c, share)| (c >> 24) * (share >> 4)).sum();
            if alpha == 0 {
                pixels.push(0);
                continue;
            }
            let of = |s: u32| parts.iter().map(|(c, share)| (c >> s & 0xff) * (((c >> 24) * (share >> 4)) >> 4)).sum();
            let ch = |s: u32| {
                let sum: u32 = of(s);
                (sum / (alpha >> 4).max(1)).min(255) << s
            };
            pixels.push((alpha >> 12).min(255) << 24 | ch(16) | ch(8) | ch(0));
        }
    }
    Image::new(size.0 as usize, size.1 as usize, pixels)
}

/// Nothing at both ends, and all of it in between.
fn fade(at: f32) -> f32 {
    let near = (at.min(1.0 - at) / 0.22).clamp(0.0, 1.0);
    near * near * (3.0 - 2.0 * near)
}

/// What is drawn when nobody tells how the sound is.
fn still() -> Vec<f32> {
    let at = |i: usize| i as f32 / POINTS as f32;
    (0..POINTS).map(|i| 0.6 * (at(i) * 46.0).sin() * (at(i) * 5.2).sin()).collect()
}

/// The light of a neon tube at each tenth of a pixel from it.
fn shine(tint: Option<Tint>) -> Vec<[u32; 3]> {
    let colour = tint.map_or([0.05, 0.62, 0.10], |tint| tint.orbits().map(|part| (part * 0.62).max(0.05)));
    let of = |i: usize| {
        let away = i as f32 / 10.0;
        let tube = 1.0 / (1.0 + ((away - 1.4) * 2.2).exp());
        let glow = 0.42 * (-(away / 11.0).powi(2)).exp() + 0.10 * (-away / 15.4).exp();
        let edge = 1.0 - i as f32 / SHINE as f32;
        colour.map(|c| 1.0 - (-1.35 * (c * glow * edge + tube * (c * 1.5 + 0.22))).exp()).map(|c| (c * 256.0) as u32)
    };
    (0..SHINE).map(of).collect()
}

fn label_at(label: &Image, step: usize, (hole, outer): (f32, f32)) -> Image {
    let side = label.width();
    let half = side as f32 / 2.0;
    let degrees = -(360.0 * step as f32 / STEPS as f32);
    let image = turned(label, (side, side), (half, half), (half, half), degrees);
    let pixels = image.pixels().iter().enumerate().map(|(i, c)| {
        let (x, y) = ((i as i32 % side) as f32 + 0.5 - half, (i as i32 / side) as f32 + 0.5 - half);
        let far = x.hypot(y);
        let cover = (outer - far + 0.5).clamp(0.0, 1.0) * (far - hole + 0.5).clamp(0.0, 1.0);
        let [a, r, g, b] = c.to_be_bytes();
        u32::from_be_bytes([(f32::from(a) * cover) as u8, r, g, b])
    });
    Image::new(side as usize, side as usize, pixels.collect())
}

/// The middle of a picture, `side` large.
fn square_of(image: &Image, side: i32) -> Image {
    let square = image.width().min(image.height());
    let (left, top) = ((image.width() - square) / 2, (image.height() - square) / 2);
    let pixels = (top..top + square).flat_map(|y| &image.line(y)[left as usize..(left + square) as usize]);
    Image::new(square as usize, square as usize, pixels.copied().collect()).scaled(side as usize, side as usize)
}

/// Too wide or too high for a cover.
fn is_logo(image: &Image) -> bool {
    let (w, h) = (image.width(), image.height());
    w.max(h) * 4 > w.min(h) * 5
}

/// All of a logo on a label with this radius.
fn with_logo(label: &Image, logo: &Image, radius: f32) -> Image {
    let side = label.width();
    let mut pixels = label.pixels().to_vec();
    // without what is clear around it
    let is_seen = |x: i32, y: i32| logo.line(y)[x as usize] >> 24 > 16;
    let (w, h) = (logo.width(), logo.height());
    let mut rows = (0..h).filter(|&y| (0..w).any(|x| is_seen(x, y)));
    let mut columns = (0..w).filter(|&x| (0..h).any(|y| is_seen(x, y)));
    let (Some(top), Some(left)) = (rows.next(), columns.next()) else { return label.clone() };
    let (bottom, right) = (rows.next_back().unwrap_or(top) + 1, columns.next_back().unwrap_or(left) + 1);
    let seen = (top..bottom).flat_map(|y| &logo.line(y)[left as usize..right as usize]);
    let seen = Image::new((right - left) as usize, (bottom - top) as usize, seen.copied().collect());
    let (low, far) = (LOGO.0 * radius / 100.0, LOGO.1 * radius / 100.0);
    let wide = seen.width() as f32 / seen.height() as f32;
    let fits = |h: &i32| (*h as f32 * wide / 2.0).hypot(low + *h as f32) <= far;
    let h = (1..side).take_while(fits).last().unwrap_or(1);
    let w = ((h as f32 * wide) as i32).max(1);
    let (x, y) = ((side - w) / 2, side / 2 - low as i32 - h);
    Canvas::new(&mut pixels, side as usize, side as usize, side as usize).blit(
        &seen.scaled(w as usize, h as usize),
        x,
        y,
    );
    Image::new(side as usize, side as usize, pixels)
}

/// The arm turned about `pivot`, only as much of it as there is on the screen.
fn arm_at(arm: &Image, angle: i32, from: (f32, f32), pivot: (f32, f32), screen: (i32, i32)) -> Lying {
    let degrees = angle as f32 / 10.0;
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (w, h) = (arm.width() as f32, arm.height() as f32);
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| {
        let (x, y) = (x - from.0, y - from.1);
        (pivot.0 + x * cos + y * sin, pivot.1 + y * cos - x * sin)
    });
    let least = |of: fn(&(f32, f32)) -> f32| corners.iter().map(of).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
    let most = |of: fn(&(f32, f32)) -> f32| corners.iter().map(of).fold(f32::MIN, f32::max).ceil() as i32;
    let (left, top) = (least(|c| c.0), least(|c| c.1));
    let (right, bottom) = (most(|c| c.0).min(screen.0), most(|c| c.1).min(screen.1));
    let to = (pivot.0 - left as f32, pivot.1 - top as f32);
    let image = turned(arm, ((right - left).max(1), (bottom - top).max(1)), from, to, degrees);
    Lying { angle, image, corner: (left, top) }
}

/// A square image, turned with the clock by so many quarters.
fn quarters(image: &Image, count: usize) -> Image {
    let side = image.width() as usize;
    let (from, last) = (image.pixels(), side - 1);
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        match count % 4 {
            0 => pixels.extend_from_slice(&from[y * side..][..side]),
            1 => pixels.extend((0..side).map(|x| from[(last - x) * side + y])),
            2 => pixels.extend(from[(last - y) * side..][..side].iter().rev()),
            _ => pixels.extend((0..side).map(|x| from[x * side + last - y])),
        }
    }
    Image::new(side, side, pixels)
}

impl Turntable {
    pub fn new(skin: Rc<Skin>, dir: &Path) -> Self {
        Self {
            tint: skin.pictures.tint(),
            skin,
            dir: dir.to_owned(),
            room: Rect::default(),
            place: Rect::default(),
            scene: None,
            cover: None,
            label: None,
            printed: None,
            turned: Vec::new(),
            coming: None,
            step: 0,
            arm: None,
            lying: None,
            moving: None,
            parts: Vec::new(),
            angle: FIRST,
            lines: Default::default(),
            wave: still(),
            shine: Vec::new(),
            stale: Stale::default(),
        }
    }

    /// Where it is on the screen.
    pub fn set_place(&mut self, room: Rect) {
        if self.room == room {
            return;
        }
        let w = room.w.min(room.h * WIDTH / HEIGHT);
        let h = w * HEIGHT / WIDTH;
        if self.place.w != w {
            self.begin_again();
        }
        self.room = room;
        self.place = Rect::new(room.x + (room.w - w) / 2, room.y + (room.h - h) / 2, w, h);
        self.stale.all = true;
    }

    fn begin_again(&mut self) {
        (self.scene, self.arm, self.label, self.lying) = (None, None, None, None);
        (self.printed, self.coming, self.turned) = (None, None, Vec::new());
        (self.moving, self.parts) = (None, Vec::new());
    }

    pub fn set_cover(&mut self, cover: Option<PathBuf>) {
        self.cover = cover;
    }

    /// How much of the title is over, in thousandths.
    pub fn set_done(&mut self, done: i32) {
        self.angle = FIRST - ALL * done.clamp(0, 1000) / 1000;
    }

    /// What the window tells, where it is large enough to be read.
    pub fn set_lines(&mut self, lines: [String; 3]) {
        self.stale.lines |= self.lines != lines;
        if self.lines[..2] != lines[..2] {
            self.printed = None;
        }
        self.lines = lines;
    }

    /// The record goes on by one step.
    pub fn turn(&mut self) {
        if !self.turned.is_empty() {
            self.step = (self.step + 1) % STEPS;
            self.stale.label = true;
        }
    }

    /// There is something to draw soon, even if the record stands.
    pub fn is_coming(&self) -> bool {
        self.coming.is_some() || self.moving.is_some() || !self.parts.is_empty()
    }

    /// The sound of this moment; without it there is a picture of one.
    pub fn set_wave(&mut self, wave: Option<&[f32; POINTS]>) {
        let wave = wave.map_or_else(still, |wave| wave.to_vec());
        self.stale.wave |= self.wave != wave;
        self.wave = wave;
    }

    /// Something else was drawn there.
    pub fn invalidate(&mut self) {
        self.stale.all = true;
    }

    fn colour(&self, own: u32) -> u32 {
        self.tint.map_or(own, |tint| tint.colour(own))
    }

    fn px(&self, v: f32) -> f32 {
        v * self.place.w as f32 / WIDTH as f32
    }

    /// A place in the picture, on the screen.
    fn part(&self, r: Rect) -> Rect {
        let of = |v: i32| v * self.place.w / WIDTH;
        let (x, y) = (of(r.x), of(r.y));
        Rect::new(self.place.x + x, self.place.y + y, of(r.right()) - x, of(r.bottom()) - y)
    }

    /// Half the side of the square with the label.
    fn reach(&self) -> i32 {
        self.px(LABEL).ceil() as i32 + 1
    }

    fn label_place(&self) -> Rect {
        let half = self.reach();
        let (x, y) = (self.px(SPINDLE.0) as i32, self.px(SPINDLE.1) as i32);
        Rect::new(self.place.x + x - half, self.place.y + y - half, 2 * half, 2 * half)
    }

    /// Takes the pictures that have been read since.
    fn load(&mut self) {
        let tint = self.skin.pictures.tint();
        if self.tint != tint {
            self.tint = tint;
            self.shine.clear();
            self.begin_again();
        }
        let get = |path: &Path, size| match self.skin.pictures.get(path, size) {
            Known::There(image) => Some(image),
            _ => None,
        };
        let arm = (self.px(ARM.w as f32) as i32, self.px(ARM.h as f32) as i32);
        if self.scene.is_none() {
            self.scene = get(&self.dir.join(FILES[0]), (self.place.w, self.place.h));
            self.stale.all |= self.scene.is_some();
        }
        if self.arm.is_none() {
            self.arm = get(&self.dir.join(FILES[1]), arm).map(|arm| Arc::new((*arm).clone()));
            self.stale.all |= self.arm.is_some();
        }
        let side = 2 * self.reach();
        let own = self.dir.join(FILES[2]);
        let is_shown = |path: &Path| self.label.as_ref().is_some_and(|(shown, _)| shown == path);
        // one that cannot be read leaves the label as it comes from the factory
        let found = [self.cover.as_ref(), Some(&own)].into_iter().flatten().find_map(|path| {
            if is_shown(path) {
                return Some(None);
            }
            match self.skin.pictures.get(path, (2 * side, 2 * side)) {
                Known::There(image) => Some(Some((path.clone(), image))),
                Known::Not => Some(None),
                Known::Unreadable => None,
            }
        });
        if let Some(Some((path, image))) = found {
            let label = if path != own && is_logo(&image) {
                match self.skin.pictures.get(&own, (2 * side, 2 * side)) {
                    Known::There(label) => Some(with_logo(&square_of(&label, side), &image, self.px(LABEL))),
                    Known::Not => None,
                    Known::Unreadable => Some(square_of(&image, side)),
                }
            } else {
                Some(square_of(&image, side))
            };
            if let Some(label) = label {
                self.label = Some((path, label));
                self.printed = None;
            }
        }
        if self.printed.is_none() && self.label.is_some() {
            self.printed = self.print();
            self.coming = self.printed.clone().map(|label| self.make(label));
        }
        match self.coming.as_ref().map(Receiver::try_recv) {
            Some(Ok(turned)) => {
                (self.turned, self.coming) = (turned, None);
                self.stale.label = true;
            }
            Some(Err(TryRecvError::Disconnected)) => self.coming = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    /// The label with the title and who plays it, if it is not a cover.
    fn print(&self) -> Option<Image> {
        let (path, label) = self.label.as_ref()?;
        let (side, half) = (label.width(), self.reach());
        let of = |hundredths: i32| self.px(LABEL) as i32 * hundredths / 100;
        let row = of(FIELD.1);
        let [title, by, _] = &self.lines;
        // smaller than this nobody can read it
        if row < 10 || title.is_empty() || self.cover.as_ref() == Some(path) {
            return Some(label.clone());
        }
        let mut pixels = label.pixels().to_vec();
        let mut canvas = Canvas::new(&mut pixels, side as usize, side as usize, side as usize);
        let top = half + of(FIELD.0);
        let max = of(150);
        let bold = self.skin.fonts.face(row * 8 / 10, true);
        let thin = self.skin.fonts.face(row * 7 / 10, false);
        let mut title = bold.wrap(title, max).into_iter();
        let first = title.next().unwrap_or_default();
        let rest = title.collect::<Vec<_>>().join(" ");
        let lines = [(&bold, first.as_str()), (&bold, rest.as_str()), (&thin, by.as_str())];
        let lines: Vec<_> = lines.into_iter().filter(|(_, line)| !line.is_empty()).collect();
        let top = top + (3 - lines.len() as i32) * row / 2;
        for (i, (face, line)) in lines.into_iter().enumerate() {
            let x = half - face.width(line).min(max) / 2;
            face.draw(&mut canvas, x, face.baseline(top + i as i32 * row, row), max, line, self.colour(COLOURS[0]));
        }
        Some(Image::new(side as usize, side as usize, pixels))
    }

    /// The label at the first steps, round and with its hole. That takes a while.
    fn make(&self, label: Image) -> Receiver<Vec<Image>> {
        let (tell, made) = channel();
        let (outer, hole) = (self.px(LABEL), self.px(HOLE));
        std::thread::spawn(move || {
            let of = |step| label_at(&label, step, (hole, outer));
            // nobody may wait for it any more
            let _ = tell.send((0..KEPT).map(of).collect());
        });
        made
    }

    /// The arm at its angle. That takes a while.
    fn lay(&self, arm: &Arc<Image>) -> Receiver<Lying> {
        let (tell, made) = channel();
        let (arm, angle, screen) = (arm.clone(), self.angle, (self.place.w, self.place.h));
        let pivot = (self.px(PIVOT.0), self.px(PIVOT.1));
        let from = (self.px(PIVOT.0 - ARM.x as f32), self.px(PIVOT.1 - ARM.y as f32));
        std::thread::spawn(move || {
            // nobody may wait for it any more
            let _ = tell.send(arm_at(&arm, angle, from, pivot, screen));
        });
        made
    }

    /// Takes the arm when it has moved.
    fn follow(&mut self) {
        let Some(arm) = &self.arm else { return };
        match self.moving.as_ref().map(Receiver::try_recv) {
            Some(Ok(lying)) => {
                let before = self.arm_place();
                (self.lying, self.moving) = (Some(lying), None);
                let Some(now) = self.arm_place() else { return };
                let all = before.map_or(now, |before| before.union(&now));
                let at = |i: i32| all.y + all.h * i / PARTS;
                self.parts = (0..PARTS).rev().map(|i| Rect::new(all.x, at(i), all.w, at(i + 1) - at(i))).collect();
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => self.moving = None,
            None if self.lying.as_ref().is_none_or(|lying| lying.angle != self.angle) => {
                self.moving = Some(self.lay(arm));
            }
            None => {}
        }
    }

    fn arm_place(&self) -> Option<Rect> {
        let Lying { image, corner: (x, y), .. } = self.lying.as_ref()?;
        Some(image.bounds().moved(self.place.x + x, self.place.y + y))
    }

    /// The screen may be shown at any moment, so a part gets there only when it is complete.
    fn paint(&self, canvas: &mut Canvas, part: Rect) {
        let Some(scene) = &self.scene else { return };
        let part = part.intersect(&self.place);
        if part.is_empty() {
            return;
        }
        let (w, h) = (part.w as usize, part.h as usize);
        let mut pixels = vec![0xff00_0000; w * h];
        let mut ready = Canvas::new(&mut pixels, w, h, w);
        ready.blit(scene, self.place.x - part.x, self.place.y - part.y);
        self.draw_wave(&mut pixels, part);
        let mut ready = Canvas::new(&mut pixels, w, h, w);
        if let Some(label) = self.turned.get(self.step % KEPT) {
            let place = self.label_place();
            ready.blit(&quarters(label, self.step / KEPT), place.x - part.x, place.y - part.y);
        }
        if let (Some(lying), Some(place)) = (&self.lying, self.arm_place()) {
            ready.blit(&lying.image, place.x - part.x, place.y - part.y);
        }
        self.write(&mut ready, part);
        canvas.blit(&Image::new(w, h, pixels), part.x, part.y);
    }

    /// The line of the sound, as light on what is there.
    fn draw_wave(&self, pixels: &mut [u32], part: Rect) {
        let place = self.part(WAVE);
        let seen = place.intersect(&part);
        if seen.is_empty() || self.shine.is_empty() {
            return;
        }
        let height = |x: i32| {
            let at = (x - place.x).max(0) as f32 / place.w as f32 * (POINTS - 1) as f32;
            let i = (at as usize).min(POINTS - 2);
            let of = self.wave[i] + (self.wave[i + 1] - self.wave[i]) * (at - i as f32).min(1.0);
            place.y as f32 + place.h as f32 * (0.5 - 0.36 * of.clamp(-1.0, 1.0) * fade(at / POINTS as f32))
        };
        let far = self.px((SHINE / 10) as f32);
        let mut a = height(seen.x);
        for x in seen.x..seen.right() {
            let b = height(x + 1);
            let (top, bottom) = (a.min(b), a.max(b));
            // a steep line is nearer than it is from above, but its light does not reach further for that
            let steep = (b - a).hypot(1.0).min(3.0);
            a = b;
            let light = (64.0 + 192.0 * fade((x - place.x) as f32 / place.w as f32)) as u32;
            let from = ((top - far * steep) as i32).max(seen.y);
            let to = ((bottom + far * steep) as i32 + 1).min(seen.bottom());
            let scale = SHINE as f32 / far / steep;
            let mut at = ((from - part.y) * part.w + x - part.x) as usize;
            for y in from..to {
                let row = y as f32 + 0.5;
                let away = (top - row).max(row - bottom).max(0.0);
                if let Some(shine) = self.shine.get((away * scale) as usize) {
                    let [b, g, r, _] = pixels[at].to_le_bytes().map(u32::from);
                    let add = |c: u32, with: u32| (c + (((255 - c) * with * light) >> 16)).min(255);
                    pixels[at] = 0xff00_0000 | add(r, shine[0]) << 16 | add(g, shine[1]) << 8 | add(b, shine[2]);
                }
                at += part.w as usize;
            }
        }
    }

    /// The lines in the window, as far as they are in this part.
    fn write(&self, canvas: &mut Canvas, part: Rect) {
        let window = self.part(WINDOW);
        if self.place.h < HEIGHT / 2 || window.intersect(&part).is_empty() {
            return;
        }
        let inner = window.inset(window.h / 9).moved(-part.x, -part.y);
        let row = inner.h / 3;
        for (i, (line, colour)) in self.lines.iter().zip(COLOURS).enumerate() {
            let face = self.skin.fonts.face(row * if i == 0 { 7 } else { 6 } / 10, i == 0);
            let base = face.baseline(inner.y + i as i32 * row, row);
            canvas.clipped(inner, |canvas| face.draw(canvas, inner.x, base, inner.w, line, self.colour(colour)));
        }
    }

    /// Draws what changed since the last time. Without its picture there is nothing.
    pub fn draw(&mut self, canvas: &mut Canvas) {
        self.load();
        if self.scene.is_none() {
            return;
        }
        self.follow();
        if self.shine.is_empty() {
            self.shine = shine(self.tint);
        }
        let stale = std::mem::take(&mut self.stale);
        if stale.all {
            self.parts.clear();
            if self.room != self.place {
                canvas.fill(self.room, 0xff00_0000);
            }
            self.paint(canvas, self.place);
            return;
        }
        if stale.label {
            self.paint(canvas, self.label_place());
        }
        if stale.wave {
            self.paint(canvas, self.part(WAVE));
        }
        if stale.lines {
            self.paint(canvas, self.part(WINDOW));
        }
        if let Some(part) = self.parts.pop() {
            self.paint(canvas, part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::Wanted;
    use crate::testing::skins;

    const DIR: &str = "/pictures";

    /// Until all is there.
    fn settle(table: &mut Turntable, px: &mut [u32], skin: &Skin) {
        for _ in 0..500 {
            draw(table, px);
            read(skin);
            if table.is_coming() {
                std::thread::sleep(Duration::from_millis(10));
            } else if table.scene.is_some() && table.arm.is_some() && !table.turned.is_empty() {
                return;
            }
        }
        panic!("the pictures do not come");
    }

    const W: usize = 1280;
    const H: usize = 720;

    fn read(skin: &Skin) {
        while let Some(Wanted { path, size, tint }) = skin.pictures.next() {
            let colour = if path.ends_with("turntable.jpg") { 0xff20_3040 } else { 0xffe0_c0a0 };
            let image = Image::new(size.0 as usize, size.1 as usize, vec![colour; (size.0 * size.1) as usize]);
            skin.pictures.put(Wanted { path, size, tint }, Some(image));
        }
    }

    fn draw(table: &mut Turntable, px: &mut [u32]) -> Option<Rect> {
        let mut canvas = Canvas::new(px, W, H, W);
        table.draw(&mut canvas);
        canvas.take_damage()
    }

    #[test]
    fn a_step_draws_the_label_only() {
        let Some(skin) = skins().next() else { return };
        let places = [Rect::new(0, 0, 1280, 720), Rect::new(800, 40, 440, 230)];
        for place in places {
            let mut table = Turntable::new(skin.clone(), Path::new(DIR));
            let mut px = vec![0; W * H];
            table.set_place(place);
            table.set_lines(["Title".into(), "Artist".into(), "0:01 / 3:00".into()]);
            settle(&mut table, &mut px, &skin);
            assert_eq!(draw(&mut table, &mut px), None);
            table.set_wave(Some(&[0.5; POINTS]));
            assert_eq!(draw(&mut table, &mut px), Some(table.part(WAVE)));
            for _ in 0..STEPS + 3 {
                table.turn();
                assert_eq!(draw(&mut table, &mut px), Some(table.label_place()));
            }
            for done in [0, 400, 1000, 7000] {
                table.set_done(done);
                for _ in 0..PARTS + 3 {
                    let drawn = draw(&mut table, &mut px);
                    assert!(drawn.is_none_or(|drawn| drawn.union(&place) == place), "{drawn:?}");
                    settle(&mut table, &mut px, &skin);
                }
            }
            table.set_lines(["Another".into(), String::new(), String::new()]);
            draw(&mut table, &mut px);
            let mut fresh = vec![0; W * H];
            table.invalidate();
            assert_eq!(draw(&mut table, &mut fresh), Some(place));
            assert!(px == fresh);
            // the title is on the label where it can be read
            let is_printed = table.printed.as_ref() != table.label.as_ref().map(|(_, label)| label);
            assert_eq!(is_printed, place.w == 1280);
        }
    }

    #[test]
    fn a_cover_that_cannot_be_read_is_none() {
        let Some(skin) = skins().next() else { return };
        let mut table = Turntable::new(skin.clone(), Path::new(DIR));
        let mut px = vec![0; W * H];
        table.set_place(Rect::new(0, 0, 640, 360));
        table.set_cover(Some("/broken.jpg".into()));
        for _ in 0..5 {
            draw(&mut table, &mut px);
            if let Some(wanted) = skin.pictures.next() {
                let is_broken = wanted.path.ends_with("broken.jpg");
                let image = Image::new(4, 4, vec![!0; 16]);
                skin.pictures.put(wanted, (!is_broken).then_some(image));
            }
        }
        assert!(table.label.is_some_and(|(path, _)| path.ends_with("turntable_label.png")));
    }

    #[test]
    fn a_logo_is_whole_on_the_label() {
        let (side, radius) = (200, 98.0);
        let label = Image::new(side, side, vec![0xff00_0000; side * side]);
        for (w, h) in [(300, 60), (300, 150), (60, 200)] {
            // clear at its edges
            let inside = |i: usize| (20..w - 20).contains(&(i % w)) && (20..h - 20).contains(&(i / w));
            let logo = Image::new(w, h, (0..w * h).map(|i| if inside(i) { !0 } else { 0 }).collect());
            assert!(is_logo(&logo));
            let image = with_logo(&label, &logo, radius);
            let lit: Vec<_> = (0..side * side).filter(|&i| image.pixels()[i] == !0).collect();
            let (left, right) =
                (lit.iter().map(|i| i % side).min().unwrap(), lit.iter().map(|i| i % side).max().unwrap());
            let (top, bottom) = (lit[0] / side, lit[lit.len() - 1] / side);
            let wide = (right + 1 - left) as f32 / (bottom + 1 - top) as f32;
            assert!((wide * (h - 40) as f32 / (w - 40) as f32 - 1.0).abs() < 0.1, "{w} {h}: {wide}");
            assert!(
                bottom < 90
                    && lit.iter().all(|i| (i % side).abs_diff(100).pow(2) + (i / side).abs_diff(100).pow(2) < 92 * 92)
            );
        }
        assert!(!is_logo(&Image::new(100, 90, vec![0; 9000])));
    }

    #[test]
    fn a_quarter_is_as_good_as_a_turn() {
        let label = Image::new(40, 40, (0..1600).map(|i| 0xff00_0000 | (i * 7919) as u32 & 0xff_ffff).collect());
        for step in [0, 5, KEPT - 1] {
            let of = |step| label_at(&label, step, (2.0, 19.0));
            for count in 0..4 {
                let (a, b) = (of(step + count * KEPT), quarters(&of(step), count));
                let far = a.pixels().iter().zip(b.pixels()).flat_map(|(a, b)| {
                    let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
                    (0..4).map(move |i| a[i].abs_diff(b[i]))
                });
                assert!(far.max() <= Some(6), "{step} {count}");
            }
        }
    }

    #[test]
    fn a_turn_by_a_quarter() {
        let image = Image::new(2, 2, vec![0xff00_0001, 0xff00_0002, 0xff00_0003, 0xff00_0004]);
        let to = |degrees| turned(&image, (2, 2), (1.0, 1.0), (1.0, 1.0), degrees);
        assert_eq!(to(0.0), image);
        assert_eq!(to(90.0).pixels().iter().map(|c| c & 0xff).collect::<Vec<_>>(), [2, 4, 1, 3]);
    }
}
