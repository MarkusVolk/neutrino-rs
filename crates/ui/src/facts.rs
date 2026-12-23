//! A table of facts: names and values, numbers with a bar, a curve, and text. It is only read.

use crate::bar::Bar;
use crate::canvas::Paint;
use crate::frame::Frame;
use crate::window::{Scale, draw_scrollbar};
use crate::{Action, Canvas, Face, Profile, Rect, Reply, Screen, Skin, Theme};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// Above what follows, with the names of the columns.
    Heading(String, Vec<String>),
    Line(String, String),
    /// Numbers in columns, and how much is used in thousandths. The mark is an icon behind the name.
    Share {
        name: String,
        cells: Vec<String>,
        used: u16,
        mark: Option<&'static str>,
    },
    /// Thousandths, the newest at the end.
    Curve(String, Vec<u16>),
    Text(String),
    /// A number in words and in thousandths, of which much is good.
    Level(String, String, u16),
    Gap,
}

/// So many lines a curve is high.
const CURVE: usize = 3;
/// In hundredths of the width: where the values begin, where the first column ends, and how wide each is.
const VALUES: i32 = 22;
const COLUMNS: i32 = 44;
const COLUMN: i32 = 12;
/// Where the bar of a level begins.
const LEVEL: i32 = 34;

/// What one line on the screen shows.
enum Line {
    /// The fact with this number, and which part of it.
    Of(usize, usize),
    Text(String),
}

pub struct FactsScreen {
    frame: Frame,
    bold: Rc<Face>,
    face: Rc<Face>,
    bar: Option<Bar>,
    level: Option<Bar>,
    title: String,
    facts: Vec<Fact>,
    lines: Vec<Line>,
    top: usize,
    page: usize,
    line_height: i32,
    stale: bool,
}

