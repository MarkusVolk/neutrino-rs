//! A list in the looks of the old channel list.

use crate::canvas::Paint;
use crate::theme::BarDesign;
use crate::{Action, Canvas, Command, Corners, Face, Image, Profile, Rect, Reply, Screen, Skin};
use std::f32::consts::PI;
use std::rc::Rc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub number: u32,
    pub name: String,
    /// What is on.
    pub event: String,
    /// How much of it is over, in thousandths.
    pub progress: Option<u16>,
    /// The channel that is running.
    pub marked: bool,
    /// Cannot be chosen now.
    pub dimmed: bool,
}

/// Sizes for a picture height of 720 lines, scaled to the real one.
#[derive(Clone, Copy)]
struct Scale(i32);

impl Scale {
    fn px(self, n: i32) -> i32 {
        (n * self.0 + 360) / 720
    }
}

struct Layout {
    head: Rect,
    clock: Rect,
    body: Rect,
    scrollbar: Rect,
    foot: Rect,
    row_height: i32,
    rows: usize,
    gap: i32,
    small_gap: i32,
    radius: i32,
    small_radius: i32,
    icon: i32,
}

struct Faces {
    title: Rc<Face>,
    name: Rc<Face>,
    event: Rc<Face>,
    number: Rc<Face>,
    foot: Rc<Face>,
}

/// The bar full and empty; a part of each is shown.
struct Bar {
    full: Image,
    empty: Image,
}

/// What has to be drawn again.
#[derive(Default)]
struct Stale {
    head: bool,
    clock: bool,
    body: bool,
    foot: bool,
    rows: Vec<usize>,
}

impl Stale {
    fn all() -> Self {
        Self { head: true, body: true, foot: true, ..Self::default() }
    }
}

pub struct ListScreen {
    skin: Rc<Skin>,
    profile: Rc<Profile>,
    layout: Layout,
    faces: Faces,
    bar: Option<Bar>,
    title: String,
    clock: String,
    confirm_label: String,
    options_label: String,
    commands: Vec<Command>,
    rows: Vec<Row>,
    number_width: i32,
    selected: usize,
    stale: Stale,
}

