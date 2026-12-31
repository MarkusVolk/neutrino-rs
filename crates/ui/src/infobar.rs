//! The box at the bottom of the picture that says what is on.

use crate::bar::Bar;
use crate::canvas::Paint;
use crate::pictures::Known;
use crate::theme::Theme;
use crate::window::{Metrics, Scale};
use crate::window::{colour_icon, draw_clock, draw_framed};
use crate::{Action, Canvas, Colour, Corners, Face, Image, Rect, Reply, Screen, Skin, Text};
use std::borrow::Cow;
use std::path::PathBuf;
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
    pub symbols: Vec<Cow<'static, str>>,
    pub logo: Option<PathBuf>,
    /// Strength and quality of the signal in percent.
    pub signal: Option<[u8; 2]>,
    /// How full the system and the drive are in percent, as far as they are there.
    pub used: Option<[Option<u8>; 2]>,
    /// What the coloured keys do.
    pub keys: Vec<(Colour, String)>,
    /// Icons of the encryption systems, for a bar of their own.
    pub systems: Vec<&'static str>,
    /// What a radio station says: a title and some lines, for a box at the top of the screen.
    pub radio: Option<(String, Vec<String>)>,
}

/// How the box looks, as set by the viewer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InfoLook {
    pub bar: BarPlace,
    pub logo: LogoPlace,
    /// With a bar for the encryption systems.
    pub systems: bool,
    /// Around that bar.
    pub framed: bool,
}

/// Where the logo is and what is in the box at the left, as numbered in the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogoPlace {
    /// The name, and the number in the box.
    #[default]
    Off,
    /// Number and name, and the logo in the box.
    Box,
    /// The logo, and the number in the box.
    ForName,
    /// Logo and name, and the signal in the box.
    BesideNameSignal,
    /// Logo and name, and the number in the box.
    BesideName,
    /// The logo, and the signal in the box.
    ForNameSignal,
    /// Number and logo, and the signal in the box.
    BesideNumberSignal,
    /// Number and programme, and the logo in the box.
    BoxForName,
}

impl LogoPlace {
    pub fn from_number(n: i64) -> Self {
        match n {
            1 => Self::Box,
            2 => Self::ForName,
            3 => Self::BesideNameSignal,
            4 => Self::BesideName,
            5 => Self::ForNameSignal,
            6 => Self::BesideNumberSignal,
            7 => Self::BoxForName,
            _ => Self::Off,
        }
    }
}

/// What the box at the left shows.
enum Boxed {
    Number,
    Logo(Rc<Image>),
    Signal([u8; 2]),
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

const RADIO_LINES: usize = 2;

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
    /// Below the foot, if there is one.
    systems: Option<Rect>,
    bar: Rect,
    /// Above all of it, with room for a title and some lines.
    radio: Rect,
    /// The length of the bars of the signal.
    gauge: i32,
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
    look: InfoLook,
    bar: Option<Bar>,
    /// For the signal, and for how full the drives are.
    gauge: Option<Bar>,
    fill: Option<Bar>,
    data: InfoData,
    stale: bool,
    over_picture: bool,
}

impl InfoBar {
    pub fn new(skin: Rc<Skin>, (width, height): (i32, i32), look: InfoLook, data: InfoData) -> Self {
        let s = Scale(height);
        let face = |text, bold| skin.face(s.0, text, bold);
        let faces = Faces {
            number: face(Text::BarNumber, true),
            name: face(Text::BarName, true),
            info: face(Text::BarInfo, false),
            source: face(Text::BarSmall, false),
        };
        let layout = Layout::new(&faces, s, (width, height), &look, Metrics::new(s, &skin.theme));
        let bar = Bar::new(&skin.theme, skin.theme.bar, layout.bar.w, layout.bar.h);
        let gauge = Bar::new(&skin.theme, skin.theme.bar, layout.gauge, (faces.source.height() / 2).max(2));
        let full = Theme { bar_shares: [70, 20, 10], bar_inverted: true, ..Theme::clone(&skin.theme) };
        let fill = Bar::new(&full, full.bar, width / 14, (layout.foot.h / 4).max(2));
        Self { skin, faces, layout, look, bar, gauge, fill, data, stale: true, over_picture: false }
    }

    /// Whether it has to be drawn again.
    pub fn set(&mut self, data: InfoData) -> bool {
        let changed = data != self.data;
        self.stale |= changed;
        self.data = data;
        changed
    }

