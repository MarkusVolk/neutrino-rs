//! A text input with keys on the screen, as the old one, but arrows, OK and Back are enough for all of it.

use crate::window::{Button, Metrics, Scale, Window, colour_icon, draw_framed};
use crate::{Action, Canvas, Colour, Face, Profile, Rect, Reply, Screen, Skin};
use std::rc::Rc;

const COLUMNS: usize = 14;
const ROWS: usize = 4;

struct Layout {
    name: &'static str,
    /// As the locale files are named.
    language: &'static str,
    /// Small letters and capitals.
    keys: [[&'static str; ROWS]; 2],
}

const LAYOUTS: &[Layout] = &[
    Layout {
        name: "QWERTY",
        language: "english",
        keys: [
            ["`1234567890-=§", "qwertyuiop[]{}", "asdfghjkl;'\\:\"", "zxcvbnm,./<>? "],
            ["~!@#$%^&*()_+§", "QWERTYUIOP{}{}", "ASDFGHJKL;'\\:\"", "ZXCVBNM,./<>? "],
        ],
    },
    Layout {
        name: "QWERTZ",
        language: "deutsch",
        keys: [
            ["°1234567890ß´@", "qwertzuiopü+~/", "asdfghjklöä#[]", "yxcvbnm,.-|<> "],
            ["^!\"§$%&/()=?`€", "QWERTZUIOPÜ*\\/", "ASDFGHJKLÖÄ'{}", "YXCVBNM;:_²³µ "],
        ],
    },
];

/// What the buttons below the keys do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Save,
    Backspace,
    Clear,
    Caps,
    Layout,
}

const EDITS: [Edit; 5] = [Edit::Save, Edit::Backspace, Edit::Clear, Edit::Caps, Edit::Layout];

impl Edit {
    fn colour(self) -> Option<Colour> {
        match self {
            Self::Save => Some(Colour::Red),
            Self::Clear => Some(Colour::Yellow),
            Self::Caps => Some(Colour::Blue),
            Self::Backspace | Self::Layout => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Text,
    Key(usize, usize),
    Button(usize),
}

#[derive(Default)]
struct Stale {
    all: bool,
    text: bool,
    keys: bool,
    spots: Vec<Focus>,
}

pub struct InputScreen {
    skin: Rc<Skin>,
    profile: Rc<Profile>,
    window: Window,
    cell_face: Rc<Face>,
    key_face: Rc<Face>,
    button_face: Rc<Face>,
    /// Of the first cell, key and button, and how far it is to the next.
    cell: Rect,
    key: Rect,
    button: Rect,
    cells: usize,
    space: i32,
    layout: usize,
    caps: bool,
    before: String,
    text: Vec<char>,
    cursor: usize,
    focus: Focus,
    /// Nobody is to read along.
    masked: bool,
    stale: Stale,
}

impl InputScreen {
    /// The keys are laid out as the language has them, where that is known.
    pub fn new(
        skin: Rc<Skin>,
        profile: Rc<Profile>,
        (width, height): (i32, i32),
        title: impl Into<String>,
        text: impl Into<String>,
        language: &str,
    ) -> Self {
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let cell_face = skin.fonts.face(s.px(20), true);
        let key_face = skin.fonts.face(s.px(30), true);
        let button_face = skin.fonts.face(s.px(14), false);
        let (edge, space) = (s.px(20), s.px(4));
        let columns = COLUMNS as i32;
        let spaces = (columns - 1) * space;

        let room = width - m.shadow - 2 * m.gap;
        let key_w = (key_face.width("M") + s.px(20)).min((room - 2 * edge - spaces) / columns);
        let key_h = key_face.height() + s.px(10);
        let keys_w = columns * key_w + spaces;
        let (cell_w, cell_h) = (cell_face.width("M") + 2, cell_face.height() + 2);
        let cells = (keys_w / cell_w).max(1);
        let button_h = button_face.height().max(m.icon) + 2 * m.small_gap;
        let button_w = (keys_w - (EDITS.len() as i32 - 1) * space) / EDITS.len() as i32;

        let keys_h = ROWS as i32 * (key_h + space);
        let body = (keys_w + 2 * edge, cell_h + keys_h + button_h + 4 * edge);
        let window = Window::new(&skin, s, title.into(), "edit", body, room);
        let outer = window.outer();
        let window = window.at((width - outer.w) / 2, (height - outer.h) / 2);
        let b = window.body;
        let (x, y) = (b.x + (b.w - keys_w) / 2, b.y + edge);
        let key_y = y + cell_h + edge;
        let before = text.into();
        let text: Vec<char> = before.chars().collect();
        Self {
            skin,
            profile,
            cell: Rect::new(b.x + (b.w - cells * cell_w) / 2, y, cell_w, cell_h),
            key: Rect::new(x, key_y, key_w, key_h),
            button: Rect::new(x, key_y + keys_h - space + edge, button_w, button_h),
            window,
            cell_face,
            key_face,
            button_face,
            cells: cells as usize,
            space,
            layout: LAYOUTS.iter().position(|l| l.language == language).unwrap_or(0),
            caps: false,
            before,
            cursor: text.len(),
            text,
            focus: Focus::Text,
            masked: false,
            stale: Stale { all: true, ..Stale::default() },
        }
    }

    /// Whether there are keys for this language.
    pub fn has_keyboard(language: &str) -> bool {
        LAYOUTS.iter().any(|layout| layout.language == language)
    }

    /// The language its keys are for.
    pub fn keyboard(&self) -> &'static str {
        LAYOUTS[self.layout].language
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn title(&self) -> &str {
        self.window.title()
    }

    pub fn set_text(&mut self, text: &str) {
        self.text = text.chars().collect();
        self.cursor = self.text.len();
        self.stale.all = true;
    }

    /// Shows stars instead of the letters.
    pub fn mask(&mut self) {
        self.masked = true;
    }

    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Leaving would lose something.
    pub fn changed(&self) -> bool {
        self.text() != self.before
    }

    fn glyph(&self, row: usize, column: usize) -> Option<char> {
        LAYOUTS[self.layout].keys[usize::from(self.caps)][row].chars().nth(column)
    }

    fn move_to(&mut self, focus: Focus) {
        self.stale.spots.extend([self.focus, focus]);
        self.focus = focus;
    }

    fn vertical(&mut self, down: bool) {
        let from_button = |b: usize| (b * COLUMNS + COLUMNS / 2) / EDITS.len();
        let to_button = |c: usize| c * EDITS.len() / COLUMNS;
        self.move_to(match (self.focus, down) {
            (Focus::Text, true) => Focus::Key(0, 0),
            (Focus::Text, false) => Focus::Button(0),
            (Focus::Key(r, c), true) if r + 1 < ROWS => Focus::Key(r + 1, c),
            (Focus::Key(_, c), true) => Focus::Button(to_button(c)),
            (Focus::Key(0, _), false) | (Focus::Button(_), true) => Focus::Text,
            (Focus::Key(r, c), false) => Focus::Key(r - 1, c),
            (Focus::Button(b), false) => Focus::Key(ROWS - 1, from_button(b)),
        });
    }

    fn horizontal(&mut self, right: bool) {
        let step = |at: usize, n: usize| (at + if right { 1 } else { n - 1 }) % n;
        match self.focus {
            Focus::Text => {
                self.cursor = step(self.cursor, self.text.len() + 1);
                self.stale.text = true;
            }
            Focus::Key(r, c) => self.move_to(Focus::Key(r, step(c, COLUMNS))),
            Focus::Button(b) => self.move_to(Focus::Button(step(b, EDITS.len()))),
        }
    }

    fn insert(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += 1;
        self.stale.text = true;
    }

    fn edit(&mut self, edit: Edit) -> Reply {
        match edit {
            Edit::Save => return Reply::Chosen(0),
            Edit::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.text.remove(self.cursor);
                    self.stale.text = true;
                }
            }
            Edit::Clear => {
                self.text.clear();
                self.cursor = 0;
                self.stale.text = true;
            }
            Edit::Caps => {
                self.caps = !self.caps;
                self.stale.keys = true;
            }
            Edit::Layout => {
                self.layout = (self.layout + 1) % LAYOUTS.len();
                self.stale.keys = true;
                // its button names the layout
                self.stale.spots.push(Focus::Button(EDITS.len() - 1));
            }
        }
        Reply::Handled
    }

