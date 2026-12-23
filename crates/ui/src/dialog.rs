//! A text in a window of its own: a message with buttons, or a hint without.

use crate::window::{Button, Metrics, Scale, Window, colour_icon, draw_scrollbar};
use crate::{Action, Canvas, Colour, Face, Profile, Rect, Reply, Screen, Skin, Text};
use std::ops::Range;
use std::rc::Rc;

/// An answer to a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub label: String,
    /// The coloured key that gives it.
    pub colour: Option<Colour>,
    /// Back gives it.
    pub leaves: bool,
}

impl Answer {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), colour: None, leaves: false }
    }

    pub fn on(self, colour: Colour) -> Self {
        Self { colour: Some(colour), ..self }
    }

    pub fn leaving(self) -> Self {
        Self { leaves: true, ..self }
    }

    fn icon(&self, profile: &Profile) -> Option<&'static str> {
        match self.colour {
            Some(c) => profile.has_colours.then(|| colour_icon(c)),
            None if self.leaves => profile.has_back.then_some("home"),
            None => Some("ok"),
        }
    }
}

#[derive(Default)]
struct Stale {
    all: bool,
    text: bool,
    buttons: bool,
}

pub struct DialogScreen {
    skin: Rc<Skin>,
    window: Window,
    text_face: Rc<Face>,
    button_face: Rc<Face>,
    text: String,
    lines: Vec<String>,
    text_box: Rect,
    /// How many lines are shown, and the first of them.
    page: usize,
    top: usize,
    answers: Vec<Answer>,
    buttons: Vec<(Button, Rect)>,
    selected: usize,
    stale: Stale,
}

impl DialogScreen {
    /// A text without answers; it goes when the caller takes it away.
    pub fn hint(skin: Rc<Skin>, size: (i32, i32), title: impl Into<String>, text: impl Into<String>) -> Self {
        Self::message(skin, &Profile::default(), size, title, text, Vec::new(), 0)
    }

    /// `selected` is the answer that OK gives at first.
    pub fn message(
        skin: Rc<Skin>,
        profile: &Profile,
        (width, height): (i32, i32),
        title: impl Into<String>,
        text: impl Into<String>,
        answers: Vec<Answer>,
        selected: usize,
    ) -> Self {
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let text_face = skin.face(s.0, Text::Message, false);
        let button_face = skin.face(s.0, Text::Button, false);
        let (title, text) = (title.into(), text.into());
        let edge = m.gap.max(m.radius);
        let max = width - m.shadow - 2 * m.gap;

        let labelled = |a: &Answer| Button { label: a.label.clone(), icon: a.icon(profile) };
        let buttons: Vec<_> = answers.iter().map(labelled).collect();
        let (n, button_h) = (buttons.len() as i32, button_face.height().max(m.icon) + 2 * m.small_gap);
        let widest = buttons.iter().map(|b| b.width(&skin.icons, &button_face, &m)).max().unwrap_or(0);
        let all_buttons = |w| n * w + (n - 1).max(0) * m.small_gap + 2 * edge;
        let button_w = widest.max(s.px(125));
        let foot = if n > 0 { button_h + edge } else { 0 };

        let title_h = if title.is_empty() { 0 } else { Window::head_height(&skin, s) };
        let widest_line = text.lines().map(|l| text_face.width(l)).max().unwrap_or(0) + 2 * edge;
        let w = widest_line.max(all_buttons(button_w)).max(s.px(320)).min(max);
        let line_h = text_face.height();
        let room = (s.px(520) - title_h - 2 * edge - foot).max(line_h);
        let page = (room / line_h) as usize;
        let mut lines = text_face.wrap(&text, w - 2 * edge);
        if lines.len() > page {
            lines = text_face.wrap(&text, w - 2 * edge - m.scrollbar);
        }
        let shown = lines.len().min(page) as i32 * line_h;
        let text_h = shown.max(s.px(125) - title_h - 2 * edge - foot);

        let body = (w, text_h + 2 * edge + foot);
        let window = Window::new(&skin, s, title, "information", body, max);
        let outer = window.outer();
        let window = window.at((width - outer.w) / 2, (height - outer.h) / 4);
        let b = window.body;
        // too many buttons for the screen get narrower
        let button_w = button_w.min((b.w - 2 * edge - (n - 1).max(0) * m.small_gap) / n.max(1));
        let first = b.x + (b.w - all_buttons(button_w)) / 2 + edge;
        let y = b.bottom() - edge - button_h;
        let place = |i| Rect::new(first + i * (button_w + m.small_gap), y, button_w, button_h);
        let buttons = (0..n).map(place).collect::<Vec<_>>().into_iter();
        let buttons = answers.iter().map(labelled).zip(buttons).collect();
        Self {
            skin,
            text_box: Rect::new(b.x + edge, b.y + edge, b.w - 2 * edge, text_h),
            window,
            text_face,
            button_face,
            text,
            lines,
            page,
            top: 0,
            selected: selected.min(answers.len().saturating_sub(1)),
            answers,
            buttons,
            stale: Stale { all: true, ..Stale::default() },
        }
    }

