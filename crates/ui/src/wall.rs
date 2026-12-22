//! Covers on shelves.

use crate::frame::Frame;
use crate::pictures::Known;
use crate::window::Scale;
use crate::{Action, Canvas, Command, Corners, Face, Image, Profile, Rect, Reply, Screen, Skin};
use std::path::PathBuf;
use std::rc::Rc;

/// Shelves at a time.
const ROWS: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tile {
    pub caption: String,
    /// Below the caption.
    pub line: String,
    pub picture: Option<PathBuf>,
    /// The line at the foot while it is selected.
    pub info: String,
    /// The name of an icon on the picture.
    pub badge: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    pub title: String,
    pub tiles: Vec<Tile>,
}

struct Row {
    shelf: Shelf,
    first: usize,
    selected: usize,
}

/// A place on the screen as it was drawn.
#[derive(Clone, Debug, Default)]
struct Look {
    /// Shelf and tile.
    at: Option<(usize, usize)>,
    selected: bool,
    picture: Option<Rc<Image>>,
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        let same = match (&self.picture, &other.picture) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same && (self.at, self.selected) == (other.at, other.selected)
    }
}

struct Faces {
    title: Rc<Face>,
    caption: Rc<Face>,
    line: Rc<Face>,
}

pub struct WallScreen {
    frame: Frame,
    faces: Faces,
    /// Of a picture.
    tile: (i32, i32),
    /// Around the selected one.
    edge: i32,
    row_height: i32,
    per_row: usize,
    /// From one tile to the next.
    step: i32,
    /// Those without a tile are left out.
    rows: Vec<Row>,
    shelf: usize,
    first: usize,
    /// All rows are one shelf.
    grid: bool,
    empty: String,
    // --- as drawn ---
    all_stale: bool,
    looks: Vec<Look>,
    /// The shelf and where on it the viewer is.
    heads: [Option<(usize, String)>; ROWS],
    info: String,
}

