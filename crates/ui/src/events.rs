//! The programmes of a channel, one after the other, with what the selected one is about.

use crate::cursor::Cursor;
use crate::frame::{Around, Frame, Strip};
use crate::window::{Scale, draw_row_ground, draw_scrollbar};
use crate::{Action, Canvas, Command, Face, Profile, Rect, Reply, Screen, Skin, Text};
use std::rc::Rc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventRow {
    /// Day and time, perhaps with the channel.
    pub when: String,
    /// How long until it starts, if that is soon.
    pub soon: String,
    pub length: String,
    pub title: String,
    /// On now.
    pub marked: bool,
    /// Names of icons before the title.
    pub symbols: Vec<&'static str>,
}

struct Faces {
    when: Rc<Face>,
    small: Rc<Face>,
    title: Rc<Face>,
    about: Rc<Face>,
}

pub struct EventsScreen {
    frame: Frame,
    strip: Strip,
    faces: Faces,
    row_height: i32,
    rows: Vec<EventRow>,
    cursor: Cursor,
    /// Beside the list, if it is wanted.
    about_box: Option<Rect>,
    about: String,
    about_stale: bool,
}

impl EventsScreen {
    /// With `about` there is room for a text beside the list.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32), about: bool) -> Self {
        let s = Scale(size.1);
        let face = |text, bold| skin.face(s.0, text, bold);
        let faces = Faces {
            when: face(Text::EventTime, false),
            small: face(Text::EventSmall, false),
            title: face(Text::Event, true),
            about: face(Text::EventAbout, false),
        };
        let row_height = faces.when.height().max(faces.small.height()) + faces.title.height() + s.px(4);
        let frame = Frame::new(skin, profile, size, row_height, Strip::height(&faces.title, s));
        let strip = Strip::new(&frame, faces.title.clone(), s);
        let b = frame.body;
        let list_w = if about { b.w * 3 / 5 } else { b.w };
        let about_box = about.then(|| Rect::new(b.x + list_w, b.y, b.w - list_w, b.h));
        let cursor = Cursor::new((b.h / row_height) as usize);
        let (rows, about) = (Vec::new(), String::new());
        Self { frame, strip, faces, row_height, rows, cursor, about_box, about, about_stale: true }
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.frame.set_title(title.into());
    }

    pub fn set_clock(&mut self, clock: impl Into<String>) {
        self.frame.set_clock(clock.into());
    }

    /// The commands, and what the footer calls choosing and the options menu.
    pub fn set_commands(&mut self, confirm: impl Into<String>, options: impl Into<String>, commands: Vec<Command>) {
        self.frame.set_commands(confirm.into(), options.into(), commands);
    }

    pub fn commands(&self) -> &[Command] {
        self.frame.commands()
    }

    pub fn set_rows(&mut self, rows: Vec<EventRow>) {
        if rows.len() == self.rows.len() {
            for (i, (old, new)) in self.rows.iter().zip(&rows).enumerate() {
                if old != new {
                    self.cursor.touch(i);
                }
            }
        } else {
            self.cursor.set_len(rows.len());
        }
        self.rows = rows;
    }

    pub fn rows(&self) -> &[EventRow] {
        &self.rows
    }

    pub fn selected(&self) -> usize {
        self.cursor.selected()
    }

    pub fn select(&mut self, index: usize) {
        self.cursor.select(index);
    }

    /// The text about the selected programme.
    pub fn set_about(&mut self, about: impl Into<String>) {
        let about = about.into();
        self.about_stale |= about != self.about;
        self.about = about;
    }

    pub fn set_around(&mut self, around: Around) {
        self.strip.set(around);
    }

    fn list_box(&self) -> Rect {
        let b = self.frame.body;
        Rect { w: self.about_box.map_or(b.w, |about| about.x - b.x), ..b }
    }

    fn draw_list(&self, canvas: &mut Canvas) {
        let (skin, m, r) = (&self.frame.skin, &self.frame.m, self.list_box());
        canvas.fill(r, skin.theme.content[0]);
        for i in self.cursor.shown() {
            self.draw_row(canvas, i, false);
        }
        let (pages, page) = self.cursor.pages();
        let scrollbar = Rect::new(r.right() - m.scrollbar, r.y, m.scrollbar, r.h);
        draw_scrollbar(canvas, skin, m, scrollbar, pages, page);
    }

    fn draw_row(&self, canvas: &mut Canvas, index: usize, clear: bool) {
        let (skin, m, list) = (&self.frame.skin, &self.frame.m, self.list_box());
        let row = &self.rows[index];
        let y = list.y + (index - self.cursor.first()) as i32 * self.row_height;
        let r = Rect::new(list.x, y, list.w - m.scrollbar, self.row_height);
        let selected = index == self.cursor.selected();
        let text = draw_row_ground(canvas, &skin.theme, m, r, selected, row.marked, clear);

        let f = &self.faces;
        let title_h = f.title.height();
        let (upper, lower) = (r.h - title_h, r.bottom() - title_h);
        let (left, mut right) = (r.x + m.gap, r.right() - m.gap);
        let base = f.small.baseline(y, upper);
        for part in [&row.length, &row.soon] {
            let w = f.small.width(part);
            f.small.draw(canvas, right - w, base, w, part, text);
            right -= w + m.gap;
        }
        f.when.draw(canvas, left, f.when.baseline(y, upper), right - left, &row.when, text);
        let mut x = left;
        for icon in row.symbols.iter().filter_map(|name| skin.icons.get(name, m.icon)) {
            canvas.blit(&icon, x, lower + (title_h - icon.height()) / 2);
            x += icon.width() + m.small_gap;
        }
        f.title.draw(canvas, x, f.title.baseline(lower, title_h), r.right() - m.gap - x, &row.title, text);
    }

    fn draw_about(&self, canvas: &mut Canvas, r: Rect) {
        let (t, m, f) = (&self.frame.skin.theme, &self.frame.m, &self.faces.about);
        canvas.fill(r, t.content[0]);
        let (w, h) = (r.w - 2 * m.gap, f.height());
        let room = ((r.h - m.gap) / h).max(0) as usize;
        let lines = f.wrap(&self.about, w);
        let cut = lines.len() > room;
        for (i, line) in lines.iter().take(room).enumerate() {
            let y = r.y + m.small_gap + i as i32 * h;
            let used = f.draw(canvas, r.x + m.gap, f.baseline(y, h), w, line, t.content_text);
            if cut && i + 1 == room {
                f.draw(canvas, r.x + m.gap + used, f.baseline(y, h), w - used, " …", t.content_text);
            }
        }
    }
}

