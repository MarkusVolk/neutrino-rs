//! The box at the bottom of the picture that says what is on.

use crate::bar::Bar;
use crate::canvas::Paint;
use crate::window::{Metrics, Scale};
use crate::{Action, Canvas, Corners, Face, Rect, Reply, Screen, Skin};
use std::rc::Rc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Programme {
    /// Time of day.
    pub start: String,
    pub title: String,
    /// How long it has run and still will, or its length.
    pub time: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfoData {
    /// Empty for what has none.
    pub number: String,
    /// It is not the channel that is on.
    pub other: bool,
    pub name: String,
    /// The satellite or provider.
    pub source: String,
    pub clock: String,
    pub current: Option<Programme>,
    pub next: Option<Programme>,
    /// In the place of the current programme.
    pub message: String,
    /// How much of the current programme is over, in thousandths.
    pub progress: Option<u16>,
    /// Names of icons, from the right.
    pub symbols: Vec<&'static str>,
}

/// Where the progress bar is, as numbered in the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarPlace {
    /// Above the head, at the right.
    Above,
    #[default]
    BelowName,
    BelowNameThin,
    BetweenProgrammes,
}

impl BarPlace {
    pub fn from_number(n: i32) -> Self {
        match n {
            0 => Self::Above,
            2 => Self::BelowNameThin,
            3 => Self::BetweenProgrammes,
            _ => Self::BelowName,
        }
    }
}

struct Faces {
    number: Rc<Face>,
    name: Rc<Face>,
    info: Rc<Face>,
    source: Rc<Face>,
}

struct Layout {
    /// All that is ever drawn on.
    outer: Rect,
    number: Rect,
    head: Rect,
    body: Rect,
    foot: Rect,
    bar: Rect,
    /// The upper edges of the two programmes.
    lines: [i32; 2],
    /// Left edges of the times and the titles.
    columns: [i32; 2],
    m: Metrics,
}

pub struct InfoBar {
    skin: Rc<Skin>,
    faces: Faces,
    layout: Layout,
    bar: Option<Bar>,
    data: InfoData,
    stale: bool,
}

impl InfoBar {
    pub fn new(skin: Rc<Skin>, (width, height): (i32, i32), place: BarPlace, data: InfoData) -> Self {
        let s = Scale(height);
        let face = |size, bold| skin.fonts.face(s.px(size), bold);
        let faces =
            Faces { number: face(50, true), name: face(30, true), info: face(20, false), source: face(14, false) };
        let layout = Layout::new(&faces, s, (width, height), place, Metrics::new(s, &skin.theme));
        let bar = Bar::new(&skin.theme, skin.theme.bar, layout.bar.w, layout.bar.h);
        Self { skin, faces, layout, bar, data, stale: true }
    }

    /// Whether it has to be drawn again.
    pub fn set(&mut self, data: InfoData) -> bool {
        let changed = data != self.data;
        self.stale |= changed;
        self.data = data;
        changed
    }

    pub fn data(&self) -> &InfoData {
        &self.data
    }

    fn draw_ground(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        let (shadow, radius) = (l.m.shadow, l.m.radius);
        let below = l.head.union(&l.foot);
        let below = Rect::new(l.body.x, below.y, l.body.w, below.h);
        for r in [l.number, l.head, below] {
            canvas.fill_round(r.moved(shadow, shadow), radius, Corners::ALL, t.shadow[0]);
        }
        let right_top = Corners { top_left: false, ..Corners::TOP };
        canvas.fill_round(l.head, radius, right_top, t.infobar[0]);
        canvas.fill(l.body, t.infobar[0]);
        let lines = t.foot_gradient.lines(t.foot[0], t.infobar[0], l.foot.h);
        canvas.fill_round(l.foot, radius, Corners::BOTTOM, Paint::Lines(&lines));
        canvas.fill_round(l.number, radius, Corners::ALL, t.infobar[0]);
    }

