//! What the tests of the screens share.

use crate::{Canvas, Icons, Rect, Screen, Skin, Theme, text::tests::fonts};
use std::rc::Rc;

/// Square and round corners; none where the font is missing.
pub(crate) fn skins() -> impl Iterator<Item = Rc<Skin>> {
    ["", "rounded_corners=1\nmenu_Head_gradient=1"].into_iter().filter_map(|theme| {
        Some(Rc::new(Skin {
            theme: Theme::parse(theme).into(),
            fonts: fonts()?,
            icons: Icons::default(),
            pictures: Default::default(),
            style: Default::default(),
            colon_off: Default::default(),
        }))
    })
}

const W: usize = 1280;
const H: usize = 720;

pub(crate) struct Stage(Vec<u32>);

impl Stage {
    pub fn new() -> Self {
        Self(vec![0; W * H])
    }

    pub fn draw(&mut self, screen: &mut dyn Screen) -> Option<Rect> {
        let mut canvas = Canvas::new(&mut self.0, W, H, W);
        screen.draw(&mut canvas);
        canvas.take_damage()
    }

    /// Drawing the changes gave the same picture as drawing everything.
    pub fn assert_fresh(&self, screen: &mut dyn Screen) {
        let mut fresh = Self::new();
        screen.invalidate();
        fresh.draw(screen);
        let wrong = (0..W * H).find(|i| self.0[*i] != fresh.0[*i]);
        assert_eq!(wrong.map(|i| (i % W, i / W)), None, "differs from a full drawing");
    }
}