impl FactsScreen {
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32), title: String) -> Self {
        let s = Scale(size.1);
        let (bold, face) = (skin.fonts.face(s.px(17), true), skin.fonts.face(s.px(17), false));
        let line_height = bold.height().max(face.height());
        let mut frame = Frame::new(skin.clone(), profile, size, line_height, 0);
        frame.set_title(title.clone());
        // half a line stays free at the top and at the bottom
        let page = (frame.body.h / line_height - 1).max(1) as usize;
        // much is bad here
        let theme = Theme { bar_inverted: !skin.theme.bar_inverted, ..skin.theme.clone() };
        let columns = frame.body.w * (COLUMNS + 3 * COLUMN) / 100;
        let width = frame.body.w - columns - 3 * frame.m.gap - frame.m.scrollbar;
        let bar = Bar::new(&theme, theme.bar, width.max(1), face.digit_height().max(1));
        let width = frame.body.w * (100 - LEVEL) / 100 - 2 * frame.m.gap - frame.m.scrollbar;
        let level = Bar::new(&skin.theme, skin.theme.bar, width.max(1), face.digit_height().max(1));
        let (facts, lines) = (Vec::new(), Vec::new());
        Self { frame, bold, face, bar, level, title, facts, lines, top: 0, page, line_height, stale: true }
    }

    /// The place in the text stays, as far as there is so much.
    pub fn set(&mut self, facts: Vec<Fact>) {
        if facts == self.facts {
            return;
        }
        let width = self.frame.body.w - 2 * self.frame.m.gap - self.frame.m.scrollbar;
        self.lines.clear();
        for (at, fact) in facts.iter().enumerate() {
            match fact {
                Fact::Text(text) => self.lines.extend(self.face.wrap(text, width).into_iter().map(Line::Text)),
                Fact::Curve(..) => self.lines.extend((0..CURVE).map(|part| Line::Of(at, part))),
                _ => self.lines.push(Line::Of(at, 0)),
            }
        }
        self.facts = facts;
        self.top = self.top.min(self.lines.len().saturating_sub(1)) / self.page * self.page;
        self.stale = true;
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: String) {
        self.frame.set_title(title.clone());
        self.title = title;
    }

    pub fn set_clock(&mut self, clock: impl Into<String>) {
        self.frame.set_clock(clock.into());
    }

    /// All of it in words.
    pub fn text(&self) -> String {
        let line = |fact: &Fact| match fact {
            Fact::Heading(name, columns) => format!("{name}: {}", columns.join(", ")),
            Fact::Line(name, value) | Fact::Level(name, value, _) => format!("{name}: {value}"),
            Fact::Share { name, cells, .. } => format!("{name}: {}", cells.join(", ")),
            Fact::Text(text) => text.clone(),
            Fact::Curve(..) | Fact::Gap => String::new(),
        };
        let lines = self.facts.iter().map(line).filter(|line| !line.is_empty());
        lines.map(|line| line.trim_end_matches([':', ' ']).to_owned()).collect::<Vec<_>>().join("\n")
    }

    fn scroll(&mut self, to: usize) -> Reply {
        if to != self.top && to < self.lines.len() {
            self.top = to;
            self.stale = true;
        }
        Reply::Handled
    }

    fn draw_body(&self, canvas: &mut Canvas) {
        let (skin, m, r) = (&self.frame.skin, &self.frame.m, self.frame.body);
        canvas.fill(r, skin.theme.content[0]);
        for (i, line) in self.lines.iter().skip(self.top).take(self.page).enumerate() {
            let y = r.y + self.line_height / 2 + i as i32 * self.line_height;
            let place = Rect::new(r.x + m.gap, y, r.w - 2 * m.gap - m.scrollbar, self.line_height);
            match line {
                Line::Text(text) => self.write(canvas, place, text, skin.theme.content_text),
                Line::Of(at, part) => self.draw_fact(canvas, place, &self.facts[*at], *part),
            }
        }
        let scrollbar = Rect::new(r.right() - m.scrollbar, r.y, m.scrollbar, r.h);
        draw_scrollbar(canvas, skin, m, scrollbar, self.lines.len().div_ceil(self.page), self.top / self.page);
    }

    fn write(&self, canvas: &mut Canvas, r: Rect, text: &str, color: u32) {
        self.face.draw(canvas, r.x, self.face.baseline(r.y, r.h), r.w, text, color);
    }

    fn draw_fact(&self, canvas: &mut Canvas, r: Rect, fact: &Fact, part: usize) {
        let (t, m) = (&self.frame.skin.theme, &self.frame.m);
        let all = self.frame.body.w;
        let values = all * VALUES / 100;
        match fact {
            Fact::Heading(name, columns) => {
                let room = if columns.is_empty() { r.w } else { values };
                self.bold.draw(canvas, r.x, self.bold.baseline(r.y, r.h), room, name, t.inactive_text);
                self.draw_cells(canvas, r, columns, t.inactive_text);
            }
            Fact::Line(name, value) => {
                self.write(canvas, Rect { w: values - m.gap, ..r }, name, t.inactive_text);
                self.write(canvas, Rect::new(r.x + values, r.y, r.w - values, r.h), value, t.content_text);
            }
            Fact::Level(name, value, level) => {
                self.write(canvas, Rect { w: values - m.gap, ..r }, name, t.inactive_text);
                let from = all * LEVEL / 100;
                let place = Rect::new(r.x + values, r.y, from - values - m.gap, r.h);
                self.write(canvas, place, value, t.content_text);
                if let Some(bar) = &self.level {
                    bar.draw(canvas, r.x + from, r.y + (r.h - bar.height()) / 2, (*level).min(1000));
                }
            }
            Fact::Share { name, cells, used, mark } => {
                let icon = mark.and_then(|mark| self.frame.skin.icons.get(mark, r.h * 3 / 4));
                let room = all * (COLUMNS - COLUMN) / 100 - icon.as_ref().map_or(0, |icon| icon.width() + m.gap);
                self.write(canvas, Rect { w: room, ..r }, name, t.content_text);
                if let Some(icon) = icon {
                    let x = r.x + self.face.width(name).min(room) + m.gap;
                    canvas.blit(&icon, x, r.y + (r.h - icon.height()) / 2);
                }
                self.draw_cells(canvas, r, cells, t.content_text);
                if let Some(bar) = &self.bar {
                    bar.draw(canvas, r.right() - bar.width(), r.y + (r.h - bar.height()) / 2, (*used).min(1000));
                }
            }
            Fact::Curve(name, points) => {
                if part == 0 {
                    self.write(canvas, Rect { w: values - m.gap, ..r }, name, t.inactive_text);
                }
                self.draw_curve(canvas, r, points, part);
            }
            Fact::Text(_) | Fact::Gap => {}
        }
    }

    fn draw_cells(&self, canvas: &mut Canvas, r: Rect, cells: &[String], color: u32) {
        let all = self.frame.body.w;
        for (at, cell) in cells.iter().enumerate() {
            let end = r.x + all * (COLUMNS + at as i32 * COLUMN) / 100;
            let width = self.face.width(cell).min(all * COLUMN / 100);
            self.write(canvas, Rect::new(end - width, r.y, width, r.h), cell, color);
        }
    }

    /// One of the lines the curve is high; the first is the uppermost.
    fn draw_curve(&self, canvas: &mut Canvas, r: Rect, points: &[u16], part: usize) {
        let t = &self.frame.skin.theme;
        let left = self.frame.body.w * VALUES / 100;
        let place = Rect::new(r.x + left, r.y, r.w - left, r.h);
        canvas.fill(place, t.content[1]);
        let count = points.len().max(1) as i32;
        let (whole, below) = (CURVE as i32 * r.h, (CURVE - 1 - part) as i32 * r.h);
        for (at, point) in points.iter().enumerate() {
            let x = |at: i32| place.x + place.w * at / count;
            let (from, to) = (x(at as i32), x(at as i32 + 1));
            let high = (whole * i32::from((*point).min(1000)) / 1000 - below).clamp(0, r.h);
            if high > 0 {
                canvas.fill(Rect::new(from, place.bottom() - high, to - from, high), Paint::from(t.bar_active));
            }
        }
    }
}

