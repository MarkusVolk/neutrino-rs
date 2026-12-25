//! What the screens are built from: sizes, heads, scrollbars, buttons and windows.

use crate::{Action, Canvas, Colour, Corners, Face, Icons, Image, Paint, Profile, Rect, Skin, Text, Theme};
use std::rc::Rc;

/// Sizes for a picture height of 720 lines, scaled to the real one.
#[derive(Clone, Copy)]
pub(crate) struct Scale(pub i32);

impl Scale {
    pub fn px(self, n: i32) -> i32 {
        (n * self.0 + 360) / 720
    }
}

/// The distances all screens share.
#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    pub gap: i32,
    pub small_gap: i32,
    pub shadow: i32,
    pub radius: i32,
    pub small_radius: i32,
    pub icon: i32,
    pub scrollbar: i32,
}

impl Metrics {
    pub fn new(s: Scale, theme: &Theme) -> Self {
        let round = theme.rounded_corners;
        let gap = s.px(10);
        Self {
            gap,
            small_gap: s.px(5),
            shadow: s.px(6),
            radius: if round { s.px(11) } else { 0 },
            small_radius: if round { s.px(3) } else { 0 },
            icon: s.px(20),
            scrollbar: gap + 2 * s.px(2),
        }
    }
}

/// Round corners are mixed with what they lie on, which must not be the last
/// drawing of the same box.
pub(crate) fn clear_corners(canvas: &mut Canvas, r: Rect, radius: i32, top: bool) {
    if radius > 0 {
        let y = if top { r.y } else { r.bottom() - radius };
        for x in [r.x, r.right() - radius] {
            canvas.fill(Rect::new(x, y, radius, radius), 0);
        }
    }
}

/// A time of day; without its colon the digits stay where they are.
pub(crate) fn draw_clock(canvas: &mut Canvas, f: &Face, (x, base): (i32, i32), clock: &str, off: bool, colour: u32) {
    let width = f.width(clock);
    match clock.split_once(':').filter(|_| off) {
        Some((hours, minutes)) => {
            f.draw(canvas, x, base, width, hours, colour);
            let room = f.width(minutes);
            f.draw(canvas, x + width - room, base, room, minutes, colour);
        }
        None => {
            f.draw(canvas, x, base, width, clock, colour);
        }
    }
}

pub(crate) fn draw_head(canvas: &mut Canvas, t: &Theme, r: Rect, radius: i32) {
    let lines = t.head_gradient.lines(t.head[0], t.content[0], r.h);
    canvas.fill_round(r, radius, Corners::TOP, Paint::Lines(&lines));
}

pub(crate) fn draw_scrollbar(canvas: &mut Canvas, skin: &Skin, m: &Metrics, r: Rect, pages: usize, page: usize) {
    let t = &skin.theme;
    canvas.fill(r, t.content[1]);
    for (icon, y) in [("up", r.y), ("down", r.bottom() - r.w)] {
        if let Some(i) = skin.icons.get(icon, r.w) {
            canvas.blit(&i, r.x + (r.w - i.width()) / 2, y);
        }
    }
    let (pages, page) = (pages.max(1) as i32, page as i32);
    let edge = m.small_gap / 2;
    let track = r.h - 2 * r.w - 2 * edge;
    let h = (track / pages).max(r.w).min(track);
    let y = r.y + r.w + edge + (track - h) * page / (pages - 1).max(1);
    let knob = Rect::new(r.x + edge, y, r.w - 2 * edge, h);
    canvas.fill_round(knob, m.small_radius, Corners::ALL, t.content[3]);
}

/// Draws what is below the text of a row in a list and returns the colour of the text.
/// With `clear` something else was drawn there before.
pub(crate) fn draw_row_ground(
    canvas: &mut Canvas,
    t: &Theme,
    m: &Metrics,
    r: Rect,
    selected: bool,
    marked: bool,
    clear: bool,
) -> u32 {
    let (text, ground) = match (selected, marked) {
        (true, _) => (t.selected_text, t.selected[0]),
        (_, true) => (t.content_text_marked, t.content[1]),
        _ => (t.content_text, t.content[0]),
    };
    let highlighted = selected || marked;
    if clear && !(highlighted && m.radius == 0) {
        canvas.fill(r, t.content[0]);
    }
    if highlighted {
        canvas.fill_round(r, m.radius, Corners::ALL, ground);
    }
    text
}

/// A box with a thin line around it.
pub(crate) fn draw_framed(canvas: &mut Canvas, r: Rect, radius: i32, frame: u32, ground: u32) {
    canvas.fill_round(r, radius, Corners::ALL, frame);
    canvas.fill_round(r.inset(1), radius - 1, Corners::ALL, ground);
}

/// Beside a window, from the entry at this height to the box at that one with more about it.
pub(crate) fn draw_link(canvas: &mut Canvas, x: i32, (from, from_h): (i32, i32), (to, to_h): (i32, i32), colour: u32) {
    let s = Scale(canvas.height() as i32);
    let (w, line_w) = (s.px(2).max(1), s.px(LINK));
    let (left, mark) = (x - line_w, x - w - 1);
    for line in [
        Rect::new(mark, from - from_h / 2, w, from_h),
        Rect::new(left, from - w / 2, mark - left, w),
        Rect::new(left, from - w / 2, w, to - from + w),
        Rect::new(left, to - w / 2, mark - left, w),
        Rect::new(mark, to - to_h / 2, w, to_h),
    ] {
        canvas.fill(line, colour);
    }
}

