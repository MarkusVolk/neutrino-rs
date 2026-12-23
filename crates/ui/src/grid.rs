//! What several channels send, side by side on a line of time.

use crate::canvas::Paint;
use crate::cursor::Cursor;
use crate::frame::{Around, Frame, Strip};
use crate::window::{Scale, draw_scrollbar};
use crate::{Action, Canvas, Command, Corners, Face, Profile, Rect, Reply, Screen, Skin, Text};
use std::ops::Range;
use std::rc::Rc;

/// One programme. The times are seconds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridCell {
    pub start: i64,
    pub end: i64,
    pub title: String,
    /// The name of an icon before the title.
    pub symbol: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridRow {
    pub name: String,
    /// The channel that is on.
    pub marked: bool,
    /// By their start. Only the rows on the screen need them.
    pub cells: Vec<GridCell>,
}

/// The part of the time that is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
    pub now: i64,
    /// What stands above the rows, and where.
    pub marks: Vec<(i64, String)>,
}

pub struct GridScreen {
    frame: Frame,
    strip: Strip,
    face: Rc<Face>,
    small: Rc<Face>,
    row_height: i32,
    /// For the names of the channels.
    name_width: i32,
    rows: Vec<GridRow>,
    cursor: Cursor,
    span: Span,
    /// The programme at this time is the selected one.
    at: i64,
}

impl GridScreen {
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32)) -> Self {
        let s = Scale(size.1);
        let face = skin.face(s.0, Text::Event, false);
        let small = skin.face(s.0, Text::EventSmall, false);
        let row_height = face.height() + s.px(8);
        let frame = Frame::new(skin, profile, size, row_height, Strip::height(&face, s));
        let strip = Strip::new(&frame, face.clone(), s);
        // the first line has the times
        let cursor = Cursor::new((frame.body.h / row_height - 1).max(1) as usize);
        let name_width = frame.body.w / 5;
        Self {
            frame,
            strip,
            face,
            small,
            row_height,
            name_width,
            rows: Vec::new(),
            cursor,
            span: Span::default(),
            at: 0,
        }
    }

    pub fn title(&self) -> &str {
        self.frame.title()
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

    pub fn set_around(&mut self, around: Around) {
        self.strip.set(around);
    }

    /// Other channels.
    pub fn set_rows(&mut self, rows: Vec<GridRow>) {
        self.cursor.set_len(rows.len());
        self.rows = rows;
    }

    pub fn rows(&self) -> &[GridRow] {
        &self.rows
    }

    /// The rows on the screen.
    pub fn shown(&self) -> Range<usize> {
        self.cursor.shown()
    }

    pub fn set_cells(&mut self, row: usize, cells: Vec<GridCell>) {
        if let Some(row_of) = self.rows.get_mut(row).filter(|row| row.cells != cells) {
            row_of.cells = cells;
            self.cursor.touch(row);
        }
    }

    pub fn set_marked(&mut self, marked: Option<usize>) {
        for (at, row) in self.rows.iter_mut().enumerate() {
            if row.marked != (Some(at) == marked) {
                row.marked = !row.marked;
                self.cursor.touch(at);
            }
        }
    }

    pub fn span(&self) -> &Span {
        &self.span
    }

    pub fn set_span(&mut self, span: Span) {
        if span != self.span {
            self.span = span;
            self.cursor.touch_all();
        }
    }

    pub fn selected(&self) -> usize {
        self.cursor.selected()
    }

    pub fn select(&mut self, row: usize) {
        self.cursor.select(row);
    }

    pub fn time(&self) -> i64 {
        self.at
    }

    pub fn set_time(&mut self, at: i64) {
        if at != self.at {
            self.at = at;
            self.cursor.touch(self.cursor.selected());
        }
    }

    /// None in a gap.
    pub fn selected_cell(&self) -> Option<&GridCell> {
        let cells = &self.rows.get(self.cursor.selected())?.cells;
        cells.iter().find(|cell| cell.start <= self.at && self.at < cell.end)
    }

    fn times_box(&self) -> Rect {
        let b = self.frame.body;
        let x = b.x + self.name_width;
        Rect::new(x, b.y, b.right() - self.frame.m.scrollbar - x, b.h)
    }

    /// Where a time is, not beyond the edges.
    fn x_of(&self, time: i64) -> i32 {
        let r = self.times_box();
        let length = (self.span.to - self.span.from).max(1);
        r.x + ((time.clamp(self.span.from, self.span.to) - self.span.from) * i64::from(r.w) / length) as i32
    }

    fn draw_all(&self, canvas: &mut Canvas) {
        let (skin, m, b) = (&self.frame.skin, &self.frame.m, self.frame.body);
        let t = &skin.theme;
        canvas.fill(b, t.content[0]);
        canvas.fill(Rect { h: self.row_height, ..b }, t.content[1]);
        let end = self.times_box().right();
        let mut free = 0;
        for (time, text) in &self.span.marks {
            let (x, w) = (self.x_of(*time) + m.small_gap, self.small.width(text));
            if x >= free && x + w <= end {
                let base = self.small.baseline(b.y, self.row_height);
                self.small.draw(canvas, x, base, w, text, t.content_text);
                free = x + w + m.gap;
            }
        }
        self.cursor.shown().for_each(|row| self.draw_row(canvas, row));
        let (pages, page) = self.cursor.pages();
        let scrollbar = Rect::new(b.right() - m.scrollbar, b.y, m.scrollbar, b.h);
        draw_scrollbar(canvas, skin, m, scrollbar, pages, page);
    }

    fn draw_row(&self, canvas: &mut Canvas, index: usize) {
        let (skin, m, b) = (&self.frame.skin, &self.frame.m, self.frame.body);
        let (t, row) = (&skin.theme, &self.rows[index]);
        let y = b.y + (index - self.cursor.first() + 1) as i32 * self.row_height;
        let line = Rect::new(b.x, y, b.w - m.scrollbar, self.row_height);
        let is_selected = index == self.cursor.selected();
        canvas.fill(line, t.content[0]);
        let base = self.face.baseline(y, self.row_height);
        let write = |canvas: &mut Canvas, r: Rect, text: &str, symbol, ground: Option<u32>, ink| {
            if let Some(ground) = ground {
                canvas.fill_round(r, m.small_radius, Corners::ALL, Paint::from(ground));
            }
            canvas.clipped(r, |canvas| {
                let (mut x, end) = (r.x + m.small_gap, r.right() - m.small_gap);
                if let Some(icon) = symbol
                    && let Some(icon) = skin.icons.get(icon, m.icon.min(r.h))
                {
                    canvas.blit(&icon, x, r.y + (r.h - icon.height()) / 2);
                    x += icon.width() + m.small_gap;
                }
                if end > x {
                    self.face.draw(canvas, x, base, end - x, text, ink);
                }
            });
        };
        let name = Rect { w: self.name_width - 1, ..line };
        let ink = if row.marked { t.content_text_marked } else { t.content_text };
        write(canvas, name, &row.name, None, (row.marked || is_selected).then_some(t.content[1]), ink);
        for cell in row.cells.iter().filter(|cell| cell.end > self.span.from && cell.start < self.span.to) {
            let (left, right) = (self.x_of(cell.start), self.x_of(cell.end));
            let r = Rect::new(left, y + 1, (right - left - 1).max(1), self.row_height - 2);
            let is_on = cell.start <= self.span.now && self.span.now < cell.end;
            let (ground, ink) = match () {
                () if is_selected && cell.start <= self.at && self.at < cell.end => (t.selected[0], t.selected_text),
                () if is_on => (t.content[2], t.content_text_marked),
                () => (t.content[1], t.content_text),
            };
            write(canvas, r, &cell.title, cell.symbol, Some(ground), ink);
        }
        if (self.span.from..self.span.to).contains(&self.span.now) {
            canvas.fill(Rect::new(self.x_of(self.span.now), y, 1.max(m.small_gap / 4), self.row_height), t.bar_active);
        }
    }
}