impl Screen for FactsScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Up => self.scroll(self.top.saturating_sub(self.page)),
            Action::Down => self.scroll(self.top + self.page),
            Action::Confirm | Action::Info => Reply::Close,
            _ => self.frame.on_action(&action),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        self.frame.draw(canvas);
        if std::mem::take(&mut self.stale) {
            self.draw_body(canvas);
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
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

    fn facts(used: u16) -> Vec<Fact> {
        let share = Fact::Share {
            name: "/media/record".into(),
            cells: ["468 GiB", "220 GiB", "248 GiB", "47 %"].map(String::from).to_vec(),
            used,
            mark: Some("record"),
        };
        vec![
            Fact::Line("Model".into(), "A box".into()),
            Fact::Curve("Load".into(), vec![0, 500, 1000, 5000, used]),
            Fact::Level("Signal".into(), "11.5 dB".into(), used),
            Fact::Heading("Memory".into(), vec!["Total".into(), "Used".into()]),
            share,
            Fact::Text("One line\n".repeat(80)),
        ]
    }

    #[test]
    fn changes_draw_the_same_as_everything() {
        for skin in skins() {
            let mut screen = FactsScreen::new(skin, Rc::new(Profile::default()), (1280, 720), "Box".into());
            let mut stage = Stage::new();
            stage.draw(&mut screen);
            screen.set(facts(100));
            assert!(stage.draw(&mut screen).is_some());
            screen.set(facts(100));
            assert!(stage.draw(&mut screen).is_none());
            screen.set(facts(900));
            screen.set_clock("20:15");
            screen.set_title("Another".into());
            stage.draw(&mut screen);
            stage.assert_fresh(&mut screen);
            assert_eq!(screen.on_action(Action::Down), Reply::Handled);
            stage.draw(&mut screen);
            stage.assert_fresh(&mut screen);
        }
    }

    #[test]
    fn the_place_stays_with_new_numbers() {
        let Some(skin) = skins().next() else { return };
        let mut screen = FactsScreen::new(skin, Rc::new(Profile::default()), (1280, 720), "Box".into());
        assert_eq!(screen.on_action(Action::Down), Reply::Handled);
        assert_eq!(screen.top, 0);
        screen.set(facts(1));
        for _ in 0..50 {
            screen.on_action(Action::Down);
        }
        let end = screen.top;
        assert!(end > 0 && end < screen.lines.len() && end + screen.page >= screen.lines.len());
        screen.set(facts(2));
        assert_eq!(screen.top, end);
        screen.set(vec![Fact::Line("Model".into(), "A box".into())]);
        assert_eq!((screen.top, screen.text().as_str()), (0, "Model: A box"));
        assert_eq!(screen.on_action(Action::Confirm), Reply::Close);
    }
}