impl ListScreen {
    /// A list for a picture of this size.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, width: i32, height: i32) -> Self {
        let scale = Scale(height);
        let face = |size, bold| skin.fonts.face(scale.px(size), bold);
        let faces = Faces {
            title: face(30, true),
            name: face(20, true),
            event: face(20, false),
            number: face(14, true),
            foot: face(14, false),
        };
        let layout = Layout::new(&faces, scale, width, height, skin.theme.rounded_corners);
        let bar = Bar::new(&skin.theme, &faces.number);
        Self {
            skin,
            profile,
            layout,
            faces,
            bar,
            title: String::new(),
            clock: String::new(),
            confirm_label: String::new(),
            options_label: String::new(),
            commands: Vec::new(),
            rows: Vec::new(),
            number_width: 0,
            selected: 0,
            stale: Stale::all(),
        }
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.stale.head = true;
    }

    /// The time as shown. Only its place is drawn again.
    pub fn set_clock(&mut self, clock: impl Into<String>) {
        let clock = clock.into();
        if clock != self.clock {
            // the title gets the room the clock leaves
            let same_width = self.clock_width(&clock) == self.clock_width(&self.clock);
            self.clock = clock;
            self.stale.clock = true;
            self.stale.head |= !same_width;
        }
    }

    /// The commands, and what the footer calls choosing and the options menu.
    pub fn set_commands(&mut self, confirm: impl Into<String>, options: impl Into<String>, commands: Vec<Command>) {
        self.confirm_label = confirm.into();
        self.options_label = options.into();
        self.commands = commands;
        self.stale.foot = true;
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// The viewer took another input device.
    pub fn set_profile(&mut self, profile: Rc<Profile>) {
        self.profile = profile;
        self.stale.foot = true;
    }

    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        self.measure_numbers();
        self.stale.body = true;
    }

    /// Changes one row; an index out of range is ignored.
    pub fn set_row(&mut self, index: usize, row: Row) {
        let Some(old) = self.rows.get_mut(index).filter(|old| **old != row) else {
            return;
        };
        let renumbered = old.number != row.number;
        *old = row;
        if renumbered {
            self.measure_numbers();
            self.stale.body = true;
        }
        self.stale.rows.push(index);
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// How many rows are shown at a time.
    pub fn page_size(&self) -> usize {
        self.layout.rows
    }

    pub fn select(&mut self, index: usize) {
        let index = index.min(self.rows.len().saturating_sub(1));
        if index == self.selected {
            return;
        }
        let page = self.layout.rows;
        if index / page != self.selected / page {
            self.stale.body = true;
        } else {
            self.stale.rows.extend([self.selected, index]);
        }
        self.selected = index;
    }

    fn measure_numbers(&mut self) {
        let max = self.rows.iter().map(|r| r.number).max().unwrap_or(0);
        self.number_width = self.faces.number.width(&max.to_string());
    }

    fn first(&self) -> usize {
        self.selected / self.layout.rows * self.layout.rows
    }

    fn clock_width(&self, clock: &str) -> i32 {
        self.faces.title.width(clock)
    }

    fn step(&mut self, forward: bool) -> Reply {
        if let Some(last) = self.rows.len().checked_sub(1) {
            self.select(match (forward, self.selected) {
                (true, s) if s == last => 0,
                (true, s) => s + 1,
                (false, 0) => last,
                (false, s) => s - 1,
            });
        }
        Reply::Handled
    }

    fn draw_head(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        let r = l.head;
        clear_corners(canvas, r, l.radius, true);
        let lines = t.head_gradient.lines(t.head[0], t.content[0], r.h);
        canvas.fill_round(r, l.radius, Corners::TOP, Paint::Lines(&lines));
        let f = &self.faces.title;
        let base = f.baseline(r.y, r.h);
        let clock = self.clock_width(&self.clock);
        let clock_x = r.right() - l.gap - clock;
        let room = clock_x - l.gap - (r.x + l.gap);
        f.draw(canvas, r.x + l.gap, base, room, &self.title, t.head_text);
        f.draw(canvas, clock_x, base, clock, &self.clock, t.head_text);
    }

    fn draw_body(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        canvas.fill(l.body, t.content[0]);
        let first = self.first();
        for i in first..self.rows.len().min(first + l.rows) {
            self.draw_row(canvas, i, false);
        }
        self.draw_scrollbar(canvas);
    }

    fn draw_row(&self, canvas: &mut Canvas, index: usize, clear: bool) {
        let (l, t) = (&self.layout, &self.skin.theme);
        let row = &self.rows[index];
        let y = l.body.y + (index - self.first()) as i32 * l.row_height;
        let r = Rect::new(l.body.x, y, l.scrollbar.x - l.body.x, l.row_height);

        let selected = index == self.selected;
        let (mut text, ground, mut event) = match (selected, row.marked) {
            (true, _) => (t.selected_text, t.selected[0], t.selected_text),
            (_, true) => (t.content_text_marked, t.content[1], t.content_text_marked),
            _ => (t.content_text, t.content[0], t.description_text),
        };
        if row.dimmed {
            text = t.inactive_text;
            event = t.inactive_text;
        }
        let highlighted = selected || row.marked;
        if clear && !(highlighted && l.radius == 0) {
            canvas.fill(r, t.content[0]);
        }
        if highlighted {
            canvas.fill_round(r, l.radius, Corners::ALL, ground);
        }

        let f = &self.faces;
        let mut x = r.x + l.gap;
        let number = row.number.to_string();
        let number_x = x + self.number_width - f.number.width(&number);
        let base = f.number.baseline(y, r.h);
        f.number.draw(canvas, number_x, base, self.number_width, &number, text);
        x += self.number_width + l.gap;
        if let Some(bar) = &self.bar {
            let done = row.progress.unwrap_or(0).min(1000);
            bar.draw(canvas, x, y + (r.h - bar.full.height()) / 2, done);
            x += bar.full.width() + l.gap;
        }
        let end = r.right() - l.gap;
        let base = f.name.baseline(y, r.h);
        x += f.name.draw(canvas, x, base, end - x, &row.name, text);
        if !row.event.is_empty() && x < end {
            let event_text = format!(" - {}", row.event);
            let base = f.event.baseline(y, r.h);
            f.event.draw(canvas, x, base, end - x, &event_text, event);
        }
    }

    fn draw_scrollbar(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        let r = l.scrollbar;
        canvas.fill(r, t.content[1]);
        for (icon, y) in [("up", r.y), ("down", r.bottom() - r.w)] {
            if let Some(i) = self.skin.icons.get(icon, r.w) {
                canvas.blit(&i, r.x + (r.w - i.width()) / 2, y);
            }
        }
        let pages = self.rows.len().div_ceil(l.rows).max(1) as i32;
        let page = (self.selected / l.rows) as i32;
        let edge = l.small_gap / 2;
        let track = r.h - 2 * r.w - 2 * edge;
        let h = (track / pages).max(r.w).min(track);
        let y = r.y + r.w + edge + (track - h) * page / (pages - 1).max(1);
        let knob = Rect::new(r.x + edge, y, r.w - 2 * edge, h);
        canvas.fill_round(knob, l.small_radius, Corners::ALL, t.content[3]);
    }

    /// Icons and label of each thing the footer tells.
    fn hints(&self) -> Vec<(Vec<&'static str>, &str)> {
        let mut hints = Vec::new();
        if !self.confirm_label.is_empty()
            && let Some(icons) = self.icons_for(&Action::Confirm)
        {
            hints.push((icons, self.confirm_label.as_str()));
        }
        let on_key = |c: &&Command| self.profile.has_colours && c.colour.is_some();
        let mut coloured: Vec<_> = self.commands.iter().filter(on_key).collect();
        coloured.sort_by_key(|c| c.colour);
        for c in &coloured {
            let icon = match c.colour {
                Some(crate::Colour::Red) => "btn_red",
                Some(crate::Colour::Green) => "btn_green",
                Some(crate::Colour::Yellow) => "btn_yellow",
                _ => "btn_blue",
            };
            hints.push((vec![icon], c.label.as_str()));
        }
        // the rest is in the options menu
        if coloured.len() < self.commands.len()
            && let Some(icons) = self.icons_for(&Action::Context)
        {
            hints.push((icons, self.options_label.as_str()));
        }
        hints
    }

    fn icons_for(&self, action: &Action) -> Option<Vec<&'static str>> {
        use crate::keys::code;
        let press = self.profile.key_for(action)?;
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

    fn draw_foot(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        let r = l.foot;
        clear_corners(canvas, r, l.radius, false);
        let lines = t.foot_gradient.lines(t.foot[0], t.content[0], r.h);
        canvas.fill_round(r, l.radius, Corners::BOTTOM, Paint::Lines(&lines));

        let hints = self.hints();
        if hints.is_empty() {
            return;
        }
        let f = &self.faces.foot;
        let hints: Vec<_> = hints
            .into_iter()
            .map(|(icons, label)| {
                let icons = icons.iter().map(|n| {
                    let small = *n == "longpress";
                    let h = if small { l.icon / 2 } else { l.icon };
                    self.skin.icons.get(n, h)
                });
                let icons: Vec<_> = icons.flatten().collect();
                (icons, label, f.width(label))
            })
            .collect();
        let icons: i32 = hints.iter().flat_map(|h| &h.0).map(|i| i.width()).sum();
        let texts: i32 = hints.iter().map(|h| h.2).sum::<i32>().max(1);
        let n = hints.len() as i32;
        let free = r.w - 2 * l.gap - icons - n * l.small_gap;
        // too many: all labels get shorter by the same share
        let label_room = texts.min(free - (n - 1) * l.gap).max(0);
        let between = (free - label_room) / n;
        let mut x = r.x + l.gap + between / 2;
        for (icons, label, width) in hints {
            for i in icons {
                canvas.blit(&i, x, r.y + (r.h - i.height()) / 2);
                x += i.width();
            }
            x += l.small_gap;
            let room = width * label_room / texts;
            f.draw(canvas, x, f.baseline(r.y, r.h), room, label, t.foot_text);
            x += room + between;
        }
    }
}

