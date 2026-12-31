//! The picture while the box writes its own update: a bar shows how far it is, and now and then a light runs along the
//! orbits behind it.

use crate::orbits::{EVERY, Orbits, RUNS};
use crate::{Canvas, Image, Rect, Tint};
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(20);

// before the theme
const GROUND: u32 = 0xff06_1006;
const BORDER: u32 = 0xff0f_7a24;
const FILL: u32 = 0xffff_ae00;

pub struct Updating {
    orbits: Orbits,
    /// Of the border, the ground and what is done.
    colours: [u32; 3],
    percent: i32,
    /// A light was drawn that has to go.
    is_lit: bool,
    is_begun: bool,
}

/// The bar with its border, and the thickness of a line of that.
fn place(canvas: &Canvas) -> (Rect, i32) {
    let (w, h) = (canvas.width() as i32, canvas.height() as i32);
    (Rect::new(w / 5, h * 5 / 6, w * 3 / 5, h / 24), h / 270 + 1)
}

fn grown(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by, r.h + 2 * by)
}

impl Updating {
    /// The picture is to fill the canvas, and has these colours already.
    pub fn new(scene: Image, tint: Option<Tint>) -> Self {
        let colours = [BORDER, GROUND, FILL].map(|own| tint.map_or(own, |tint| tint.colour(own)));
        Self { orbits: Orbits::new(scene, tint), colours, percent: 0, is_lit: false, is_begun: false }
    }

    fn bar(&self, canvas: &mut Canvas) {
        let (bar, line) = place(canvas);
        let [border, ground, fill] = self.colours;
        canvas.fill(grown(bar, 2 * line), border);
        canvas.fill(grown(bar, line), ground);
        canvas.fill(Rect::new(bar.x, bar.y, bar.w * self.percent / 100, bar.h), fill);
    }

    pub fn set(&mut self, canvas: &mut Canvas, percent: i32) {
        self.percent = percent.clamp(0, 100);
        // before the first moment there is no picture for it
        if self.is_begun {
            self.bar(canvas);
        }
    }

    /// Draws the moment, and says how long nothing changes by itself. The canvas has to keep what is drawn, and its
    /// damage has to be taken before.
    pub fn draw(&mut self, canvas: &mut Canvas, since: Duration) -> Duration {
        let into = Duration::from_nanos((since.as_nanos() % EVERY.as_nanos()) as u64);
        let is_lit = into < RUNS;
        if is_lit || self.is_lit || !self.is_begun {
            self.is_begun = true;
            self.orbits.draw(canvas, (into.as_secs_f32() / RUNS.as_secs_f32()).min(1.0));
            if let Some(changed) = canvas.take_damage() {
                canvas.clipped(changed, |canvas| self.bar(canvas));
                canvas.note(changed);
            }
        }
        self.is_lit = is_lit;
        if is_lit { FRAME } else { EVERY - into }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 640;
    const H: usize = 360;
    const SCENE: u32 = 0xff10_4010;

    #[test]
    fn the_light_comes_and_goes_behind_the_bar() {
        let mut updating = Updating::new(Image::new(W, H, vec![SCENE; W * H]), None);
        let mut px = vec![0; W * H];
        let mut at = |ms: u64, percent: Option<i32>| {
            let mut canvas = Canvas::new(&mut px, W, H, W);
            if let Some(percent) = percent {
                updating.set(&mut canvas, percent);
            }
            canvas.take_damage();
            let rest = updating.draw(&mut canvas, Duration::from_millis(ms));
            (rest, px.clone())
        };
        let differ = |a: &[u32], b: &[u32]| a.iter().zip(b).filter(|(a, b)| a != b).count();
        let (_, first) = at(0, Some(50));
        assert!(first.contains(&FILL) && first.contains(&BORDER));
        assert_eq!(at(800, None).0, FRAME);
        // through, and all of it is gone
        let (rest, still) = at(1_800, None);
        assert_eq!(rest, Duration::from_millis(8_200));
        assert_eq!(differ(&at(9_000, None).1, &still), 0);
        // the bar stays whole while the light passes
        let is_bar = |i: &usize| [BORDER, GROUND, FILL].contains(&still[*i]);
        let bar: Vec<usize> = (0..W * H).filter(is_bar).collect();
        let mut lit = 0;
        for ms in (10_000..11_700).step_by(20) {
            let (rest, now) = at(ms, None);
            assert_eq!(rest, FRAME);
            assert!(bar.iter().all(|i| now[*i] == still[*i]), "{ms}");
            lit = lit.max(differ(&now, &still));
        }
        assert!(lit > 100);
        assert_eq!(differ(&at(11_720, None).1, &still), 0);
        let (_, more) = at(11_800, Some(60));
        assert!(differ(&more, &still) > 0);
    }
}