    fn confirm(&mut self) -> Reply {
        match self.focus {
            Focus::Text => return Reply::Chosen(0),
            Focus::Key(row, column) => {
                if let Some(c) = self.glyph(row, column) {
                    self.insert(c);
                }
            }
            Focus::Button(b) => return self.edit(EDITS[b]),
        }
        Reply::Handled
    }

    fn draw_text(&self, canvas: &mut Canvas) {
        let t = &self.skin.theme;
        let f = &self.cell_face;
        // a text longer than the line moves under the cursor
        let first = (self.cursor + 1).saturating_sub(self.cells);
        for i in 0..self.cells {
            let at = first + i;
            let r = self.cell.moved(i as i32 * self.cell.w, 0);
            // without the focus the place of the next character still shows, but less
            let (ground, text) = match (at == self.cursor, self.focus == Focus::Text) {
                (true, true) => (t.selected[0], t.selected_text),
                (true, false) => (t.content[1], t.content_text),
                _ => (t.content[0], t.content_text),
            };
            draw_framed(canvas, r, 0, t.content[2], ground);
            if let Some(c) = self.text.get(at) {
                let c = if self.masked { '*' } else { *c };
                self.draw_centred(canvas, f, r, c, text);
            }
        }
    }

    fn draw_centred(&self, canvas: &mut Canvas, f: &Face, r: Rect, c: char, colour: u32) {
        let c = c.to_string();
        let w = f.width(&c);
        canvas.clipped(r, |canvas| f.draw(canvas, r.x + (r.w - w) / 2, f.baseline(r.y, r.h), w, &c, colour));
    }