/// Round corners are mixed with what they lie on, which must not be the last
/// drawing of the same box.
fn clear_corners(canvas: &mut Canvas, r: Rect, radius: i32, top: bool) {
    if radius > 0 {
        let y = if top { r.y } else { r.bottom() - radius };
        for x in [r.x, r.right() - radius] {
            canvas.fill(Rect::new(x, y, radius, radius), 0);
        }
    }
}

impl Screen for ListScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        let page = self.layout.rows;
        match action {
            Action::Up => self.step(false),
            Action::Down => self.step(true),
            // many remotes have one rocker for both
            Action::PageUp | Action::ChannelUp => {
                self.select(self.selected.saturating_sub(page));
                Reply::Handled
            }
            Action::PageDown | Action::ChannelDown => {
                self.select(self.selected + page);
                Reply::Handled
            }
            Action::Confirm if !self.rows.is_empty() => Reply::Chosen(self.selected),
            Action::Back => Reply::Close,
            Action::Context if !self.commands.is_empty() => Reply::Options,
            Action::Command(name) => {
                let command = self.commands.iter().find(|c| c.answers_to(&name));
                command.map_or(Reply::Ignored, |c| Reply::Run(c.name.clone()))
            }
            _ => Reply::Ignored,
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let mut stale = std::mem::take(&mut self.stale);
        if stale.head {
            self.draw_head(canvas);
        } else if stale.clock {
            canvas.clipped(self.layout.clock, |c| self.draw_head(c));
        }
        if stale.body {
            self.draw_body(canvas);
        } else {
            // several moves between two drawings name a row more than once
            stale.rows.sort_unstable();
            stale.rows.dedup();
            let first = self.first();
            let shown = first..self.rows.len().min(first + self.layout.rows);
            for i in stale.rows.into_iter().filter(|i| shown.contains(i)) {
                self.draw_row(canvas, i, true);
            }
        }
        if stale.foot {
            self.draw_foot(canvas);
        }
    }

    fn invalidate(&mut self) {
        self.stale = Stale::all();
    }
}