impl WallScreen {
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32)) -> Self {
        let s = Scale(size.1);
        let face = |size, bold| skin.fonts.face(s.px(size), bold);
        let faces = Faces { title: face(20, true), caption: face(16, false), line: face(14, false) };
        let frame = Frame::new(skin, profile, size, 1, 0);
        let (b, gap, edge) = (frame.body, frame.m.gap, s.px(2));
        let row_height = (b.h - gap - faces.caption.height() - gap) / ROWS as i32;
        // the pictures stand upright as those of films and games do
        let texts = faces.title.height() + faces.caption.height() + faces.line.height();
        let w = ((row_height - texts - 2 * gap) * 2 / 3).max(1);
        let per_row = ((b.w - gap) / (w + gap)).max(1) as usize;
        Self {
            frame,
            faces,
            tile: (w, w * 3 / 2),
            edge,
            row_height,
            per_row,
            step: (b.w - 2 * gap - w) / (per_row as i32 - 1).max(1),
            rows: Vec::new(),
            shelf: 0,
            first: 0,
            grid: false,
            empty: String::new(),
            all_stale: true,
            looks: Vec::new(),
            heads: Default::default(),
            info: String::new(),
        }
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

    /// What is said without a tile.
    pub fn set_empty(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.all_stale |= self.rows.is_empty() && text != self.empty;
        self.empty = text;
    }

    /// Those with a tile, one after the other, and the selection on the first tile that is the `same`, by its number
    /// among all; it is looked for first on the shelf where the selection was before.
    pub fn set_shelves(&mut self, shelves: Vec<Shelf>, same: impl Fn(usize) -> bool) {
        self.grid = false;
        self.set_rows(shelves, same);
    }

    /// One shelf in as many rows as it takes.
    pub fn set_grid(&mut self, title: &str, tiles: &[Tile], same: impl Fn(usize) -> bool) {
        self.grid = true;
        let rows = tiles.chunks(self.per_row).enumerate();
        let title = |row| if row == 0 { title.to_owned() } else { String::new() };
        self.set_rows(rows.map(|(row, tiles)| Shelf { title: title(row), tiles: tiles.to_vec() }).collect(), same);
    }

    fn set_rows(&mut self, shelves: Vec<Shelf>, same: impl Fn(usize) -> bool) {
        let before = self.rows.get(self.shelf).map(|row| row.shelf.title.clone());
        let filled = shelves.into_iter().filter(|shelf| !shelf.tiles.is_empty());
        self.rows = filled.map(|shelf| Row { shelf, first: 0, selected: 0 }).collect();
        self.shelf = self.shelf.min(self.rows.len().saturating_sub(1));
        let (mut count, mut found) = (0, None);
        for (at, row) in self.rows.iter().enumerate() {
            let tile = (0..row.shelf.tiles.len()).find(|tile| same(count + tile));
            let better = found.is_none() || Some(&row.shelf.title) == before.as_ref();
            found = tile.filter(|_| better).map(|tile| (at, tile)).or(found);
            count += row.shelf.tiles.len();
        }
        if let Some((at, tile)) = found {
            self.shelf = at;
            self.rows[at].selected = tile;
        }
        self.keep_visible();
        self.all_stale = true;
    }

    /// All tiles with their shelves, in the order in which they are counted.
    pub fn tiles(&self) -> impl Iterator<Item = (&str, &Tile)> {
        self.rows.iter().flat_map(|row| row.shelf.tiles.iter().map(|tile| (row.shelf.title.as_str(), tile)))
    }

    /// Its picture is there now.
    pub fn set_picture(&mut self, index: usize, picture: PathBuf) {
        if let Some(tile) = self.rows.iter_mut().flat_map(|row| &mut row.shelf.tiles).nth(index) {
            tile.picture = Some(picture);
        }
    }

    /// None if there is no tile.
    pub fn selected(&self) -> Option<usize> {
        let before: usize = self.rows.iter().take(self.shelf).map(|row| row.shelf.tiles.len()).sum();
        self.rows.get(self.shelf).map(|row| before + row.selected)
    }

    pub fn select(&mut self, index: usize) {
        let mut left = index;
        for (at, row) in self.rows.iter_mut().enumerate() {
            if left < row.shelf.tiles.len() {
                row.selected = left;
                self.shelf = at;
                return self.keep_visible();
            }
            left -= row.shelf.tiles.len();
        }
    }

    fn keep_visible(&mut self) {
        self.first = self.first.clamp((self.shelf + 1).saturating_sub(ROWS), self.shelf);
        if let Some(row) = self.rows.get_mut(self.shelf) {
            row.first = row.first.clamp((row.selected + 1).saturating_sub(self.per_row), row.selected);
        }
    }

    fn follow(&mut self, action: &Action) -> bool {
        let last_row = self.rows.len().saturating_sub(1);
        if self.grid && self.follow_grid(action) {
            return true;
        }
        let Some(row) = self.rows.get_mut(self.shelf) else { return false };
        let last = row.shelf.tiles.len() - 1;
        match action {
            Action::Left => row.selected = row.selected.saturating_sub(1),
            Action::Right => row.selected = (row.selected + 1).min(last),
            Action::PageUp | Action::ChannelUp => row.selected = row.selected.saturating_sub(self.per_row),
            Action::PageDown | Action::ChannelDown => row.selected = (row.selected + self.per_row).min(last),
            Action::Up => self.shelf = self.shelf.saturating_sub(1),
            Action::Down => self.shelf = (self.shelf + 1).min(last_row),
            _ => return false,
        }
        self.keep_visible();
        true
    }

    /// Down and up stay in the column, left and right go on in the next row.
    fn follow_grid(&mut self, action: &Action) -> bool {
        let Some(at) = self.selected() else { return false };
        let last = self.rows.iter().map(|row| row.shelf.tiles.len()).sum::<usize>() - 1;
        let page = ROWS * self.per_row;
        let to = match action {
            Action::Left => at.saturating_sub(1),
            Action::Right => at + 1,
            Action::Up => at.checked_sub(self.per_row).unwrap_or(at),
            // the last row may be shorter
            Action::Down if self.shelf + 1 < self.rows.len() => at + self.per_row,
            Action::Down => at,
            Action::PageUp | Action::ChannelUp => at.saturating_sub(page),
            Action::PageDown | Action::ChannelDown => at + page,
            _ => return false,
        };
        self.select(to.min(last));
        true
    }

    // --- drawing ---

    fn row_top(&self, row: usize) -> i32 {
        self.frame.body.y + self.frame.m.gap + row as i32 * self.row_height
    }

    /// What is in the place, with its picture if that has come.
    fn look(&self, row: usize, column: usize) -> Look {
        let shelf = self.first + row;
        let Some(on) = self.rows.get(shelf) else { return Look::default() };
        let index = on.first + column;
        let Some(tile) = on.shelf.tiles.get(index) else { return Look::default() };
        let known = tile.picture.as_ref().map(|path| self.frame.skin.pictures.get(path, self.tile));
        let picture = if let Some(Known::There(image)) = known { Some(image) } else { None };
        Look { at: Some((shelf, index)), selected: shelf == self.shelf && index == on.selected, picture }
    }

    fn draw_tile(&self, canvas: &mut Canvas, (row, column): (usize, usize), look: &Look) {
        let (t, m, f, e) = (&self.frame.skin.theme, &self.frame.m, &self.faces, self.edge);
        let (w, h) = self.tile;
        let x = self.frame.body.x + m.gap + column as i32 * self.step;
        let y = self.row_top(row) + f.title.height() + m.small_gap;
        let texts = Rect::new(x - e, y + h + e, w + 2 * e, f.caption.height() + f.line.height());
        canvas.fill(Rect::new(x - e, y - e, w + 2 * e, texts.bottom() - y + e), t.content[0]);
        let Some((shelf, index)) = look.at else { return };
        let tile = &self.rows[shelf].shelf.tiles[index];
        if look.selected {
            canvas.fill(Rect::new(x - e, y - e, w + 2 * e, h + 2 * e), t.selected[0]);
            canvas.fill_round(texts, m.small_radius, Corners::ALL, t.selected[0]);
        }
        let place = Rect::new(x, y, w, h);
        let whole = look.picture.as_ref().is_some_and(|image| (image.width(), image.height()) == (w, h));
        // also below a picture, as parts of it may be transparent
        canvas.fill(place, if whole { t.content[0] } else { t.content[1] });
        match &look.picture {
            Some(image) => canvas.blit(image, x + (w - image.width()) / 2, y + (h - image.height()) / 2),
            None => {
                let room = w - 2 * m.small_gap;
                let lines = f.caption.wrap(&tile.caption, room);
                let high = f.caption.height();
                let shown = lines.len().min((h / high) as usize);
                let top = y + (h - shown as i32 * high) / 2;
                for (at, line) in lines.iter().take(shown).enumerate() {
                    let left = x + (w - f.caption.width(line).min(room)) / 2;
                    let base = f.caption.baseline(top + at as i32 * high, high);
                    f.caption.draw(canvas, left, base, room, line, t.content_text);
                }
            }
        }
        if let Some(icon) = tile.badge.and_then(|name| self.frame.skin.icons.get(name, m.icon)) {
            canvas.blit(&icon, x + m.small_gap, y + m.small_gap);
        }
        let colour = if look.selected { t.selected_text } else { t.content_text };
        let faint = if look.selected { t.selected_text } else { t.inactive_text };
        let below = texts.y + f.caption.height();
        f.caption.draw(canvas, x, f.caption.baseline(texts.y, f.caption.height()), w, &tile.caption, colour);
        f.line.draw(canvas, x, f.line.baseline(below, f.line.height()), w, &tile.line, faint);
    }

    /// The shelf of the row and, where not all of it is shown, how far the viewer is.
    fn head(&self, row: usize) -> Option<(usize, String)> {
        let at = self.first + row;
        let on = self.rows.get(at)?;
        let count = on.shelf.tiles.len();
        let wide = at == self.shelf && count > self.per_row;
        Some((at, if wide { format!("{}/{count}", on.selected + 1) } else { String::new() }))
    }

    fn draw_row_head(&self, canvas: &mut Canvas, row: usize, head: Option<&(usize, String)>) {
        let (t, gap, f, b) = (&self.frame.skin.theme, self.frame.m.gap, &self.faces.title, self.frame.body);
        let r = Rect::new(b.x, self.row_top(row), b.w, f.height());
        canvas.fill(r, t.content[0]);
        let Some((at, place)) = head else { return };
        let (base, wide) = (f.baseline(r.y, r.h), f.width(place));
        let room = r.w - 3 * gap - wide;
        f.draw(canvas, r.x + gap, base, room, &self.rows[*at].shelf.title, t.content_text);
        f.draw(canvas, r.right() - gap - wide, base, wide, place, t.inactive_text);
    }

    fn draw_info(&self, canvas: &mut Canvas) {
        let (gap, f, b) = (self.frame.m.gap, &self.faces.caption, self.frame.body);
        let t = &self.frame.skin.theme;
        let r = Rect::new(b.x, b.bottom() - gap - f.height(), b.w, f.height());
        canvas.fill(r, t.content[0]);
        f.draw(canvas, r.x + gap, f.baseline(r.y, r.h), r.w - 2 * gap, &self.info, t.content_text);
    }
}