    fn draw_number(&self, canvas: &mut Canvas) {
        let (l, f, d) = (&self.layout, &self.faces, &self.data);
        let t = &self.skin.theme;
        let color = if d.other { t.coloured_event_text } else { t.infobar_text };
        let r = l.number;
        let room = r.w - 2 * l.m.small_gap;
        let mut centred = |face: &Face, text: &str, y: i32, h: i32| {
            let x = r.x + (r.w - face.width(text).min(room)) / 2;
            face.draw(canvas, x, face.baseline(y, h), room, text, color);
        };
        let source_h = if d.source.is_empty() { 0 } else { f.source.height() };
        centred(&f.source, &d.source, r.y + l.m.small_gap / 2, source_h);
        centred(&f.number, &d.number, r.y + source_h, r.h - source_h);
    }

    fn draw_head(&self, canvas: &mut Canvas) {
        let (l, f, d) = (&self.layout, &self.faces.name, &self.data);
        let color = self.skin.theme.infobar_text;
        let r = l.head;
        let base = f.baseline(r.y, r.h);
        let clock = f.width(&d.clock);
        let clock_x = r.right() - l.m.gap - clock;
        f.draw(canvas, clock_x, base, clock, &d.clock, color);
        // the number lies on the left end of the head
        let x = r.x.max(l.number.right()) + l.m.gap;
        f.draw(canvas, x, base, clock_x - l.m.gap - x, &d.name, color);
    }

    fn draw_programmes(&self, canvas: &mut Canvas) {
        let (l, f, d) = (&self.layout, &self.faces.info, &self.data);
        let t = &self.skin.theme;
        let right = l.body.right() - l.m.gap;
        let h = f.height();
        if d.current.is_none() {
            let base = f.baseline(l.lines[0], h);
            f.draw(canvas, l.columns[0], base, right - l.columns[0], &d.message, t.infobar_text);
        }
        for (programme, y) in [&d.current, &d.next].into_iter().zip(l.lines) {
            let Some(p) = programme else { continue };
            let base = f.baseline(y, h);
            let time = f.width(&p.time);
            f.draw(canvas, right - time, base, time, &p.time, t.infobar_text);
            f.draw(canvas, l.columns[0], base, l.columns[1] - l.columns[0], &p.start, t.infobar_text);
            f.draw(canvas, l.columns[1], base, right - time - l.m.gap - l.columns[1], &p.title, t.infobar_text);
        }
        if let (Some(bar), Some(done)) = (&self.bar, d.progress) {
            bar.draw(canvas, l.bar.x, l.bar.y, done.min(1000));
        }
    }

    fn draw_symbols(&self, canvas: &mut Canvas) {
        let l = &self.layout;
        let mut x = l.foot.right() - l.m.gap;
        for icon in self.data.symbols.iter().filter_map(|name| self.skin.icons.get(name, l.m.icon)) {
            x -= icon.width();
            canvas.blit(&icon, x, l.foot.y + (l.foot.h - icon.height()) / 2);
            x -= l.m.small_gap;
        }
    }
}

impl Screen for InfoBar {
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Confirm | Action::Back => Reply::Close,
            _ => Reply::Ignored,
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        // the shadow and the round corners are mixed with what is below, which is the picture
        canvas.fill(self.layout.outer, 0);
        self.draw_ground(canvas);
        self.draw_number(canvas);
        self.draw_head(canvas);
        self.draw_programmes(canvas);
        self.draw_symbols(canvas);
    }

    fn invalidate(&mut self) {
        self.stale = true;
    }
}

