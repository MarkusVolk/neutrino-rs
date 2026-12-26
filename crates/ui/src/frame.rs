//! What the screens that fill the picture have in common: a head with title and clock, and a footer with the keys.

use crate::bar::Bar;
use crate::canvas::Paint;
use crate::pictures::Known;
use crate::window::{Metrics, Scale, clear_corners, colour_icon, draw_clock, draw_head, icons_for};
use crate::{Action, Canvas, Command, Corners, Face, Profile, Rect, Reply, Skin, Text};
use std::path::PathBuf;
use std::rc::Rc;

/// Where a picture is in the head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

pub(crate) struct Frame {
    pub skin: Rc<Skin>,
    pub m: Metrics,
    /// For the contents.
    pub body: Rect,
    profile: Rc<Profile>,
    head: Rect,
    clock_place: Rect,
    logo: Option<(PathBuf, Side)>,
    foot: Rect,
    title_face: Rc<Face>,
    foot_face: Rc<Face>,
    title: String,
    clock: String,
    /// As it was drawn.
    colon_off: bool,
    confirm_label: String,
    options_label: String,
    commands: Vec<Command>,
    head_stale: bool,
    clock_stale: bool,
    foot_stale: bool,
}

impl Frame {
    /// The body is a multiple of `unit` high, with `strip` more below it for a `Strip`.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32), unit: i32, strip: i32) -> Self {
        Self::above(skin, profile, size, unit, strip, 0)
    }

    /// With so much room below all of it.
    pub fn above(
        skin: Rc<Skin>,
        profile: Rc<Profile>,
        (width, height): (i32, i32),
        unit: i32,
        strip: i32,
        below: i32,
    ) -> Self {
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let title_face = skin.face(height, Text::MenuTitle, true);
        let foot_face = skin.face(height, Text::Button, false);
        let windows = skin.style.get().windows;
        let w = width * windows.0 / 100 - 2 * s.px(16);
        let margin = (width - w) / 2;
        let head_h = title_face.height().max(s.px(39));
        let foot_h = (foot_face.height() + s.px(6)).max(m.icon + s.px(4));
        let room = height * windows.1 / 100 - head_h - foot_h - strip - below;
        let body_h = (room / unit).max(1) * unit;
        let head = Rect::new(margin, (height - head_h - foot_h - strip - below - body_h) / 2, w, head_h);
        let body = Rect::new(margin, head.bottom(), w, body_h);
        // digits differ in width, so a little more than the widest time
        let digit = (0..10).map(|d| title_face.width(&d.to_string())).max().unwrap_or(0);
        let clock_w = digit * 4 + title_face.width(":") + m.gap;
        Self {
            m,
            body,
            head,
            clock_place: Rect::new(head.right() - clock_w - m.gap / 2, head.y, clock_w + m.gap / 2, head_h),
            foot: Rect::new(margin, body.bottom() + strip, w, foot_h),
            logo: None,
            skin,
            profile,
            title_face,
            foot_face,
            title: String::new(),
            clock: String::new(),
            colon_off: false,
            confirm_label: String::new(),
            options_label: String::new(),
            commands: Vec::new(),
            head_stale: true,
            clock_stale: true,
            foot_stale: true,
        }
    }

    pub fn set_title(&mut self, title: String) {
        self.head_stale |= title != self.title;
        self.title = title;
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// A picture in the head, at the place it wants.
    pub fn set_logo(&mut self, logo: Option<(PathBuf, Side)>) {
        self.head_stale |= logo != self.logo;
        self.logo = logo;
    }

    /// Where the footer ends.
    pub fn bottom(&self) -> i32 {
        self.foot.bottom()
    }

    /// One may have come meanwhile.
    pub fn renew_logo(&mut self) {
        self.head_stale |= self.logo.is_some();
    }

    /// The time as shown. Only its place is drawn again.
    pub fn set_clock(&mut self, clock: String) {
        if clock != self.clock {
            // the title gets the room the clock leaves
            self.head_stale |= self.title_face.width(&clock) != self.title_face.width(&self.clock);
            self.clock_stale = true;
            self.clock = clock;
        }
    }

    /// The commands, and what the footer calls choosing and the options menu.
    pub fn set_commands(&mut self, confirm: String, options: String, commands: Vec<Command>) {
        self.foot_stale |= (&self.confirm_label, &self.commands) != (&confirm, &commands);
        self.confirm_label = confirm;
        self.options_label = options;
        self.commands = commands;
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// The viewer took another input device.
    pub fn set_profile(&mut self, profile: Rc<Profile>) {
        self.profile = profile;
        self.foot_stale = true;
    }

    /// What is the same on all these screens.
    pub fn on_action(&self, action: &Action) -> Reply {
        match action {
            Action::Back => Reply::Close,
            Action::Context if !self.commands.is_empty() => Reply::Options,
            Action::MainMenu if !self.commands.is_empty() && self.profile.menu_has_options() => Reply::Options,
            Action::Command(name) => {
                let command = self.commands.iter().find(|c| c.answers_to(name));
                command.map_or(Reply::Ignored, |c| Reply::Run(c.name.clone()))
            }
            _ => Reply::Ignored,
        }
    }

    pub fn invalidate(&mut self) {
        self.head_stale = true;
        self.foot_stale = true;
    }

    pub fn draw(&mut self, canvas: &mut Canvas) {
        let off = self.skin.colon_off.get();
        self.clock_stale |= std::mem::replace(&mut self.colon_off, off) != off;
        let (head, clock) = (std::mem::take(&mut self.head_stale), std::mem::take(&mut self.clock_stale));
        if head {
            self.draw_head(canvas);
        } else if clock {
            canvas.clipped(self.clock_place, |c| self.draw_head(c));
        }
        if std::mem::take(&mut self.foot_stale) {
            self.draw_foot(canvas);
        }
    }

    fn draw_head(&self, canvas: &mut Canvas) {
        let (m, t, f, r) = (&self.m, &self.skin.theme, &self.title_face, self.head);
        clear_corners(canvas, r, m.radius, true);
        draw_head(canvas, t, r, m.radius);
        let base = f.baseline(r.y, r.h);
        let clock = f.width(&self.clock);
        let clock_x = r.right() - m.gap - clock;
        let (mut x, mut end) = (r.x + m.gap, clock_x - m.gap);
        let logo = self.logo.as_ref().and_then(|(path, side)| {
            match self.skin.pictures.get(path, ((r.w / 5).max(1), (r.h - 2 * m.small_gap).max(1))) {
                Known::There(logo) => Some((logo, side)),
                Known::Not | Known::Unreadable => None,
            }
        });
        if let Some((logo, side)) = logo {
            let y = r.y + (r.h - logo.height()) / 2;
            let at = match side {
                Side::Left => {
                    x += logo.width() + m.gap;
                    r.x + m.gap
                }
                Side::Middle => {
                    end = r.x + (r.w - logo.width()) / 2 - m.gap;
                    end + m.gap
                }
                Side::Right => {
                    end -= logo.width() + m.gap;
                    end + m.gap
                }
            };
            canvas.blit(&logo, at, y);
        }
        f.draw(canvas, x, base, end - x, &self.title, t.head_text);
        draw_clock(canvas, f, (clock_x, base), &self.clock, self.colon_off, t.head_text);
    }

    /// Icons and label of each thing the footer tells.
    pub fn hints(&self) -> Vec<(Vec<&'static str>, &str)> {
        let mut hints = Vec::new();
        if !self.confirm_label.is_empty()
            && let Some(icons) = icons_for(&self.profile, &Action::Confirm)
        {
            hints.push((icons, self.confirm_label.as_str()));
        }
        let on_key = |c: &Command| c.colour.filter(|_| self.profile.has_colours);
        let mut coloured: Vec<_> = self.commands.iter().filter_map(|c| Some((on_key(c)?, c))).collect();
        coloured.sort_by_key(|(colour, _)| *colour);
        for (colour, c) in &coloured {
            hints.push((vec![colour_icon(*colour)], c.label.as_str()));
        }
        // the rest is in the options menu
        if coloured.len() < self.commands.len()
            && let Some(icons) =
                icons_for(&self.profile, &Action::Context).or_else(|| icons_for(&self.profile, &Action::MainMenu))
        {
            hints.push((icons, self.options_label.as_str()));
        }
        hints
    }

    fn draw_foot(&self, canvas: &mut Canvas) {
        let (m, t, f, r) = (&self.m, &self.skin.theme, &self.foot_face, self.foot);
        clear_corners(canvas, r, m.radius, false);
        let lines = t.foot_gradient.lines(t.foot[0], t.content[0], r.h);
        canvas.fill_round(r, m.radius, Corners::BOTTOM, Paint::Lines(&lines));

        let hints = self.hints();
        if hints.is_empty() {
            return;
        }
        let hints: Vec<_> = hints
            .into_iter()
            .map(|(icons, label)| {
                let icons = icons.iter().map(|n| {
                    let small = *n == "longpress";
                    let h = if small { m.icon / 2 } else { m.icon };
                    self.skin.icons.get(n, h)
                });
                let icons: Vec<_> = icons.flatten().collect();
                (icons, label, f.width(label))
            })
            .collect();
        let icons: i32 = hints.iter().flat_map(|h| &h.0).map(|i| i.width()).sum();
        let texts: i32 = hints.iter().map(|h| h.2).sum::<i32>().max(1);
        let n = hints.len() as i32;
        let free = r.w - 2 * m.gap - icons - n * m.small_gap;
        // too many: all labels get shorter by the same share
        let label_room = texts.min(free - (n - 1) * m.gap).max(0);
        let between = (free - label_room) / n;
        let mut x = r.x + m.gap + between / 2;
        for (icons, label, width) in hints {
            for i in icons {
                canvas.blit(&i, x, r.y + (r.h - i.height()) / 2);
                x += i.width();
            }
            x += m.small_gap;
            let room = width * label_room / texts;
            f.draw(canvas, x, f.baseline(r.y, r.h), room, label, t.foot_text);
            x += room + between;
        }
    }
}

/// What the strip between body and footer says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    pub left: String,
    pub right: String,
    /// Whether Left and Right lead anywhere.
    pub ways: (bool, bool),
    /// How much of the programme is over, in thousandths.
    pub progress: Option<u16>,
}

