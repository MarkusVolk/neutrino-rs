//! A list in the looks of the old channel list.

use crate::bar::Bar;
use crate::cursor::Cursor;
use crate::frame::Frame;
use crate::window::{Scale, draw_row_ground, draw_scrollbar};
use crate::{Action, Canvas, Command, Face, Profile, Rect, Reply, Screen, Skin};
use std::ops::Range;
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

struct Faces {
    name: Rc<Face>,
    event: Rc<Face>,
    number: Rc<Face>,
}

pub struct ListScreen {
    frame: Frame,
    faces: Faces,
    row_height: i32,
    bar: Option<Bar>,
    is_plain: bool,
    rows: Vec<Row>,
    cursor: Cursor,
    number_width: i32,
}

impl ListScreen {
    /// A list for a picture of this size.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, width: i32, height: i32) -> Self {
        let s = Scale(height);
        let face = |size, bold| skin.fonts.face(s.px(size), bold);
        let faces = Faces { name: face(20, true), event: face(20, false), number: face(14, true) };
        let row_height = faces.name.height().max(faces.event.height());
        let number = &faces.number;
        let bar = Bar::new(&skin.theme, skin.theme.bar_in_lists, number.width("00:00"), number.digit_height());
        let frame = Frame::new(skin, profile, (width, height), row_height, 0);
        let cursor = Cursor::new((frame.body.h / row_height) as usize);
        Self { frame, faces, row_height, bar, is_plain: false, rows: Vec::new(), cursor, number_width: 0 }
    }

    /// One without programmes: an icon has the place of the bar.
    pub fn plain(skin: Rc<Skin>, profile: Rc<Profile>, (width, height): (i32, i32)) -> Self {
        Self { bar: None, is_plain: true, ..Self::new(skin, profile, width, height) }
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.frame.set_title(title.into());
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
        self.number_width = self.faces.number.width(&max.to_string());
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
        let number = row.number.to_string();
        let number_x = x + self.number_width - f.number.width(&number);
        let base = f.number.baseline(y, r.h);
        f.number.draw(canvas, number_x, base, self.number_width, &number, text);
        x += self.number_width + m.gap;
        if let Some(bar) = &self.bar {
            let done = row.progress.unwrap_or(0).min(1000);
            bar.draw(canvas, x, y + (r.h - bar.height()) / 2, done);
            x += bar.width() + m.gap;
        }
        let icons = &self.frame.skin.icons;
        if self.is_plain {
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
            let event_text = format!(" - {}", row.event);
            let base = f.event.baseline(y, r.h);
            f.event.draw(canvas, x, base, end - x, &event_text, event);
        }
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
        match self.cursor.take_stale() {
            (true, _) => self.draw_body(canvas),
            (false, rows) => rows.into_iter().for_each(|i| self.draw_row(canvas, i, true)),
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.cursor.touch_all();
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Colour, Icons, Theme, text::tests::fonts};

    fn list(profile: &str, theme: &str, n: u32) -> Option<ListScreen> {
        let skin = Skin {
            theme: Theme::parse(theme).into(),
            fonts: fonts()?,
            icons: Icons::default(),
            pictures: Default::default(),
        };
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
    }

    #[test]
    fn other_sizes() {
        let Some(fonts) = fonts() else { return };
        let skin = Rc::new(Skin {
            theme: Theme::default().into(),
            fonts,
            icons: Icons::default(),
            pictures: Default::default(),
        });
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
}
