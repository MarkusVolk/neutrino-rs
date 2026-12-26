//! A list in the looks of the old channel list.

use crate::bar::Bar;
use crate::cursor::Cursor;
use crate::frame::{Frame, Side};
use crate::window::{LINK, Scale, draw_framed, draw_link, draw_row_ground, draw_scrollbar};
use crate::{Action, Canvas, Command, Face, Profile, Rect, Reply, Screen, Skin, Text};
use std::ops::Range;
use std::path::PathBuf;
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
    /// The name of an icon before the name, on a plain list.
    pub lead: Option<&'static str>,
    /// Names of icons at the end.
    pub symbols: Vec<&'static str>,
}

/// What there is beside the rows.
#[derive(Clone, Copy, Debug)]
pub struct ListLook {
    /// More about the marked row, at the right.
    pub beside: bool,
    /// Above that a place for the video.
    pub video: bool,
    /// A box with three lines about it, below.
    pub below: bool,
    pub numbers: bool,
    /// The programme ends at the right, instead of following the name.
    pub event_right: bool,
    /// Icons stand in the place of the bars.
    pub icons: bool,
}

impl Default for ListLook {
    fn default() -> Self {
        Self { beside: false, video: false, below: false, numbers: true, event_right: false, icons: false }
    }
}

/// About the marked row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Beside {
    /// Times and titles.
    Events(Vec<(String, String)>),
    Text(String),
}

/// What lines begin and end with.
pub type Below = [(String, String); 3];

struct Panel {
    place: Rect,
    video: Option<Rect>,
    beside: Beside,
    stale: bool,
}

struct BelowBox {
    place: Rect,
    lines: Below,
    stale: bool,
}

struct Faces {
    name: Rc<Face>,
    event: Rc<Face>,
    number: Rc<Face>,
    small: Rc<Face>,
}

pub struct ListScreen {
    frame: Frame,
    faces: Faces,
    row_height: i32,
    bar: Option<Bar>,
    look: ListLook,
    panel: Option<Panel>,
    below: Option<BelowBox>,
    rows: Vec<Row>,
    cursor: Cursor,
    number_width: i32,
}