/// The room for it beside a window.
pub(crate) const LINK: i32 = 16;

pub(crate) fn colour_icon(colour: Colour) -> &'static str {
    match colour {
        Colour::Red => "btn_red",
        Colour::Green => "btn_green",
        Colour::Yellow => "btn_yellow",
        Colour::Blue => "btn_blue",
    }
}

/// The icons of the key that brings an action, `None` if no key does.
pub(crate) fn icons_for(profile: &Profile, action: &Action) -> Option<Vec<&'static str>> {
    use crate::keys::code;
    let press = profile.key_for(action)?;
    let is = |name| code(name) == Some(press.code);
    let mut icons = vec![if is("KEY_INFO") {
        "info"
    } else if is("KEY_OK") || is("KEY_ENTER") || is("KEY_SELECT") {
        "ok"
    } else {
        "menu"
    }];
    if press.held {
        icons.push("longpress");
    }
    Some(icons)
}

/// What can be pressed on the screen, with the icon of the key that does the same.
pub(crate) struct Button {
    pub label: String,
    pub icon: Option<&'static str>,
}

impl Button {
    /// The width that shows all of it.
    pub fn width(&self, icons: &Icons, face: &Face, m: &Metrics) -> i32 {
        let icon = self.icon.and_then(|i| icons.get(i, m.icon));
        let icon = icon.map_or(0, |i| i.width() + m.small_gap);
        2 * m.gap + icon + face.width(&self.label)
    }

    pub fn draw(&self, canvas: &mut Canvas, skin: &Skin, face: &Face, m: &Metrics, r: Rect, selected: bool) {
        let t = &skin.theme;
        let (frame, ground, text) = if selected {
            (t.selected[0], t.selected[0], t.selected_text)
        } else {
            (t.content[6], t.content[0], t.content_text)
        };
        draw_framed(canvas, r, m.small_radius, frame, ground);
        let icon: Option<Rc<Image>> = self.icon.and_then(|i| skin.icons.get(i, m.icon));
        let icon_w = icon.as_ref().map_or(0, |i| i.width() + m.small_gap);
        let room = r.w - 2 * m.small_gap - icon_w;
        let mut x = r.x + (r.w - icon_w - face.width(&self.label).min(room)) / 2;
        if let Some(i) = icon {
            canvas.blit(&i, x, r.y + (r.h - i.height()) / 2);
            x += icon_w;
        }
        face.draw(canvas, x, face.baseline(r.y, r.h), room, &self.label, text);
    }
}

/// A box with a head and a shadow, somewhere on the screen.
pub(crate) struct Window {
    pub head: Rect,
    pub body: Rect,
    pub m: Metrics,
    face: Rc<Face>,
    icon: Option<Rc<Image>>,
    title: String,
}

impl Window {
    pub fn title(&self) -> &str {
        &self.title
    }

    /// A window still at the origin, `body` being the size below the head.
    /// It gets as wide as its title needs, but not wider than `max`.
    pub fn new(skin: &Skin, s: Scale, title: String, icon: &str, body: (i32, i32), max: i32) -> Self {
        let m = Metrics::new(s, &skin.theme);
        let face = skin.face(s.0, Text::MenuTitle, true);
        let icon = skin.icons.get(icon, s.px(28));
        let icon_w = icon.as_ref().map_or(0, |i| i.width() + m.gap);
        let w = body.0.max(face.width(&title) + icon_w + 2 * m.gap).min(max);
        let head_h = if title.is_empty() { 0 } else { face.height().max(s.px(39)) };
        Self { head: Rect::new(0, 0, w, head_h), body: Rect::new(0, head_h, w, body.1), m, face, icon, title }
    }

    /// The height of the head of any window.
    pub fn head_height(skin: &Skin, s: Scale) -> i32 {
        skin.face(s.0, Text::MenuTitle, true).height().max(s.px(39))
    }

    pub fn at(mut self, x: i32, y: i32) -> Self {
        for r in [&mut self.head, &mut self.body] {
            r.x += x;
            r.y += y;
        }
        self
    }

    /// With the shadow.
    pub fn outer(&self) -> Rect {
        let r = self.head.union(&self.body);
        Rect::new(r.x, r.y, r.w + self.m.shadow, r.h + self.m.shadow)
    }

    /// Everything but the contents of the body. Whatever is drawn later has to
    /// stay clear of the round corners, which let shine through what is below.
    pub fn draw(&self, canvas: &mut Canvas, t: &Theme) {
        let m = &self.m;
        let all = self.head.union(&self.body);
        canvas.fill_round(all.moved(m.shadow, m.shadow), m.radius, Corners::ALL, t.shadow[0]);
        // a round corner of the window must not show its own shadow
        let body_corners = if self.head.is_empty() { Corners::ALL } else { Corners::BOTTOM };
        canvas.fill_round(self.body, m.radius, body_corners, t.content[0]);
        if self.head.is_empty() {
            return;
        }
        draw_head(canvas, t, self.head, m.radius);
        let r = self.head;
        let mut x = r.x + m.gap;
        if let Some(i) = &self.icon {
            canvas.blit(i, x, r.y + (r.h - i.height()) / 2);
            x += i.width() + m.gap;
        }
        self.face.draw(canvas, x, self.face.baseline(r.y, r.h), r.right() - m.gap - x, &self.title, t.head_text);
    }
}
