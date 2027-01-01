//! What the picture for the start does: a light runs along the orbits until there is something to see behind the
//! picture, at least once, and the picture fades away. It begins as the boot loader has shown it, and takes the colours
//! of the theme.

use crate::orbits::{Orbits, RUNS, ease};
use crate::{Canvas, Image, Rect, Tint};
use std::time::Duration;

const FADES: Duration = Duration::from_millis(250);
const TURNS: Duration = Duration::from_millis(1_200);
pub const FRAME: Duration = Duration::from_millis(20);

pub struct Greeting {
    orbits: Orbits,
    /// The picture as the boot loader has shown it until it has those of the theme, and what of it is not black.
    before: Option<(Image, Rect)>,
    /// When it began to fade.
    fades: Option<Duration>,
}

impl Greeting {
    /// The picture is to fill the screen. The boot loader has shown it in the colours of `shown`.
    pub fn new(scene: Image, shown: Option<Tint>, tint: Option<Tint>) -> Self {
        let coloured = |tint: Option<Tint>| tint.map(|tint| tint.image(&scene));
        let before = (shown != tint).then(|| {
            let before = coloured(shown).unwrap_or_else(|| scene.clone());
            let seen = before.seen(0).union(&scene.seen(0));
            (before, seen)
        });
        let scene = coloured(tint).unwrap_or(scene);
        Self { orbits: Orbits::new(scene, tint), before, fades: None }
    }

    /// Draws the moment, and says how much there is to be seen of it, in percent: nothing when it is over. It leaves
    /// when it `may`, but not before the light is through.
    pub fn draw(&mut self, canvas: &mut Canvas, since: Duration, may: bool) -> u8 {
        let at = (since.as_secs_f32() / RUNS.as_secs_f32()).fract();
        match &self.before {
            Some((before, seen)) => {
                let share = (256.0 * ease(since.as_secs_f32() / TURNS.as_secs_f32())) as u32;
                self.orbits.draw_from(canvas, at, before, *seen, share);
                if share == 256 {
                    self.before = None;
                }
            }
            None => self.orbits.draw(canvas, at),
        }
        if since < RUNS || !may && self.fades.is_none() {
            return 100;
        }
        let begun = *self.fades.get_or_insert(since);
        let gone = (since - begun).as_secs_f32() / FADES.as_secs_f32();
        (100.0 * (1.0 - gone.min(1.0))) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 640;
    const H: usize = 360;

    #[test]
    fn it_waits_and_leaves() {
        let ground = 0xff10_4010;
        let mut greeting = Greeting::new(Image::new(W, H, vec![ground; W * H]), None, None);
        let mut px = vec![0; W * H];
        let mut frame = |ms: u64, may: bool| {
            let left = greeting.draw(&mut Canvas::new(&mut px, W, H, W), Duration::from_millis(ms), may);
            (left, px.clone())
        };
        let is_lit = |px: &[u32]| px.iter().any(|c| c & 0xff_ffff != ground & 0xff_ffff);
        let is_whole = |px: &[u32]| px.iter().all(|c| c >> 24 == 0xff);
        // the first round is not cut short, and there are more while it waits
        for (ms, may) in [(800, true), (2500, false), (4200, false)] {
            let (left, px) = frame(ms, may);
            assert!(left == 100 && is_lit(&px) && is_whole(&px), "{ms}");
        }
        assert_eq!(frame(4300, true).0, 100);
        let (left, half) = frame(4425, true);
        assert!((45..=55).contains(&left) && is_lit(&half) && is_whole(&half));
        assert_eq!(frame(4550, true).0, 0);
    }

    #[test]
    fn it_takes_the_colours_softly() {
        let ground = 0xff00_8000;
        let theme = crate::theme::Theme::parse("menu_Head_red=0\nmenu_Head_green=0\nmenu_Head_blue=50");
        let tint = Tint::of(&theme).unwrap();
        let scene = Image::new(W, H, vec![ground; W * H]);
        assert!(Greeting::new(scene.clone(), Some(tint), Some(tint)).before.is_none());
        let back = Greeting::new(scene.clone(), Some(tint), None).before.unwrap().0;
        assert_eq!(back.pixels()[0], tint.colour(ground));
        let mut greeting = Greeting::new(scene, None, Some(tint));
        let mut px = vec![0; W * H];
        // the corner, where no light comes
        let mut corner = |ms: u64| {
            greeting.draw(&mut Canvas::new(&mut px, W, H, W), Duration::from_millis(ms), false);
            assert!(px.iter().all(|c| c >> 24 == 0xff));
            px[0]
        };
        assert_eq!(corner(0), ground);
        let green = [300, 600, 900].map(|ms| corner(ms) >> 8 & 0xff);
        assert!(0x80 > green[0] && green.is_sorted_by(|a, b| a > b), "{green:?}");
        assert_eq!((corner(1250), corner(1700)), (tint.colour(ground), tint.colour(ground)));
    }
}