impl Layout {
    fn new(faces: &Faces, s: Scale, width: i32, height: i32, round: bool) -> Self {
        let margin = s.px(16);
        let gap = s.px(10);
        let icon = s.px(20);
        let head_h = faces.title.height().max(s.px(39));
        let foot_h = (faces.foot.height() + s.px(6)).max(icon + s.px(4));
        let row_height = faces.name.height().max(faces.event.height());
        let room = height - 2 * s.px(12) - head_h - foot_h;
        let rows = (room / row_height).max(1);
        let w = width - 2 * margin;
        let y = (height - head_h - foot_h - rows * row_height) / 2;
        let head = Rect::new(margin, y, w, head_h);
        let body = Rect::new(margin, head.bottom(), w, rows * row_height);
        let bar_w = gap + 2 * s.px(2);
        // digits differ in width, so a little more than the widest time
        let clock_w =
            (0..10).map(|d| faces.title.width(&d.to_string())).max().unwrap_or(0) * 4 + faces.title.width(":") + gap;
        Self {
            head,
            clock: Rect::new(head.right() - clock_w - gap / 2, y, clock_w + gap / 2, head_h),
            body,
            scrollbar: Rect::new(body.right() - bar_w, body.y, bar_w, body.h),
            foot: Rect::new(margin, body.bottom(), w, foot_h),
            row_height,
            rows: rows as usize,
            gap,
            small_gap: s.px(5),
            radius: if round { s.px(11) } else { 0 },
            small_radius: if round { s.px(3) } else { 0 },
            icon,
        }
    }
}