impl Layout {
    fn new(f: &Faces, s: Scale, (width, height): (i32, i32), place: BarPlace, m: Metrics) -> Self {
        let margin = s.px(16) + m.gap;
        let (left, right) = (margin, width - margin);
        let digit = (0..10).map(|d| f.number.width(&d.to_string())).max().unwrap_or(0);
        let number_w = s.px(125).max(4 * digit + 2 * m.small_gap);
        let number_h = s.px(75).max(f.number.height() + f.source.height() / 2);
        let foot_h = (f.source.height() + s.px(6)).max(m.icon + s.px(4));
        let head_h = f.name.height().max(number_h / 2);

        let line = f.info.height();
        let small = f.source.height() - s.px(4);
        let bar_h = match place {
            BarPlace::Above => small,
            BarPlace::BelowName => small / 3,
            BarPlace::BelowNameThin | BarPlace::BetweenProgrammes => small / 5,
        }
        .max(2);
        let extra = if place == BarPlace::Above { 0 } else { bar_h + 2 * s.px(3) };
        let body_h = 2 * line + extra + 2 * s.px(4);

        let foot_y = height - margin - foot_h;
        let body_x = left + number_w / 3;
        let body = Rect::new(body_x, foot_y - body_h, right - body_x, body_h);
        let head = Rect::new(left + number_w - m.shadow, body.y - head_h, right - left - number_w + m.shadow, head_h);
        let number = Rect::new(left, head.y - number_h / 2, number_w, number_h);
        // below the box with the number, which hangs into the body
        let top = body.y + s.px(4);
        let times = body.x + m.gap;
        let titles = times + f.info.width("00:00") + m.gap;
        let (first, bar_y, second) = match place {
            BarPlace::Above => (top, head.y - m.gap - bar_h, top + line),
            BarPlace::BetweenProgrammes => (top, top + line + s.px(3), top + line + extra),
            _ => (top + extra, top + s.px(3), top + extra + line),
        };
        let bar_x = if place == BarPlace::Above { right - s.px(112) } else { titles };
        let bar_right = if place == BarPlace::Above { right } else { right - m.gap };
        Self {
            outer: Rect::new(left, number.y, right - left + m.shadow, foot_y + foot_h + m.shadow - number.y),
            number,
            head,
            body,
            foot: Rect::new(body.x, foot_y, body.w, foot_h),
            bar: Rect::new(bar_x, bar_y, bar_right - bar_x, bar_h),
            lines: [first, second],
            columns: [times, titles],
            m,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    fn data(clock: &str) -> InfoData {
        let programme =
            |start: &str| Programme { start: start.into(), title: "A title".into(), time: "5 / 40 min".into() };
        InfoData {
            other: false,
            number: "1234".into(),
            name: "Channel".into(),
            source: "Astra".into(),
            clock: clock.into(),
            current: Some(programme("20:15")),
            next: Some(programme("22:00")),
            message: String::new(),
            progress: Some(300),
            symbols: vec!["info"],
        }
    }

    #[test]
    fn a_change_leaves_nothing_behind() {
        for skin in skins() {
            for place in (0..4).map(BarPlace::from_number) {
                let mut bar = InfoBar::new(skin.clone(), (1280, 720), place, data("20:20"));
                let mut stage = Stage::new();
                let drawn = stage.draw(&mut bar).unwrap();
                // away from the edges of the picture, as TVs cut them off
                assert!(drawn.x >= 16 && drawn.right() <= 1280 - 16 && drawn.bottom() <= 720 - 16);
                assert!(stage.draw(&mut bar).is_none());
                assert!(!bar.set(data("20:20")));
                assert!(bar.set(InfoData { message: "Nothing known".into(), current: None, ..data("20:21") }));
                stage.draw(&mut bar);
                stage.assert_fresh(&mut bar);
            }
        }
    }

    #[test]
    fn the_parts_do_not_overlap() {
        for skin in skins() {
            for (size, place) in [(1280, 720), (1920, 1080)].into_iter().flat_map(|s| (0..4).map(move |n| (s, n))) {
                let bar = InfoBar::new(skin.clone(), size, BarPlace::from_number(place), InfoData::default());
                let l = &bar.layout;
                let line = bar.faces.info.height();
                let text = |y| Rect::new(l.columns[0], y, 1, line);
                let mut parts = [l.lines[0], l.lines[1]].map(|y| (text(y).y, text(y).bottom())).to_vec();
                parts.push((l.bar.y, l.bar.bottom()));
                parts.sort_unstable();
                assert!(parts.windows(2).all(|p| p[0].1 <= p[1].0), "{place}: {parts:?}");
                assert!(l.lines[1] + line <= l.foot.y);
            }
        }
    }
}