impl ListScreen {
    /// A list for a picture of this size.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32), look: ListLook) -> Self {
        let s = Scale(size.1);
        let face = |text, bold| skin.face(s.0, text, bold);
        let faces = Faces {
            name: face(Text::Channel, true),
            event: face(Text::ChannelEvent, false),
            number: face(Text::ChannelNumber, true),
            small: face(Text::ChannelAbout, false),
        };
        let row_height = faces.name.height().max(faces.event.height());
        let number = &faces.number;
        let width = number.width("00:00");
        let bar = Bar::new(&skin.theme, skin.theme.bar_in_lists, width, number.digit_height());
        let bar = bar.filter(|_| !look.icons);
        let (gap, below_h) = (s.px(6), 2 * faces.name.height() + faces.event.height() + s.px(8));
        let room = if look.below { gap + below_h } else { 0 };
        let mut frame = Frame::above(skin, profile, size, row_height, 0, room);
        let b = frame.body;
        let below = look.below.then(|| BelowBox {
            place: Rect::new(b.x, frame.bottom() + gap, b.w, below_h),
            lines: Below::default(),
            stale: true,
        });
        let panel = look.beside.then(|| {
            let place = Rect::new(b.x + b.w * 2 / 3, b.y, b.w - b.w * 2 / 3, b.h);
            let video = Rect::new(place.x, place.y, place.w, place.w * 9 / 16).inset(frame.m.small_gap);
            let video = Some(video).filter(|video| look.video && video.w > 0 && video.h < b.h / 2);
            Panel { place, video, beside: Beside::Text(String::new()), stale: true }
        });
        // what is left is for the rows
        frame.body.w -= panel.as_ref().map_or(0, |panel| panel.place.w);
        let cursor = Cursor::new((frame.body.h / row_height) as usize);
        Self { frame, faces, row_height, bar, look, panel, below, rows: Vec::new(), cursor, number_width: 0 }
    }

    /// One without programmes: an icon has the place of the bar.
    pub fn plain(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32)) -> Self {
        Self::new(skin, profile, size, ListLook { icons: true, ..ListLook::default() })
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.frame.set_title(title.into());
    }

    /// The logo of the marked row.
    pub fn set_logo(&mut self, logo: Option<(PathBuf, Side)>) {
        self.frame.set_logo(logo);
    }

    /// A picture was read.
    pub fn renew_logo(&mut self) {
        self.frame.renew_logo();
    }

    pub fn set_beside(&mut self, beside: Beside) {
        if let Some(panel) = self.panel.as_mut().filter(|panel| panel.beside != beside) {
            panel.beside = beside;
            panel.stale = true;
        }
    }

    pub fn set_below(&mut self, lines: Below) {
        if let Some(below) = self.below.as_mut().filter(|below| below.lines != lines) {
            below.lines = lines;
            below.stale = true;
        }
    }

    pub fn beside(&self) -> Option<&Beside> {
        self.panel.as_ref().map(|panel| &panel.beside)
    }

    pub fn below(&self) -> Option<&Below> {
        self.below.as_ref().map(|below| &below.lines)
    }

    /// The part left to the video.
    pub fn video(&self) -> Option<Rect> {
        self.panel.as_ref()?.video
    }

    /// Whether the next drawing leaves that part empty.
    pub fn is_video_stale(&self) -> bool {
        self.panel.as_ref().is_some_and(|panel| panel.stale)
    }

    /// The time as shown.
    pub fn set_clock(&mut self, clock: impl Into<String>) {
        self.frame.set_clock(clock.into());
    }

    /// The commands, and what the footer calls choosing and the options menu.
    pub fn set_commands(&mut self, confirm: impl Into<String>, options: impl Into<String>, commands: Vec<Command>) {
        self.frame.set_commands(confirm.into(), options.into(), commands);
    }

    pub fn title(&self) -> &str {
        self.frame.title()
    }

    pub fn commands(&self) -> &[Command] {
        self.frame.commands()
    }

    /// The viewer took another input device.
    pub fn set_profile(&mut self, profile: Rc<Profile>) {
        self.frame.set_profile(profile);
    }

    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.cursor.set_len(self.rows.len());
        self.measure_numbers();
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
            self.cursor.touch_all();
        }
        self.cursor.touch(index);
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn selected(&self) -> usize {
        self.cursor.selected()
    }

    /// The rows on the screen.
    pub fn shown(&self) -> Range<usize> {
        self.cursor.shown()
    }

    /// How many rows are shown at a time.
    pub fn page_size(&self) -> usize {
        self.cursor.page_size()
    }

    pub fn select(&mut self, index: usize) {
        self.cursor.select(index);
    }

    fn measure_numbers(&mut self) {
        let max = self.rows.iter().map(|r| r.number).max().unwrap_or(0);
        self.number_width = if self.look.numbers { self.faces.number.width(&max.to_string()) } else { 0 };
    }

    fn draw_body(&self, canvas: &mut Canvas) {
        let (skin, m, r) = (&self.frame.skin, &self.frame.m, self.frame.body);
        canvas.fill(r, skin.theme.content[0]);
        for i in self.cursor.shown() {
            self.draw_row(canvas, i, false);
        }
        let (pages, page) = self.cursor.pages();
        let scrollbar = Rect::new(r.right() - m.scrollbar, r.y, m.scrollbar, r.h);
        draw_scrollbar(canvas, skin, m, scrollbar, pages, page);
    }

    fn draw_row(&self, canvas: &mut Canvas, index: usize, clear: bool) {
        let (m, t, body) = (&self.frame.m, &self.frame.skin.theme, self.frame.body);
        let row = &self.rows[index];
        let y = body.y + (index - self.cursor.first()) as i32 * self.row_height;
        let r = Rect::new(body.x, y, body.w - m.scrollbar, self.row_height);

        let selected = index == self.cursor.selected();
        let mut text = draw_row_ground(canvas, t, m, r, selected, row.marked, clear);
        let mut event = if selected || row.marked { text } else { t.description_text };
        if row.dimmed {
            text = t.inactive_text;
            event = t.inactive_text;
        }

        let f = &self.faces;
        let mut x = r.x + m.gap;
        if self.look.numbers {
            let number = row.number.to_string();
            let number_x = x + self.number_width - f.number.width(&number);
            let base = f.number.baseline(y, r.h);
            f.number.draw(canvas, number_x, base, self.number_width, &number, text);
            x += self.number_width + m.gap;
        }
        if let Some(bar) = &self.bar {
            let done = row.progress.unwrap_or(0).min(1000);
            bar.draw(canvas, x, y + (r.h - bar.height()) / 2, done);
            x += bar.width() + m.gap;
        }
        let icons = &self.frame.skin.icons;
        if self.look.icons {
            if let Some(icon) = row.lead.and_then(|name| icons.get(name, m.icon)) {
                canvas.blit(&icon, x, y + (r.h - icon.height()) / 2);
            }
            x += m.icon + m.gap;
        }
        let mut end = r.right() - m.gap;
        for icon in row.symbols.iter().rev().filter_map(|name| icons.get(name, m.icon)) {
            end -= icon.width();
            canvas.blit(&icon, end, y + (r.h - icon.height()) / 2);
            end -= m.gap;
        }
        let base = f.name.baseline(y, r.h);
        x += f.name.draw(canvas, x, base, end - x, &row.name, text);
        if !row.event.is_empty() && x < end {
            let event_text = if self.look.event_right { row.event.clone() } else { format!(" - {}", row.event) };
            let base = f.event.baseline(y, r.h);
            if self.look.event_right {
                x = (end - f.event.width(&event_text)).max(x + m.gap);
            }
            f.event.draw(canvas, x, base, end - x, &event_text, event);
        }
    }
}