impl Bar {
    fn new(t: &crate::Theme, face: &Face) -> Option<Self> {
        let (w, h) = (face.width("00:00"), face.digit_height());
        // size of a dot and of the raster, as the old bars have them
        let (raster_x, raster_y) = match t.bar_in_lists {
            BarDesign::Off => return None,
            BarDesign::Mono | BarDesign::Colour => (1, 1),
            BarDesign::Matrix => (4, 4),
            BarDesign::VerticalLines => (4, 1),
            BarDesign::HorizontalLines => (1, 4),
        };
        let lit = |v: i32, raster: i32| raster == 1 || v % raster < 2;
        let mono = t.bar_in_lists == BarDesign::Mono;
        let draw = |color: &dyn Fn(i32) -> u32, shaded: bool| {
            let pixel = |i: i32| {
                let (x, y) = (i % w, i / w);
                if !lit(x, raster_x) || !lit(y, raster_y) {
                    return 0;
                }
                let c = color(x);
                if !shaded {
                    return c;
                }
                let s = ((y as f32 + 0.5) * PI / h as f32).sin() * 0.8 + 0.2;
                let ch = |b: u32| (((c >> b & 0xff) as f32 * s + 0.5) as u32) << b;
                c & 0xff00_0000 | ch(16) | ch(8) | ch(0)
            };
            Image::new(w as usize, h as usize, (0..w * h).map(pixel).collect())
        };
        let coloured = |x: i32| {
            let x = if t.bar_inverted { w - 1 - x } else { x };
            traffic_light(x as f32 / w as f32, t.bar_shares)
        };
        let grey = |x: i32| {
            let c = coloured(x);
            let g = ((c >> 16 & 0xff) + (c >> 8 & 0xff) + (c & 0xff)) / 3;
            0xff00_0000 | (g * 0x01_0101)
        };
        Some(if mono {
            Self { full: draw(&|_| t.bar_active, t.bar_gradient), empty: draw(&|_| t.bar_passive, t.bar_gradient) }
        } else {
            Self { full: draw(&coloured, t.bar_gradient), empty: draw(&grey, t.bar_gradient) }
        })
    }

    fn draw(&self, canvas: &mut Canvas, x: i32, y: i32, thousandths: u16) {
        let (w, h) = (self.full.width(), self.full.height());
        let done = w * thousandths as i32 / 1000;
        canvas.blit_part(&self.full, Rect::new(0, 0, done, h), x, y);
        canvas.blit_part(&self.empty, Rect::new(done, 0, w - done, h), x + done, y);
    }
}