    /// Whoever draws it has put something below. What it needs of that before it is drawn again, if it will be.
    pub fn set_over_picture(&mut self, over: bool) -> Option<[Rect; 2]> {
        self.over_picture = over;
        (over && self.stale).then_some([self.layout.radio, self.layout.outer])
    }

    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// Where it covers what is below.
    pub fn places(&self) -> impl Iterator<Item = Rect> {
        let l = &self.layout;
        let radio = self.data.radio.is_some().then_some(l.radio);
        let number = Rect::new(l.number.x, l.number.y, l.number.w + l.m.shadow, l.number.h + l.m.shadow);
        // beside the number the picture is seen down to here
        let top = l.head.y.min(l.bar.y);
        let rest = Rect::new(l.outer.x, top, l.outer.w, l.outer.bottom() - top);
        radio.into_iter().chain([number, rest])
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
        canvas.fill_round(l.head, radius, right_top, t.infobar_head);
        canvas.fill(l.body, t.infobar[0]);
        let lines = t.foot_gradient.lines(t.foot[0], t.infobar[0], l.foot.h);
        canvas.fill_round(l.foot, radius, Corners::BOTTOM, Paint::Lines(&lines));
        canvas.fill_round(l.number, radius, Corners::ALL, t.infobar_head);
        let Some(r) = l.systems else { return };
        if self.look.framed {
            draw_framed(canvas, r, radius, t.infobar[2], t.infobar[0]);
        } else {
            canvas.fill(r, t.infobar[0]);
        }
        let mut x = r.right() - l.m.gap;
        for icon in self.data.systems.iter().filter_map(|name| self.skin.icons.get(name, l.m.icon)) {
            x -= icon.width();
            canvas.blit(&icon, x, r.y + (r.h - icon.height()) / 2);
            x -= l.m.small_gap;
        }
    }

    /// The logo if it is there, which may be later.
    fn logo(&self, size: (i32, i32)) -> Option<Rc<Image>> {
        match self.skin.pictures.get(self.data.logo.as_deref()?, size) {
            Known::There(logo) => Some(logo),
            Known::Not | Known::Unreadable => None,
        }
    }

    fn boxed(&self) -> Boxed {
        let r = self.layout.number;
        let gap = 2 * self.layout.m.small_gap;
        match self.look.logo {
            LogoPlace::Box | LogoPlace::BoxForName => {
                self.logo((r.w - gap, r.h - gap)).map_or(Boxed::Number, Boxed::Logo)
            }
            LogoPlace::BesideNameSignal | LogoPlace::ForNameSignal | LogoPlace::BesideNumberSignal => {
                self.data.signal.map_or(Boxed::Number, Boxed::Signal)
            }
            LogoPlace::Off | LogoPlace::ForName | LogoPlace::BesideName => Boxed::Number,
        }
    }

    fn draw_number(&self, canvas: &mut Canvas) {
        let (l, f, d) = (&self.layout, &self.faces, &self.data);
        let t = &self.skin.theme;
        let color = if d.other { t.coloured_event_text } else { t.infobar_head_text };
        let r = l.number;
        let room = r.w - 2 * l.m.small_gap;
        let mut centred = |face: &Face, text: &str, y: i32, h: i32| {
            let x = r.x + (r.w - face.width(text).min(room)) / 2;
            face.draw(canvas, x, face.baseline(y, h), room, text, color);
        };
        let source_h = if d.source.is_empty() { 0 } else { f.source.height() };
        match self.boxed() {
            Boxed::Number => {
                centred(&f.source, &d.source, r.y + l.m.small_gap / 2, source_h);
                centred(&f.number, &d.number, r.y + source_h, r.h - source_h);
            }
            Boxed::Logo(logo) => {
                canvas.blit(&logo, r.x + (r.w - logo.width()) / 2, r.y + (r.h - logo.height()) / 2);
            }
            Boxed::Signal(signal) => {
                centred(&f.source, &d.source, r.y + l.m.small_gap / 2, source_h);
                let (top, line) = (r.y + source_h, (r.h - source_h) / 2);
                for ((name, percent), y) in ["SIG", "SNR"].into_iter().zip(signal).zip([top, top + line]) {
                    let base = f.source.baseline(y, line);
                    f.source.draw(canvas, r.x + l.m.small_gap, base, room, name, color);
                    let Some(gauge) = &self.gauge else { continue };
                    let x = r.right() - l.m.small_gap - gauge.width();
                    gauge.draw(canvas, x, y + (line - gauge.height()) / 2, u16::from(percent.min(100)) * 10);
                }
            }
        }
    }