    pub fn title(&self) -> &str {
        self.window.title()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The one that is selected, in words.
    pub fn answer(&self) -> &str {
        self.answers.get(self.selected).map_or("", |answer| &answer.label)
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    fn shown(&self) -> Range<usize> {
        self.top..self.lines.len().min(self.top + self.page)
    }

    fn scrolls(&self) -> bool {
        self.lines.len() > self.page
    }

    fn scroll(&mut self, down: bool) -> Reply {
        if !self.scrolls() {
            // nothing to do for them here, but a question does not let them through either
            return if self.answers.is_empty() { Reply::Ignored } else { Reply::Handled };
        }
        let last = self.lines.len() - self.page;
        let top = if down { (self.top + self.page).min(last) } else { self.top.saturating_sub(self.page) };
        self.stale.text |= top != self.top;
        self.top = top;
        Reply::Handled
    }

    fn select(&mut self, by: usize) -> Reply {
        let n = self.answers.len();
        if n == 0 {
            return Reply::Ignored;
        }
        self.stale.buttons |= n > 1;
        self.selected = (self.selected + by) % n;
        Reply::Handled
    }

    fn draw_text(&self, canvas: &mut Canvas) {
        let (t, f, r) = (&self.skin.theme, &self.text_face, self.text_box);
        canvas.fill(r, t.content[0]);
        let m = &self.window.m;
        let bar = if self.scrolls() { m.scrollbar } else { 0 };
        if bar > 0 {
            let place = Rect::new(r.right() - bar, r.y, bar, r.h);
            let pages = self.lines.len().div_ceil(self.page);
            draw_scrollbar(canvas, &self.skin, m, place, pages, self.top.div_ceil(self.page));
        }
        let shown = self.shown();
        let mut y = r.y + (r.h - shown.len() as i32 * f.height()) / 2;
        for line in &self.lines[shown] {
            let room = r.w - bar;
            let x = r.x + ((room - f.width(line)) / 2).max(0);
            f.draw(canvas, x, f.baseline(y, f.height()), room, line, t.content_text);
            y += f.height();
        }
    }

    fn draw_buttons(&self, canvas: &mut Canvas) {
        for (i, (button, r)) in self.buttons.iter().enumerate() {
            canvas.fill(*r, self.skin.theme.content[0]);
            button.draw(canvas, &self.skin, &self.button_face, &self.window.m, *r, i == self.selected);
        }
    }
}

impl Screen for DialogScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Up => self.scroll(false),
            Action::Down => self.scroll(true),
            Action::Left => self.select(self.answers.len().saturating_sub(1)),
            Action::Right => self.select(1),
            _ if self.answers.is_empty() => Reply::Ignored,
            Action::Confirm => Reply::Chosen(self.selected),
            Action::Back => self.answers.iter().rposition(|a| a.leaves).map_or(Reply::Close, Reply::Chosen),
            Action::Command(name) => {
                let named = |a: &Answer| a.colour.is_some_and(|c| c.name() == name);
                self.answers.iter().position(named).map_or(Reply::Ignored, Reply::Chosen)
            }
            _ => Reply::Ignored,
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let stale = std::mem::take(&mut self.stale);
        if stale.all {
            self.window.draw(canvas, &self.skin.theme);
        }
        if stale.all || stale.text {
            self.draw_text(canvas);
        }
        if stale.all || stale.buttons {
            self.draw_buttons(canvas);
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

    fn question(skin: &Rc<Skin>, profile: &str, text: &str) -> DialogScreen {
        let profile = Profile::parse(profile).unwrap();
        let answers = vec![
            Answer::new("No").on(Colour::Red).leaving(),
            Answer::new("Yes").on(Colour::Green),
            Answer::new("Cancel").leaving(),
        ];
        DialogScreen::message(skin.clone(), &profile, (1280, 720), "Question", text, answers, 1)
    }

    #[test]
    fn changes_equal_a_full_drawing() {
        use Action::*;
        for skin in skins() {
            for text in ["Sure?".to_owned(), "A long story. ".repeat(400)] {
                let mut d = question(&skin, Profile::INFRARED, &text);
                let mut stage = Stage::new();
                stage.draw(&mut d);
                for a in [Right, Right, Left, Down, Down, Up, Left, Down, Down, Down, Down, Down] {
                    d.on_action(a);
                    stage.draw(&mut d);
                    stage.assert_fresh(&mut d);
                }
            }
        }
    }

    #[test]
    fn answers() {
        let Some(skin) = skins().next() else { return };
        let mut d = question(&skin, Profile::INFRARED, "Sure?");
        assert_eq!(d.on_action(Action::Confirm), Reply::Chosen(1));
        assert_eq!(d.on_action(Action::Right), Reply::Handled);
        assert_eq!(d.on_action(Action::Confirm), Reply::Chosen(2));
        d.on_action(Action::Right);
        assert_eq!(d.on_action(Action::Confirm), Reply::Chosen(0));
        d.on_action(Action::Left);
        assert_eq!(d.selected(), 2);
        assert_eq!(d.on_action(Action::Command("green".into())), Reply::Chosen(1));
        assert_eq!(d.on_action(Action::Command("blue".into())), Reply::Ignored);
        // the last one that has the key, as the old boxes do
        assert_eq!(d.on_action(Action::Back), Reply::Chosen(2));
        assert_eq!(d.on_action(Action::Down), Reply::Handled);
        assert_eq!(d.on_action(Action::Mute), Reply::Ignored);

        let ok = vec![Answer::new("OK")];
        let mut d = DialogScreen::message(skin, &Profile::default(), (1280, 720), "", "Text", ok, 7);
        assert_eq!(d.on_action(Action::Confirm), Reply::Chosen(0));
        assert_eq!(d.on_action(Action::Back), Reply::Close);
    }

    #[test]
    fn a_hint_takes_no_keys() {
        for skin in skins() {
            let mut h = DialogScreen::hint(skin, (1280, 720), "", "Looking ...");
            for a in [Action::Up, Action::Left, Action::Confirm, Action::Back, Action::VolumeUp] {
                assert_eq!(h.on_action(a), Reply::Ignored);
            }
            let mut stage = Stage::new();
            assert!(stage.draw(&mut h).is_some());
            assert_eq!(stage.draw(&mut h), None);
        }
    }

    #[test]
    fn long_texts_scroll_to_the_end() {
        let Some(skin) = skins().next() else { return };
        let text: Vec<_> = (0..70).map(|i| format!("Line {i}")).collect();
        let mut d = question(&skin, Profile::DPAD, &text.join("\n"));
        assert!(d.window.outer().h <= 540);
        for _ in 0..9 {
            d.on_action(Action::Down);
        }
        assert_eq!(d.shown().end, 70);
        for _ in 0..9 {
            d.on_action(Action::Up);
        }
        assert_eq!(d.shown().start, 0);
    }

    #[test]
    fn icons_follow_the_device() {
        let icon = |a: &Answer, p: &str| a.icon(&Profile::parse(p).unwrap());
        let yes = Answer::new("Yes").on(Colour::Green);
        assert_eq!(icon(&yes, Profile::INFRARED), Some("btn_green"));
        assert_eq!(icon(&yes, Profile::DPAD), None);
        assert_eq!(icon(&Answer::new("Back").leaving(), Profile::DPAD), Some("home"));
    }

    #[test]
    fn other_sizes() {
        let Some(skin) = skins().next() else { return };
        for (w, h) in [(1920, 1080), (720, 576), (100, 50), (1, 1)] {
            let answers = vec![Answer::new("Yes"), Answer::new("No")];
            let profile = Profile::default();
            let mut d = DialogScreen::message(skin.clone(), &profile, (w, h), "Title", "Some text", answers, 0);
            let mut px = vec![0; (w * h) as usize];
            d.draw(&mut Canvas::new(&mut px, w as usize, h as usize, w as usize));
        }
    }
}