    fn draw_key(&self, canvas: &mut Canvas, row: usize, column: usize) {
        let t = &self.skin.theme;
        let r = self.key.moved(column as i32 * (self.key.w + self.space), row as i32 * (self.key.h + self.space));
        let (ground, text) = if self.focus == Focus::Key(row, column) {
            (t.selected[0], t.selected_text)
        } else {
            (t.content[0], t.content_text)
        };
        canvas.fill(r, t.content[0]);
        draw_framed(canvas, r, self.window.m.small_radius, t.content[6], ground);
        if let Some(c) = self.glyph(row, column) {
            self.draw_centred(canvas, &self.key_face, r, c, text);
        }
    }

    fn draw_button(&self, canvas: &mut Canvas, index: usize) {
        let edit = EDITS[index];
        let label = match edit {
            Edit::Save => "Save",
            Edit::Backspace => "Backspace",
            Edit::Clear => "Clear all",
            Edit::Caps => "Upper/lower",
            Edit::Layout => LAYOUTS[self.layout].name,
        };
        let icon = edit.colour().filter(|_| self.profile.has_colours).map(colour_icon);
        let r = self.button.moved(index as i32 * (self.button.w + self.space), 0);
        canvas.fill(r, self.skin.theme.content[0]);
        let focused = self.focus == Focus::Button(index);
        let button = Button { label: label.into(), icon };
        button.draw(canvas, &self.skin, &self.button_face, &self.window.m, r, focused);
    }