impl Screen for EventsScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        if self.cursor.follow(&action) {
            return Reply::Handled;
        }
        match action {
            Action::Confirm | Action::Info if !self.rows.is_empty() => Reply::Chosen(self.cursor.selected()),
            _ => self.frame.on_action(&action),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        self.frame.draw(canvas);
        self.strip.draw(canvas, &self.frame);
        match self.cursor.take_stale() {
            (true, _) => self.draw_list(canvas),
            (false, rows) => rows.into_iter().for_each(|i| self.draw_row(canvas, i, true)),
        }
        if std::mem::take(&mut self.about_stale)
            && let Some(r) = self.about_box
        {
            self.draw_about(canvas, r);
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.strip.invalidate();
        self.cursor.touch_all();
        self.about_stale = true;
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Icons, Theme, text::tests::fonts};

    fn events(theme: &str, n: usize) -> Option<EventsScreen> {
        let skin = Skin {
            theme: Theme::parse(theme).into(),
            fonts: fonts()?,
            icons: Icons::default(),
            pictures: Default::default(),
            style: Default::default(),
            colon_off: Default::default(),
        };
        let mut e = EventsScreen::new(Rc::new(skin), Rc::new(Profile::default()), (1280, 720), true);
        e.set_rows((0..n).map(row).collect());
        Some(e)
    }

    fn row(i: usize) -> EventRow {
        let symbols = if i.is_multiple_of(3) { vec!["marker_record"] } else { Vec::new() };
        let (when, length, title) = ("Mon, 20:15".into(), "[45 min]".into(), format!("Programme {i}"));
        EventRow { when, length, title, symbols, marked: i == 2, ..EventRow::default() }
    }

    #[test]
    fn changes_equal_a_full_drawing() {
        for theme in ["", "rounded_corners=1\nmenu_Head_gradient=1"] {
            let Some(mut e) = events(theme, 40) else { return };
            let draw = |e: &mut EventsScreen, px: &mut [u32]| e.draw(&mut Canvas::new(px, 1280, 720, 1280));
            let mut px = vec![0; 1280 * 720];
            draw(&mut e, &mut px);
            for (i, action) in [Action::Down, Action::Down, Action::PageDown, Action::Up].into_iter().enumerate() {
                assert_eq!(e.on_action(action), Reply::Handled);
                e.set_about("About it. ".repeat(20 * i));
                let progress = (i > 1).then_some(300);
                e.set_around(Around { left: "One".repeat(i), right: "Two".into(), ways: (i > 0, true), progress });
                e.set_clock(format!("20:1{i}"));
                draw(&mut e, &mut px);
            }
            let mut rows: Vec<_> = (0..40).map(row).collect();
            rows[e.selected()].symbols.push("marker_warning");
            e.set_rows(rows);
            draw(&mut e, &mut px);
            let mut fresh = vec![0; 1280 * 720];
            e.invalidate();
            draw(&mut e, &mut fresh);
            assert!(px == fresh);
        }
    }

    #[test]
    fn replies() {
        let Some(mut e) = events("", 3) else { return };
        e.on_action(Action::Down);
        assert_eq!(e.on_action(Action::Info), Reply::Chosen(1));
        assert_eq!(e.on_action(Action::Confirm), Reply::Chosen(1));
        assert_eq!(e.on_action(Action::Left), Reply::Ignored);
        assert_eq!(e.on_action(Action::Back), Reply::Close);
        e.set_rows(Vec::new());
        assert_eq!(e.on_action(Action::Confirm), Reply::Ignored);
    }
}
