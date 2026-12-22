//! Windows whose contents come from elsewhere: texts and pictures at given places, or how far some work is.

use crate::bar::Bar;
use crate::window::{Metrics, Scale, Window};
use crate::{Action, Canvas, Face, Image, Rect, Reply, Screen, Skin};
use std::rc::Rc;

/// Something in a panel.
pub enum Part {
    Text(String),
    /// Scaled to its place.
    Picture(Image),
}

pub struct PanelScreen {
    skin: Rc<Skin>,
    window: Window,
    face: Rc<Face>,
    parts: Vec<(Rect, Part)>,
    stale: bool,
}

impl PanelScreen {
    /// `place` is that of the whole window, those of the parts are inside of it, below its head.
    pub fn new(
        skin: Rc<Skin>,
        (width, height): (i32, i32),
        title: impl Into<String>,
        icon: &str,
        place: Rect,
        parts: Vec<(Rect, Part)>,
    ) -> Self {
        let s = Scale(height);
        let title = title.into();
        let head = if title.is_empty() { 0 } else { Window::head_height(&skin, s) };
        let place = place.intersect(&Rect::new(0, 0, width, height));
        let window = Window::new(&skin, s, title, icon, (place.w, (place.h - head).max(0)), place.w);
        let window = window.at(place.x, place.y);
        let face = skin.fonts.face(s.px(20), false);
        let b = window.body;
        // clear of the round corners
        let inside = |r: Rect| r.moved(b.x, b.y).intersect(&Rect { h: b.h - window.m.radius, ..b });
        let scaled = |(r, part): (Rect, Part)| {
            let r = inside(r);
            let part = match part {
                Part::Picture(image) if !r.is_empty() => Part::Picture(image.scaled(r.w as usize, r.h as usize)),
                part => part,
            };
            (r, part)
        };
        let parts = parts.into_iter().map(scaled).filter(|(r, _)| !r.is_empty()).collect();
        Self { skin, window, face, parts, stale: true }
    }

    pub fn title(&self) -> &str {
        self.window.title()
    }

    /// All its texts.
    pub fn text(&self) -> String {
        let text = |(_, part): &(Rect, Part)| match part {
            Part::Text(text) => Some(text.clone()),
            Part::Picture(_) => None,
        };
        self.parts.iter().filter_map(text).collect::<Vec<_>>().join("\n")
    }
}

impl Screen for PanelScreen {
    fn on_action(&mut self, _: Action) -> Reply {
        Reply::Ignored
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let t = &self.skin.theme;
        self.window.draw(canvas, t);
        for (r, part) in &self.parts {
            match part {
                Part::Picture(image) => canvas.blit(image, r.x, r.y),
                Part::Text(text) => {
                    let h = self.face.height();
                    let lines = self.face.wrap(text, r.w);
                    for (line, y) in lines.iter().zip((r.y..).step_by(h.max(1) as usize)).take((r.h / h) as usize) {
                        self.face.draw(canvas, r.x, self.face.baseline(y, h), r.w, line, t.content_text);
                    }
                }
            }
        }
    }

    fn invalidate(&mut self) {
        self.stale = true;
    }
}

pub struct ProgressScreen {
    skin: Rc<Skin>,
    window: Window,
    face: Rc<Face>,
    line: Rect,
    bar_place: Rect,
    bar: Option<Bar>,
    text: String,
    /// In thousandths.
    done: u16,
    /// All of it, or only what changes.
    stale: (bool, bool),
}

impl ProgressScreen {
    pub fn new(
        skin: Rc<Skin>,
        (width, height): (i32, i32),
        title: impl Into<String>,
        text: impl Into<String>,
        done: u16,
    ) -> Self {
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let face = skin.fonts.face(s.px(20), false);
        let edge = m.gap.max(m.radius);
        let bar_h = s.px(20);
        let body = (width / 2, face.height() + bar_h + 3 * edge);
        let window = Window::new(&skin, s, title.into(), "information", body, width - m.shadow);
        let outer = window.outer();
        let window = window.at((width - outer.w) / 2, (height - outer.h) / 2);
        let b = window.body;
        let line = Rect::new(b.x + edge, b.y + edge, b.w - 2 * edge, face.height());
        let bar_place = Rect::new(line.x, line.bottom() + edge, line.w, bar_h);
        let bar = Bar::new(&skin.theme, skin.theme.bar, bar_place.w, bar_place.h);
        Self { skin, window, face, line, bar_place, bar, text: text.into(), done, stale: (true, true) }
    }

    /// Whether it has to be drawn again.
    pub fn set(&mut self, text: String, done: u16) -> bool {
        let changed = (&text, done) != (&self.text, self.done);
        (self.text, self.done) = (text, done);
        self.stale.1 |= changed;
        changed
    }

    pub fn title(&self) -> &str {
        self.window.title()
    }

    pub fn text(&self) -> String {
        format!("{} ({}%)", self.text, self.done / 10)
    }
}

impl Screen for ProgressScreen {
    fn on_action(&mut self, _: Action) -> Reply {
        Reply::Ignored
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let (all, changes) = std::mem::take(&mut self.stale);
        let t = &self.skin.theme;
        if all {
            self.window.draw(canvas, t);
        }
        if all || changes {
            let r = self.line;
            canvas.fill(r, t.content[0]);
            self.face.draw(canvas, r.x, self.face.baseline(r.y, r.h), r.w, &self.text, t.content_text);
            canvas.fill(self.bar_place, t.content[0]);
            if let Some(bar) = &self.bar {
                bar.draw(canvas, self.bar_place.x, self.bar_place.y, self.done.min(1000));
            }
        }
    }

    fn invalidate(&mut self) {
        self.stale = (true, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    #[test]
    fn a_panel_stays_in_its_place() {
        for skin in skins() {
            let parts = vec![
                (Rect::new(10, 10, 100, 100), Part::Picture(Image::new(1, 1, vec![0xffff_ffff]))),
                (Rect::new(120, 10, 900, 900), Part::Text("Scan this code. ".repeat(100))),
            ];
            let place = Rect::new(280, 100, 720, 520);
            let mut panel = PanelScreen::new(skin.clone(), (1280, 720), "Title", "information", place, parts);
            let mut stage = Stage::new();
            let drawn = stage.draw(&mut panel).unwrap();
            let shadow = Metrics::new(Scale(720), &skin.theme).shadow;
            assert_eq!(drawn, Rect { w: place.w + shadow, h: place.h + shadow, ..place });
            assert!(stage.draw(&mut panel).is_none());
            assert!(panel.text().starts_with("Scan"));
        }
    }

    #[test]
    fn progress_leaves_nothing_behind() {
        for skin in skins() {
            let mut screen = ProgressScreen::new(skin, (1280, 720), "Loads", "the first of many files", 900);
            let mut stage = Stage::new();
            stage.draw(&mut screen).unwrap();
            assert!(!screen.set("the first of many files".into(), 900));
            assert!(screen.set("two".into(), 100));
            stage.draw(&mut screen).unwrap();
            stage.assert_fresh(&mut screen);
            assert_eq!(screen.text(), "two (10%)");
        }
    }
}