    fn draw_spot(&self, canvas: &mut Canvas, spot: Focus) {
        match spot {
            Focus::Text => self.draw_text(canvas),
            Focus::Key(row, column) => self.draw_key(canvas, row, column),
            Focus::Button(b) => self.draw_button(canvas, b),
        }
    }
}

impl Screen for InputScreen {
    /// `Chosen` means that the text is to be taken.
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Up => self.vertical(false),
            Action::Down => self.vertical(true),
            Action::Left => self.horizontal(false),
            Action::Right => self.horizontal(true),
            Action::Confirm => return self.confirm(),
            Action::Back => return Reply::Close,
            Action::SeekBack => return self.edit(Edit::Backspace),
            Action::MainMenu => return self.edit(Edit::Layout),
            Action::Digit(d) => self.insert(char::from(b'0' + d.min(9))),
            Action::Text(c) => {
                // who types confirms with Enter, not with the key that is selected on the screen
                if self.focus != Focus::Text {
                    self.move_to(Focus::Text);
                }
                self.insert(c);
            }
            Action::Command(name) if name == "backspace" => return self.edit(Edit::Backspace),
            Action::Command(name) => {
                let named = |e: &Edit| e.colour().is_some_and(|c| c.name() == name);
                return EDITS.into_iter().find(named).map_or(Reply::Ignored, |e| self.edit(e));
            }
            _ => return Reply::Ignored,
        }
        Reply::Handled
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let stale = std::mem::take(&mut self.stale);
        if stale.all {
            self.window.draw(canvas, &self.skin.theme);
            (0..EDITS.len()).for_each(|b| self.draw_button(canvas, b));
        }
        if stale.all || stale.text {
            self.draw_text(canvas);
        }
        if stale.all || stale.keys {
            for row in 0..ROWS {
                (0..COLUMNS).for_each(|column| self.draw_key(canvas, row, column));
            }
        }
        if !stale.all {
            stale.spots.into_iter().for_each(|s| self.draw_spot(canvas, s));
        }
    }

    fn invalidate(&mut self) {
        self.stale.all = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};
    use Action::*;

    fn input(skin: &Rc<Skin>, text: &str) -> InputScreen {
        let profile = Rc::new(Profile::parse(Profile::INFRARED).unwrap());
        InputScreen::new(skin.clone(), profile, (1280, 720), "Address", text, "deutsch")
    }

    fn act(i: &mut InputScreen, actions: impl IntoIterator<Item = Action>) {
        for a in actions {
            assert_eq!(i.on_action(a), Reply::Handled);
        }
    }

    #[test]
    fn layouts_are_complete() {
        for l in LAYOUTS {
            for row in l.keys.iter().flatten() {
                assert_eq!(row.chars().count(), COLUMNS, "{row}");
            }
        }
    }

    #[test]
    fn changes_equal_a_full_drawing() {
        let red = |c: &str| Command(c.into());
        for skin in skins() {
            let mut i = input(&skin, "some text");
            let mut stage = Stage::new();
            stage.draw(&mut i);
            let walk = [Left, Left, Digit(7), Down, Confirm, Right, Down, Confirm, Down, Down, Down, Right, Confirm];
            let more = [red("blue"), MainMenu, Up, Confirm, Up, SeekBack, Text('x'), red("yellow"), Up, Left, Down];
            for a in walk.into_iter().chain(more) {
                i.on_action(a);
                stage.draw(&mut i);
                stage.assert_fresh(&mut i);
            }
            for _ in 0..60 {
                i.on_action(Text('m'));
            }
            act(&mut i, [Left, Left]);
            stage.draw(&mut i);
            stage.assert_fresh(&mut i);
        }
    }

    /// Nothing but a cross, OK and Back.
    #[test]
    fn a_small_remote_reaches_everything() {
        let Some(skin) = skins().next() else { return };
        let mut i = input(&skin, "ab");
        assert_eq!(i.on_action(Back), Reply::Close);
        assert!(!i.changed());
        // q, then the button below for deleting it and the one beside it for everything
        act(&mut i, [Down, Down, Confirm]);
        assert_eq!((i.text().as_str(), i.changed()), ("abq", true));
        act(&mut i, [Down, Down, Down, Right, Confirm]);
        assert_eq!(i.text(), "ab");
        act(&mut i, [Right, Confirm]);
        assert_eq!(i.text(), "");
        // capitals and the other layout
        act(&mut i, [Right, Confirm, Up, Up, Up, Up]);
        assert_eq!(i.focus, Focus::Key(0, 9));
        act(&mut i, [Confirm]);
        assert_eq!(i.text(), ")");
        act(&mut i, [Up, Up, Left, Confirm, Down, Down, Confirm]);
        assert_eq!(i.text(), ")~");
        act(&mut i, [Up, Up]);
        assert_eq!(i.focus, Focus::Button(0));
        assert_eq!(i.on_action(Confirm), Reply::Chosen(0));
        i.on_action(Down);
        assert_eq!(i.on_action(Confirm), Reply::Chosen(0));
    }

    #[test]
    fn typing_goes_in_at_the_cursor() {
        let Some(skin) = skins().next() else { return };
        let mut i = input(&skin, "Grße");
        act(&mut i, [Left, Left, Text('ö'), Digit(1), SeekBack]);
        assert_eq!(i.text(), "Größe");
        act(&mut i, [Right, Right, Right]);
        // around the end
        assert_eq!(i.cursor, 0);
        act(&mut i, [Command("backspace".into())]);
        assert_eq!(i.text(), "Größe");
        assert_eq!(i.on_action(VolumeUp), Reply::Ignored);
        assert_eq!(i.on_action(Command("green".into())), Reply::Ignored);
        assert_eq!(i.on_action(Command("red".into())), Reply::Chosen(0));
    }

    #[test]
    fn long_texts_stay_whole() {
        let Some(skin) = skins().next() else { return };
        let long = "https://example.org/".repeat(20);
        let mut i = input(&skin, &long);
        Stage::new().draw(&mut i);
        act(&mut i, [Left, SeekBack]);
        assert_eq!(i.text().len(), long.len() - 1);
    }

    #[test]
    fn other_sizes() {
        let Some(skin) = skins().next() else { return };
        for (w, h) in [(1920, 1080), (720, 576), (100, 50), (1, 1)] {
            let profile = Rc::new(Profile::default());
            let mut i = InputScreen::new(skin.clone(), profile, (w, h), "Title", "text", "");
            let mut px = vec![0; (w * h) as usize];
            i.draw(&mut Canvas::new(&mut px, w as usize, h as usize, w as usize));
        }
    }
}
