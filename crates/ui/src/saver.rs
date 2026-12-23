//! What moves on the screen while nobody looks, so that nothing burns in: the time, at another place each time.

use crate::{Action, Canvas, Reply, Screen, Skin};
use std::rc::Rc;

pub struct SaverScreen {
    skin: Rc<Skin>,
    size: (i32, i32),
    time: String,
    text: String,
    /// The place in thousandths of what is free.
    at: (i32, i32),
    colour: u32,
    stale: bool,
}

impl SaverScreen {
    pub fn new(skin: Rc<Skin>, size: (i32, i32)) -> Self {
        Self { skin, size, time: String::new(), text: String::new(), at: (500, 500), colour: !0, stale: true }
    }

    /// The time, and a line below it that may be empty.
    pub fn set(&mut self, time: String, text: String) {
        self.stale |= (&self.time, &self.text) != (&time, &text);
        (self.time, self.text) = (time, text);
    }

    /// To another place, given by two numbers of any size, and in another colour.
    pub fn go(&mut self, place: (u32, u32), colour: u32) {
        self.at = ((place.0 % 1000) as i32, (place.1 % 1000) as i32);
        self.colour = colour | 0xff00_0000;
        self.stale = true;
    }
}

impl Screen for SaverScreen {
    /// Whoever shows it takes it away with the first key.
    fn on_action(&mut self, _: Action) -> Reply {
        Reply::Close
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        canvas.fill(canvas.bounds(), 0xff00_0000);
        let (w, h) = self.size;
        let (large, small) = (self.skin.fonts.face(h / 7, true), self.skin.fonts.face(h / 28, false));
        let text_w = small.width(&self.text).min(w * 2 / 3);
        let width = large.width(&self.time).max(text_w);
        let height = large.height() + if self.text.is_empty() { 0 } else { small.height() };
        let x = (w - width).max(0) * self.at.0 / 1000;
        let y = (h - height).max(0) * self.at.1 / 1000;
        let time_x = x + (width - large.width(&self.time)) / 2;
        large.draw(canvas, time_x, large.baseline(y, large.height()), width, &self.time, self.colour);
        let base = small.baseline(y + large.height(), small.height());
        small.draw(canvas, x + (width - text_w) / 2, base, text_w, &self.text, self.colour);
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
        screen.set("20:15".into(), "What is on ".repeat(40));
        for place in [(0, 0), (999, 999), (u32::MAX, 7)] {
            screen.go(place, 0xff_00_00);
            assert!(stage.draw(&mut screen).is_some());
            stage.assert_fresh(&mut screen);
        }
        screen.set("20:15".into(), "What is on ".repeat(40));
        assert_eq!(stage.draw(&mut screen), None);
        screen.set("20:16".into(), String::new());
        assert!(stage.draw(&mut screen).is_some());
    }
}