impl ListScreen {
    fn draw_panel(&self, canvas: &mut Canvas, panel: &Panel) {
        let (t, m, f, r) = (&self.frame.skin.theme, &self.frame.m, &self.faces.small, panel.place);
        canvas.fill(r, t.content[0]);
        let mut y = r.y + m.small_gap;
        if let Some(video) = panel.video {
            canvas.fill(video, 0);
            y = video.bottom() + m.small_gap;
        }
        let (x, w, h) = (r.x + m.gap, r.w - 2 * m.gap, f.height());
        let room = ((r.bottom() - y) / h).max(0) as usize;
        match &panel.beside {
            Beside::Events(events) => {
                let digit = (0..10).map(|d| f.width(&d.to_string())).max().unwrap_or(0);
                let time_w = digit * 4 + f.width(":") + m.small_gap;
                for (at, (time, title)) in events.iter().take(room).enumerate() {
                    let ink = t.event_ink(t.coloured_in_list, at > 0, t.content_text);
                    let base = f.baseline(y, h);
                    let used = if time.is_empty() { 0 } else { time_w };
                    f.draw(canvas, x, base, used, time, ink);
                    f.draw(canvas, x + used, base, w - used, title, ink);
                    y += h;
                }
            }
            Beside::Text(text) => {
                for line in f.wrap(text, w).iter().take(room) {
                    f.draw(canvas, x, f.baseline(y, h), w, line, t.content_text);
                    y += h;
                }
            }
        }
    }