    fn draw_head(&self, canvas: &mut Canvas) {
        let (l, f, d) = (&self.layout, &self.faces.name, &self.data);
        let color = self.skin.theme.infobar_head_text;
        let r = l.head;
        let base = f.baseline(r.y, r.h);
        let clock = f.width(&d.clock);
        let clock_x = r.right() - l.m.gap - clock;
        draw_clock(canvas, f, (clock_x, base), &d.clock, self.skin.colon_off.get(), color);
        // the number lies on the left end of the head
        let mut x = r.x.max(l.number.right()) + l.m.gap;
        let end = clock_x - l.m.gap;
        let place = self.look.logo;
        let logo = match place {
            LogoPlace::Off | LogoPlace::Box | LogoPlace::BoxForName => None,
            _ => self.logo((((end - x) / 3).max(1), (r.h - l.m.small_gap).max(1))),
        };
        let number_is_boxed = matches!(self.boxed(), Boxed::Number);
        let with_number = !number_is_boxed && (logo.is_none() || place == LogoPlace::BesideNumberSignal);
        if with_number {
            x += f.draw(canvas, x, base, end - x, &d.number, color) + l.m.gap;
        }
        let for_name = matches!(place, LogoPlace::ForName | LogoPlace::ForNameSignal | LogoPlace::BesideNumberSignal);
        let nameless = logo.is_some() && for_name;
        if let Some(logo) = logo {
            canvas.blit(&logo, x, r.y + (r.h - logo.height()) / 2);
            x += logo.width() + l.m.gap;
        }
        let programme = d.current.as_ref().filter(|_| place == LogoPlace::BoxForName && !number_is_boxed);
        if !nameless {
            f.draw(canvas, x, base, end - x, programme.map_or(&d.name, |on| &on.title), color);
        }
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
        for (at, (programme, y)) in [&d.current, &d.next].into_iter().zip(l.lines).enumerate() {
            let Some(p) = programme else { continue };
            let base = f.baseline(y, h);
            let time = f.width(&p.time);
            let ink = t.event_ink(t.coloured_in_infobar, at == 1, t.infobar_text);
            f.draw(canvas, right - time, base, time, &p.time, ink);
            f.draw(canvas, l.columns[0], base, l.columns[1] - l.columns[0], &p.start, ink);
            f.draw(canvas, l.columns[1], base, right - time - l.m.gap - l.columns[1], &p.title, ink);
        }
        if let (Some(bar), Some(done)) = (&self.bar, d.progress) {
            bar.draw(canvas, l.bar.x, l.bar.y, done.min(1000));
        }
    }

    fn draw_radio(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        if !self.over_picture {
            canvas.fill(l.radio, 0);
        }
        let Some((title, lines)) = &self.data.radio else { return };
        let r = Rect::new(l.radio.x, l.radio.y, l.radio.w - l.m.shadow, l.radio.h - l.m.shadow);
        canvas.fill_round(r.moved(l.m.shadow, l.m.shadow), l.m.radius, Corners::ALL, t.shadow[0]);
        canvas.fill_round(r, l.m.radius, Corners::ALL, t.infobar[0]);
        let (x, room) = (r.x + l.m.gap, r.w - 2 * l.m.gap);
        let small = &self.faces.source;
        let mut y = r.y + l.m.small_gap;
        small.draw(canvas, x, small.baseline(y, small.height()), room, title, t.infobar_text);
        y += small.height();
        let f = &self.faces.info;
        for line in lines.iter().take(RADIO_LINES) {
            f.draw(canvas, x, f.baseline(y, f.height()), room, line, t.infobar_text);
            y += f.height();
        }
    }

    fn draw_foot(&self, canvas: &mut Canvas) {
        let (l, d, icons) = (&self.layout, &self.data, &self.skin.icons);
        let mut x = l.foot.right() - l.m.gap;
        for icon in self.data.symbols.iter().filter_map(|name| self.skin.icons.get(name, l.m.icon)) {
            x -= icon.width();
            canvas.blit(&icon, x, l.foot.y + (l.foot.h - icon.height()) / 2);
            x -= l.m.small_gap;
        }
        if let (Some(used), Some(fill)) = (d.used, &self.fill) {
            x -= fill.width();
            let rest = l.foot.h - 2 * fill.height();
            for (percent, y) in used.into_iter().zip([rest / 3, rest * 2 / 3 + fill.height()]) {
                if let Some(percent) = percent {
                    fill.draw(canvas, x, l.foot.y + y, u16::from(percent.min(100)) * 10);
                }
            }
            x -= l.m.gap;
        }
        // evenly spread
        let (left, f) = (l.foot.x + l.m.gap, &self.faces.source);
        let part = (x - left) / d.keys.len().max(1) as i32;
        for ((colour, label), left) in d.keys.iter().zip((left..).step_by(part.max(1) as usize)) {
            let mut x = left;
            if let Some(icon) = icons.get(colour_icon(*colour), l.m.icon) {
                canvas.blit(&icon, x, l.foot.y + (l.foot.h - icon.height()) / 2);
                x += icon.width() + l.m.small_gap;
            }
            let room = left + part - l.m.small_gap - x;
            f.draw(canvas, x, f.baseline(l.foot.y, l.foot.h), room, label, self.skin.theme.foot_text);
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
        if !self.over_picture {
            canvas.fill(self.layout.outer, 0);
        }
        self.draw_radio(canvas);
        self.draw_ground(canvas);
        self.draw_number(canvas);
        self.draw_head(canvas);
        self.draw_programmes(canvas);
        self.draw_foot(canvas);
    }

    fn invalidate(&mut self) {
        self.stale = true;
    }
}

impl Layout {
    fn new(f: &Faces, s: Scale, (width, height): (i32, i32), look: &InfoLook, m: Metrics) -> Self {
        let place = look.bar;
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

        let systems_h = if look.systems { m.icon + s.px(8) } else { 0 };
        let foot_y = height - margin - foot_h - systems_h;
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
        let gauge = number_w - 2 * m.small_gap - f.source.width("SNR ") - m.small_gap;
        let systems = look.systems.then(|| Rect::new(body.x, foot_y + foot_h, body.w, systems_h));
        let radio_h = f.source.height() + RADIO_LINES as i32 * line + 2 * m.small_gap + m.shadow;
        let bar_right = if place == BarPlace::Above { right } else { right - m.gap };
        Self {
            outer: Rect::new(
                left,
                number.y,
                right - left + m.shadow,
                foot_y + foot_h + systems_h + m.shadow - number.y,
            ),
            number,
            head,
            body,
            foot: Rect::new(body.x, foot_y, body.w, foot_h),
            systems,
            gauge: gauge.max(1),
            bar: Rect::new(bar_x, bar_y, bar_right - bar_x, bar_h),
            radio: Rect::new(left, margin, right - left + m.shadow, radio_h),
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
            symbols: vec!["info".into()],
            logo: Some("/logo.png".into()),
            signal: Some([90, 60]),
            used: Some([Some(50), None]),
            keys: vec![(Colour::Red, "A key".into()), (Colour::Blue, "Another".into())],
            systems: vec!["ok"],
            radio: None,
        }
    }