impl Screen for WallScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        if self.follow(&action) {
            return Reply::Handled;
        }
        match (action, self.selected()) {
            (Action::Confirm, Some(index)) => Reply::Chosen(index),
            (action, _) => self.frame.on_action(&action),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        self.frame.draw(canvas);
        if std::mem::take(&mut self.all_stale) {
            let (t, b, f) = (&self.frame.skin.theme, self.frame.body, &self.faces.title);
            canvas.fill(b, t.content[0]);
            self.looks = vec![Look::default(); ROWS * self.per_row];
            self.heads = Default::default();
            self.info.clear();
            if self.rows.is_empty() {
                let gap = self.frame.m.gap;
                let base = f.baseline(b.y + gap, f.height());
                f.draw(canvas, b.x + gap, base, b.w - 2 * gap, &self.empty, t.inactive_text);
            }
        }
        for row in 0..ROWS {
            let head = self.head(row);
            if head != self.heads[row] {
                self.draw_row_head(canvas, row, head.as_ref());
                self.heads[row] = head;
            }
            for column in 0..self.per_row {
                let (look, at) = (self.look(row, column), row * self.per_row + column);
                if look != self.looks[at] {
                    self.draw_tile(canvas, (row, column), &look);
                    self.looks[at] = look;
                }
            }
        }
        let info = self.rows.get(self.shelf).map_or("", |row| &row.shelf.tiles[row.selected].info);
        if info != self.info {
            self.info = info.to_owned();
            self.draw_info(canvas);
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.all_stale = true;
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    fn wall(skin: Rc<Skin>) -> WallScreen {
        let mut wall = WallScreen::new(skin, Rc::new(Profile::default()), (1280, 720));
        let tile = |shelf: usize, i: usize| Tile {
            caption: format!("Tile {shelf} {i}"),
            line: format!("{i}"),
            picture: Some(format!("{shelf}/{i}").into()),
            info: format!("All about {i}"),
            badge: (i.is_multiple_of(4)).then_some("marker_record"),
        };
        let shelf = |(at, count): (usize, usize)| Shelf {
            title: format!("Shelf {at}"),
            tiles: (0..count).map(|i| tile(at, i)).collect(),
        };
        wall.set_shelves([3, 0, 20, 2].into_iter().enumerate().map(shelf).collect(), |_| false);
        wall
    }

    #[test]
    fn changes_equal_a_full_drawing() {
        for skin in skins() {
            let (mut w, mut stage) = (wall(skin.clone()), Stage::new());
            stage.draw(&mut w);
            let wanted = skin.pictures.next().unwrap();
            assert_eq!(wanted.path, PathBuf::from("0/0"));
            // one that is not as wide as the others, and partly transparent
            let (iw, ih) = (wanted.size.0 / 2, wanted.size.1);
            let pixels = (0..iw * ih).map(|i| if i % 3 == 0 { 0x8011_2233 } else { 0xffaa_bbcc }).collect();
            skin.pictures.put(wanted, Some(Image::new(iw as usize, ih as usize, pixels)));
            assert!(stage.draw(&mut w).is_some());
            assert!(stage.draw(&mut w).is_none());
            let ways =
                [Action::Right, Action::Down, Action::PageDown, Action::Right, Action::Down, Action::Up, Action::Up];
            for action in ways {
                assert_eq!(w.on_action(action), Reply::Handled);
                assert!(stage.draw(&mut w).is_some());
            }
            stage.assert_fresh(&mut w);
        }
    }

    #[test]
    fn each_shelf_keeps_its_place() {
        let Some(skin) = skins().next() else { return };
        let mut w = wall(skin);
        // no wrapping anywhere
        for action in [Action::Left, Action::Up, Action::Right, Action::Right, Action::Right] {
            w.on_action(action);
        }
        assert_eq!(w.selected(), Some(2));
        w.on_action(Action::Down);
        w.on_action(Action::PageDown);
        let per_row = w.per_row;
        assert_eq!(w.selected(), Some(3 + per_row));
        w.on_action(Action::Up);
        assert_eq!(w.on_action(Action::Confirm), Reply::Chosen(2));
        w.on_action(Action::Down);
        assert_eq!(w.selected(), Some(3 + per_row));
        assert_eq!(w.tiles().nth(3 + per_row).unwrap().0, "Shelf 2");
        w.select(24);
        assert_eq!((w.shelf, w.rows[2].selected), (2, 1));
        assert_eq!(w.on_action(Action::Back), Reply::Close);
    }

    #[test]
    fn one_shelf_in_rows() {
        let Some(skin) = skins().next() else { return };
        let mut w = wall(skin);
        let n = w.per_row;
        let tiles = vec![Tile::default(); 2 * n + 2];
        w.set_grid("All", &tiles, |tile| tile == n - 1);
        assert_eq!(w.rows.iter().map(|row| row.shelf.title.as_str()).collect::<Vec<_>>(), ["All", "", ""]);
        let mut to = |action| {
            w.on_action(action);
            w.selected().unwrap()
        };
        assert_eq!([to(Action::Right), to(Action::Left)], [n, n - 1]);
        // the last row has two
        assert_eq!([to(Action::Down), to(Action::Down), to(Action::Down)], [2 * n - 1, 2 * n + 1, 2 * n + 1]);
        assert_eq!([to(Action::Right), to(Action::Up), to(Action::PageUp), to(Action::Up)], [2 * n + 1, n + 1, 0, 0]);
    }

    #[test]
    fn stays_on_the_same_tile() {
        let Some(skin) = skins().next() else { return };
        let mut w = wall(skin);
        w.select(5);
        let tile = |name: &str| Tile { caption: name.into(), ..Tile::default() };
        let shelf = |title: &str, names: &[&str]| Shelf {
            title: title.into(),
            tiles: names.iter().map(|name| tile(name)).collect(),
        };
        let shelves = vec![shelf("Last", &["b"]), shelf("Shelf 2", &["a", "b"])];
        w.set_shelves(shelves.clone(), |tile| tile != 1);
        // the one on the shelf from before wins, though it is not the first
        assert_eq!(w.selected(), Some(2));
        w.set_shelves(shelves[..1].to_vec(), |_| true);
        assert_eq!(w.selected(), Some(0));
        w.set_shelves(Vec::new(), |_| true);
        assert_eq!((w.selected(), w.on_action(Action::Confirm)), (None, Reply::Ignored));
    }
}
