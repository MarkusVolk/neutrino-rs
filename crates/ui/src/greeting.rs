//! What the picture for the start does: a light runs along the orbits until there is something to see behind the
//! picture, at least once, and the picture fades away.

use crate::orbits::Orbits;
use crate::{Canvas, Image};
use std::time::Duration;

const RUNS: Duration = Duration::from_millis(1_700);
const FADES: Duration = Duration::from_millis(250);
pub const FRAME: Duration = Duration::from_millis(20);

pub struct Greeting {
    orbits: Orbits,
    /// When it began to fade.
    fades: Option<Duration>,
}

impl Greeting {
    /// The picture is to fill the screen.
    pub fn new(scene: Image) -> Self {
        Self { orbits: Orbits::new(scene), fades: None }
    }

    /// Draws the moment, and says how much there is to be seen of it, in percent: nothing when it is over. It leaves
    /// when it `may`, but not before the light is through.
    pub fn draw(&mut self, canvas: &mut Canvas, since: Duration, may: bool) -> u8 {
        self.orbits.draw(canvas, (since.as_secs_f32() / RUNS.as_secs_f32()).fract());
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
        let mut greeting = Greeting::new(Image::new(W, H, vec![ground; W * H]));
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
}