/// The strip that shows where Left and Right lead to.
pub(crate) struct Strip {
    place: Rect,
    face: Rc<Face>,
    bar: Option<Bar>,
    around: Around,
    stale: bool,
}

impl Strip {
    pub fn height(face: &Face, s: Scale) -> i32 {
        face.height() + s.px(6)
    }

    pub fn new(frame: &Frame, face: Rc<Face>, s: Scale) -> Self {
        let b = frame.body;
        let place = Rect::new(b.x, b.bottom(), b.w, Self::height(&face, s));
        let bar = Bar::new(&frame.skin.theme, frame.skin.theme.bar, (b.w / 10).max(1), (place.h - s.px(10)).max(1));
        Self { place, face, bar, around: Around::default(), stale: true }
    }

    pub fn set(&mut self, around: Around) {
        self.stale |= around != self.around;
        self.around = around;
    }

    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    pub fn draw(&mut self, canvas: &mut Canvas, frame: &Frame) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let (t, m, r, f) = (&frame.skin.theme, &frame.m, self.place, &self.face);
        let lines = t.foot_gradient.lines(t.foot[0], t.content[0], r.h);
        canvas.fill(r, Paint::Lines(&lines));
        for y in [r.y, r.bottom() - 1] {
            canvas.fill(Rect::new(r.x, y, r.w, 1), t.content[6]);
        }
        let room = r.w * 3 / 10 - 2 * m.gap - m.icon;
        let base = f.baseline(r.y, r.h);
        let icon_y = r.y + (r.h - m.icon) / 2;
        let Around { left, right, ways, .. } = &self.around;
        let icon = |name, way: bool| frame.skin.icons.get(name, m.icon).filter(|_| way);
        if let Some(i) = icon("left", ways.0) {
            canvas.blit(&i, r.x + m.gap, icon_y);
        }
        if let Some(i) = icon("right", ways.1) {
            canvas.blit(&i, r.right() - m.gap - i.width(), icon_y);
        }
        f.draw(canvas, r.x + 2 * m.gap + m.icon, base, room, left, t.head_text);
        let x = r.right() - 2 * m.gap - m.icon - f.width(right).min(room);
        f.draw(canvas, x, base, room, right, t.head_text);
        if let (Some(bar), Some(done)) = (&self.bar, self.around.progress) {
            let (x, y) = (r.x + (r.w - bar.width()) / 2, r.y + (r.h - bar.height()) / 2);
            bar.draw(canvas, x, y, done.min(1000));
        }
    }
}