    fn draw_below(&self, canvas: &mut Canvas, below: &BelowBox) {
        let (t, m, r) = (&self.frame.skin.theme, &self.frame.m, below.place);
        canvas.fill(r, 0);
        draw_framed(canvas, r, m.radius, t.content[6], t.content_dark[0]);
        let mut y = r.y + (r.h - 2 * self.faces.name.height() - self.faces.event.height()) / 2;
        for (at, (left, right)) in below.lines.iter().enumerate() {
            let f = if at == 1 { &self.faces.event } else { &self.faces.name };
            let small = &self.faces.event;
            let ink = t.event_ink(t.coloured_in_list, at == 2, t.content_text);
            let (x, end) = (r.x + m.gap, r.right() - m.gap - small.width(right));
            small.draw(canvas, end, small.baseline(y, f.height()), r.right() - end, right, ink);
            f.draw(canvas, x, f.baseline(y, f.height()), end - m.gap - x, left, ink);
            y += f.height();
        }
    }

    /// From the marked row to the box.
    fn draw_link(&self, canvas: &mut Canvas, below: &BelowBox) {
        if self.look.icons {
            return;
        }
        let (b, to) = (self.frame.body, below.place);
        let width = Scale(canvas.height() as i32).px(LINK);
        canvas.fill(Rect::new(b.x - width, b.y, width, to.bottom() - b.y), 0);
        if self.rows.is_empty() {
            return;
        }
        let row = (self.cursor.selected() - self.cursor.first()) as i32;
        let from = (b.y + row * self.row_height + self.row_height / 2, self.row_height / 2);
        let place = (to.y + to.h / 2, to.h - 2 * self.frame.m.radius);
        draw_link(canvas, b.x, from, place, self.frame.skin.theme.content[6]);
    }
}