/// Red to yellow to green over the given shares of the length.
fn traffic_light(at: f32, shares: [u32; 3]) -> u32 {
    let [red, yellow, green] = shares.map(|s| s as f32);
    let at = at * (red + yellow + green).max(1.0);
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
    let (r, g) = if at < red {
        (1.0, at / red)
    } else if at < red + yellow {
        (1.0 - (at - red) / yellow / 2.0, 1.0)
    } else {
        let from = if yellow > 0.0 { 0.5 } else { 1.0 };
        (from - (at - red - yellow) / green.max(1.0) / 2.0, 1.0)
    };
    0xff00_0000 | ch(r) << 16 | ch(g) << 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Colour, Icons, Theme, text::tests::fonts};

    fn list(profile: &str, theme: &str, n: u32) -> Option<ListScreen> {
        let skin = Skin { theme: Theme::parse(theme), fonts: fonts()?, icons: Icons::default() };
        let profile = Rc::new(Profile::parse(profile).unwrap());
        let mut l = ListScreen::new(Rc::new(skin), profile, 1280, 720);
        l.set_rows((1..=n).map(row).collect());
        l.set_commands(
            "Watch",
            "Options",
            vec![
                Command::new("sort", "Sort").on(Colour::Green),
                Command::new("epg", "Guide").on(Colour::Red),
                Command::new("edit", "Edit"),
            ],
        );
        Some(l)
    }

    fn row(n: u32) -> Row {
        Row {
            number: n,
            name: format!("Channel {n}"),
            event: "Event".into(),
            progress: Some((n * 37 % 1000) as u16),
            ..Row::default()
        }
    }

    fn draw(l: &mut ListScreen, px: &mut [u32]) -> Option<Rect> {
        let mut c = Canvas::new(px, 1280, 720, 1280);
        l.draw(&mut c);
        c.take_damage()
    }

    /// Drawing the changes gives the same picture as drawing everything.
    #[test]
    fn changes_equal_a_full_drawing() {
        for theme in ["", "rounded_corners=1\nmenu_Head_gradient=1"] {
            let Some(mut l) = list(Profile::INFRARED, theme, 100) else {
                return;
            };
            let mut px = vec![0; 1280 * 720];
            draw(&mut l, &mut px);
            for a in [Action::Down, Action::Down, Action::Up, Action::PageDown, Action::Up, Action::Up, Action::Up] {
                l.on_action(a);
                draw(&mut l, &mut px);
            }
            for clock in ["09:59", "11:11", "20:00"] {
                l.set_clock(clock);
                draw(&mut l, &mut px);
            }
            let mut changed = row(3);
            changed.marked = true;
            l.set_row(2, changed);
            draw(&mut l, &mut px);
            let mut fresh = vec![0; 1280 * 720];
            l.invalidate();
            draw(&mut l, &mut fresh);
            assert!(px == fresh);
        }
    }

    #[test]
    fn a_move_changes_two_rows_only() {
        let Some(mut l) = list(Profile::INFRARED, "", 100) else {
            return;
        };
        let mut px = vec![0; 1280 * 720];
        assert!(draw(&mut l, &mut px).unwrap().h > 600);
        assert_eq!(draw(&mut l, &mut px), None);
        l.on_action(Action::Down);
        let d = draw(&mut l, &mut px).unwrap();
        assert_eq!(d.h, 2 * l.layout.row_height);
        assert_eq!(d.right(), l.layout.scrollbar.x);
    }

    #[test]
    fn moving_wraps_and_pages() {
        let Some(mut l) = list(Profile::INFRARED, "", 100) else {
            return;
        };
        l.on_action(Action::Up);
        assert_eq!(l.selected(), 99);
        l.on_action(Action::Down);
        assert_eq!(l.selected(), 0);
        l.on_action(Action::PageDown);
        assert_eq!(l.selected(), l.page_size());
        l.select(1000);
        assert_eq!(l.selected(), 99);
    }

    #[test]
    fn an_empty_list() {
        let Some(mut l) = list(Profile::INFRARED, "", 0) else {
            return;
        };
        let mut px = vec![0; 1280 * 720];
        for a in [Action::Up, Action::Down, Action::PageDown] {
            assert_eq!(l.on_action(a), Reply::Handled);
        }
        assert_eq!(l.on_action(Action::Confirm), Reply::Ignored);
        assert!(draw(&mut l, &mut px).is_some());
    }

    #[test]
    fn replies() {
        let Some(mut l) = list(Profile::INFRARED, "", 5) else {
            return;
        };
        let run = |n: &str| Action::Command(n.into());
        assert_eq!(l.on_action(run("red")), Reply::Run("epg".into()));
        assert_eq!(l.on_action(run("edit")), Reply::Run("edit".into()));
        assert_eq!(l.on_action(run("blue")), Reply::Ignored);
        assert_eq!(l.on_action(Action::Confirm), Reply::Chosen(0));
        assert_eq!(l.on_action(Action::Context), Reply::Options);
        assert_eq!(l.on_action(Action::Back), Reply::Close);
        assert_eq!(l.on_action(Action::Mute), Reply::Ignored);
    }

    #[test]
    fn hints_follow_the_device() {
        let Some(mut l) = list(Profile::INFRARED, "", 5) else {
            return;
        };
        let labels = |l: &ListScreen| l.hints().iter().map(|h| h.1.to_owned()).collect::<Vec<_>>();
        assert_eq!(labels(&l), ["Watch", "Guide", "Sort", "Options"]);
        l.set_profile(Rc::new(Profile::parse(Profile::DPAD).unwrap()));
        assert_eq!(labels(&l), ["Watch", "Options"]);
        assert_eq!(l.hints()[1].0, ["ok", "longpress"]);
    }

    #[test]
    fn other_sizes() {
        let Some(fonts) = fonts() else { return };
        let skin = Rc::new(Skin { theme: Theme::default(), fonts, icons: Icons::default() });
        let profile = Rc::new(Profile::default());
        for (w, h) in [(1920, 1080), (720, 576), (100, 50), (1, 1)] {
            let mut l = ListScreen::new(skin.clone(), profile.clone(), w, h);
            l.set_title("Title");
            l.set_clock("12:00");
            l.set_rows((1..50).map(row).collect());
            let mut px = vec![0; (w * h) as usize];
            l.draw(&mut Canvas::new(&mut px, w as usize, h as usize, w as usize));
        }
    }

    #[test]
    fn bar_colours() {
        assert_eq!(traffic_light(0.0, [10, 0, 0]), 0xffff_0000);
        assert_eq!(traffic_light(0.0, [0, 70, 100]), 0xffff_ff00);
        assert_eq!(traffic_light(1.0, [0, 70, 100]), 0xff00_ff00);
    }
}