    #[test]
    fn a_change_leaves_nothing_behind() {
        for skin in skins() {
            for n in 0..8 {
                let look = InfoLook {
                    bar: BarPlace::from_number(n % 4),
                    logo: LogoPlace::from_number(n.into()),
                    systems: n % 2 == 1,
                    framed: n > 4,
                };
                let mut bar = InfoBar::new(skin.clone(), (1280, 720), look, data("20:20"));
                let mut stage = Stage::new();
                let drawn = stage.draw(&mut bar).unwrap();
                // away from the edges of the picture, as TVs cut them off
                assert!(drawn.x >= 16 && drawn.right() <= 1280 - 16 && drawn.bottom() <= 720 - 16);
                assert!(stage.draw(&mut bar).is_none());
                assert!(!bar.set(data("20:20")));
                assert!(bar.set(InfoData { message: "Nothing known".into(), current: None, ..data("20:21") }));
                stage.draw(&mut bar);
                stage.assert_fresh(&mut bar);
                let radio = Some(("Radio".to_owned(), vec!["A song".into(), "Another".into()]));
                assert!(bar.set(InfoData { radio, ..data("20:21") }));
                assert!(stage.draw(&mut bar).is_some_and(|drawn| drawn.y >= 16));
                stage.assert_fresh(&mut bar);
                assert!(bar.set(data("20:21")));
                stage.draw(&mut bar);
                stage.assert_fresh(&mut bar);
                while let Some(wanted) = skin.pictures.next() {
                    skin.pictures.put(wanted, Some(Image::new(20, 10, vec![!0; 200])));
                    bar.invalidate();
                    assert!(stage.draw(&mut bar).is_some());
                }
                assert!(!matches!(bar.boxed(), Boxed::Number) || matches!(n, 0 | 2 | 4));
            }
        }
    }

    #[test]
    fn the_parts_do_not_overlap() {
        for skin in skins() {
            for (size, place) in [(1280, 720), (1920, 1080)].into_iter().flat_map(|s| (0..4).map(move |n| (s, n))) {
                let bar = {
                    let look = InfoLook { bar: BarPlace::from_number(place), ..InfoLook::default() };
                    InfoBar::new(skin.clone(), size, look, InfoData::default())
                };
                let l = &bar.layout;
                let line = bar.faces.info.height();
                let text = |y| Rect::new(l.columns[0], y, 1, line);
                let mut parts = [l.lines[0], l.lines[1]].map(|y| (text(y).y, text(y).bottom())).to_vec();
                parts.push((l.bar.y, l.bar.bottom()));
                parts.sort_unstable();
                assert!(parts.windows(2).all(|p| p[0].1 <= p[1].0), "{place}: {parts:?}");
                assert!(l.lines[1] + line <= l.foot.y);
                assert!(l.radio.bottom() <= l.outer.y.min(l.bar.y));
                for part in [l.number, l.head, l.body, l.foot, l.bar] {
                    assert!(bar.places().any(|place| place.intersect(&part) == part), "{place}: {part:?}");
                }
            }
        }
    }
}