impl Screen for ListScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        if self.cursor.follow(&action) {
            return Reply::Handled;
        }
        match action {
            Action::Confirm if !self.rows.is_empty() => Reply::Chosen(self.cursor.selected()),
            _ => self.frame.on_action(&action),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        self.frame.draw(canvas);
        let moved = match self.cursor.take_stale() {
            (true, _) => {
                self.draw_body(canvas);
                true
            }
            (false, rows) => {
                rows.iter().for_each(|i| self.draw_row(canvas, *i, true));
                !rows.is_empty()
            }
        };
        if let Some(panel) = self.panel.take_if(|panel| std::mem::take(&mut panel.stale)) {
            self.draw_panel(canvas, &panel);
            self.panel = Some(panel);
        }
        if let Some(mut below) = self.below.take() {
            if std::mem::take(&mut below.stale) {
                self.draw_below(canvas, &below);
            }
            if moved {
                self.draw_link(canvas, &below);
            }
            self.below = Some(below);
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.cursor.touch_all();
        self.panel.iter_mut().for_each(|panel| panel.stale = true);
        self.below.iter_mut().for_each(|below| below.stale = true);
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Colour, Icons, Theme, text::tests::fonts};

    const FULL: ListLook =
        ListLook { beside: true, video: true, below: true, numbers: true, event_right: true, icons: false };

    #[test]
    fn what_is_about_the_marked_row_follows_it() {
        let Some(plain) = list(Profile::INFRARED, "", 3) else { return };
        let (skin, profile) = (plain.frame.skin.clone(), Rc::new(Profile::default()));
        assert!(plain.video().is_none() && plain.below().is_none());
        for look in [FULL, ListLook { video: false, numbers: false, ..FULL }, ListLook { below: false, ..FULL }] {
            let mut l = ListScreen::new(skin.clone(), profile.clone(), (1280, 720), look);
            l.set_rows((1..=60).map(row).collect());
            let mut px = vec![1; 1280 * 720];
            draw(&mut l, &mut px);
            assert_eq!(l.video().is_some(), look.video);
            if let Some(video) = l.video() {
                assert_eq!(px[(video.y * 1280 + video.x) as usize], 0);
            }
            for n in 1..4 {
                l.on_action(Action::Down);
                l.set_beside(match n {
                    2 => Beside::Text("About it. ".repeat(200)),
                    n => Beside::Events(vec![("20:15".into(), "Title".into()); 9 * n]),
                });
                let line = |text: &str| (text.repeat(n), "since".to_owned());
                l.set_below([line("One"), line("Two"), line("Three")]);
                draw(&mut l, &mut px);
            }
            // what is the same is not drawn again
            l.set_below(l.below().cloned().unwrap_or_default());
            assert_eq!(draw(&mut l, &mut px), None);
            let mut fresh = vec![1; 1280 * 720];
            l.invalidate();
            draw(&mut l, &mut fresh);
            assert!(px == fresh);
        }
    }

    fn list(profile: &str, theme: &str, n: u32) -> Option<ListScreen> {
        let skin = Skin {
            theme: Theme::parse(theme).into(),
            fonts: fonts()?,
            icons: Icons::default(),
            pictures: Default::default(),
            style: Default::default(),
            colon_off: Default::default(),
        };
        let profile = Rc::new(Profile::parse(profile).unwrap());
        let mut l = ListScreen::new(Rc::new(skin), profile, (1280, 720), ListLook::default());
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
    fn a_plain_list_has_no_bars() {
        let Some(full) = list(Profile::INFRARED, "", 3) else { return };
        let (skin, profile) = (full.frame.skin.clone(), Rc::new(Profile::default()));
        let mut l = ListScreen::plain(skin, profile, (1280, 720));
        l.set_rows((1..=3).map(|n| Row { lead: Some("btn_checked"), symbols: vec!["marker_tv"], ..row(n) }).collect());
        let mut px = vec![0; 1280 * 720];
        draw(&mut l, &mut px);
        l.on_action(Action::Down);
        l.set_row(0, Row { lead: None, symbols: Vec::new(), ..row(1) });
        draw(&mut l, &mut px);
        let mut fresh = vec![0; 1280 * 720];
        l.invalidate();
        draw(&mut l, &mut fresh);
        assert!(l.bar.is_none() && px == fresh);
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
        assert_eq!(d.h, 2 * l.row_height);
        assert_eq!(d.right(), l.frame.body.right() - l.frame.m.scrollbar);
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
        let labels = |l: &ListScreen| l.frame.hints().iter().map(|h| h.1.to_owned()).collect::<Vec<_>>();
        assert_eq!(labels(&l), ["Watch", "Guide", "Sort", "Options"]);
        l.set_profile(Rc::new(Profile::parse(Profile::DPAD).unwrap()));
        assert_eq!(labels(&l), ["Watch", "Options"]);
        assert_eq!(l.frame.hints()[1].0, ["ok", "longpress"]);
        assert_eq!(l.on_action(Action::MainMenu), Reply::Ignored);
        let mut infrared = Profile::parse(Profile::INFRARED).unwrap();
        infrared.can_hold = false;
        l.set_profile(Rc::new(infrared));
        assert_eq!(l.frame.hints()[3].0, ["menu"]);
        assert_eq!(l.on_action(Action::MainMenu), Reply::Options);
    }

    #[test]
    fn other_sizes() {
        let Some(fonts) = fonts() else { return };
        let skin = Rc::new(Skin {
            theme: Theme::default().into(),
            fonts,
            icons: Icons::default(),
            pictures: Default::default(),
            style: Default::default(),
            colon_off: Default::default(),
        });
        let profile = Rc::new(Profile::default());
        for (w, h) in [(1920, 1080), (720, 576), (100, 50), (1, 1)] {
            let mut l = ListScreen::new(skin.clone(), profile.clone(), (w, h), FULL);
            l.set_title("Title");
            l.set_clock("12:00");
            l.set_rows((1..50).map(row).collect());
            let mut px = vec![0; (w * h) as usize];
            l.draw(&mut Canvas::new(&mut px, w as usize, h as usize, w as usize));
        }
    }
}