impl Screen for GridScreen {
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
        self.strip.draw(canvas, &self.frame);
        match self.cursor.take_stale() {
            (true, _) => self.draw_all(canvas),
            (false, rows) => rows.into_iter().for_each(|row| self.draw_row(canvas, row)),
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.strip.invalidate();
        self.cursor.touch_all();
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    fn row(at: usize) -> GridRow {
        let cell = |n: i64| {
            let start = n * 1500 + at as i64 * 300;
            GridCell { start, end: start + 1500, title: format!("Programme {at} {n}"), symbol: None }
        };
        GridRow {
            name: format!("Channel {at}"),
            marked: at == 1,
            cells: (-1..6).filter(|n| *n != 2).map(cell).collect(),
        }
    }

    fn span(from: i64) -> Span {
        let marks = (0..4).map(|n| (from + n * 1800, format!("2{n}:00"))).collect();
        Span { from, to: from + 7200, now: 2000, marks }
    }

    #[test]
    fn changes_equal_a_full_drawing() {
        for skin in skins() {
            let mut grid = GridScreen::new(skin, Rc::new(Profile::default()), (1280, 720));
            grid.set_rows((0..60).map(row).collect());
            grid.set_span(span(0));
            grid.set_time(2000);
            let mut stage = Stage::new();
            stage.draw(&mut grid);
            for action in [Action::Down, Action::Down, Action::PageDown, Action::Up] {
                assert_eq!(grid.on_action(action), Reply::Handled);
                grid.set_time(grid.time() + 700);
                stage.draw(&mut grid);
            }
            stage.assert_fresh(&mut grid);
            grid.set_marked(Some(grid.selected()));
            grid.set_cells(grid.selected(), vec![GridCell { end: 9000, title: "Long".into(), ..GridCell::default() }]);
            stage.draw(&mut grid);
            stage.assert_fresh(&mut grid);
            grid.set_span(span(7200));
            stage.draw(&mut grid);
            stage.assert_fresh(&mut grid);
        }
    }

    #[test]
    fn the_programme_at_a_time() {
        let Some(skin) = skins().next() else { return };
        let mut grid = GridScreen::new(skin, Rc::new(Profile::default()), (1280, 720));
        assert_eq!(grid.on_action(Action::Confirm), Reply::Ignored);
        assert_eq!(grid.selected_cell(), None);
        grid.set_rows((0..3).map(row).collect());
        grid.set_span(span(0));
        grid.set_time(1500);
        assert_eq!(grid.selected_cell().unwrap().title, "Programme 0 1");
        grid.on_action(Action::Down);
        assert_eq!(grid.selected_cell().unwrap().title, "Programme 1 0");
        grid.set_time(3400);
        assert_eq!(grid.selected_cell(), None);
        assert_eq!(
            (grid.on_action(Action::Right), grid.on_action(Action::Confirm)),
            (Reply::Ignored, Reply::Chosen(1))
        );
    }
}
