//! All that is known about one programme.

use crate::frame::{Around, Frame, Strip};
use crate::window::{Scale, draw_scrollbar};
use crate::{Action, Canvas, Command, Face, Profile, Rect, Reply, Screen, Skin, Text};
use std::rc::Rc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub title: String,
    /// The short text, set off from the rest.
    pub summary: String,
    pub text: String,
    /// `left` and `right` are times here, and Left and Right lead to other programmes.
    pub around: Around,
}

pub struct DetailsScreen {
    frame: Frame,
    strip: Strip,
    summary_face: Rc<Face>,
    text_face: Rc<Face>,
    details: Details,
    /// Whether a line is of the summary, and what it says.
    lines: Vec<(bool, String)>,
    top: usize,
    page: usize,
    line_height: i32,
    stale: bool,
}

impl DetailsScreen {
    /// `large` is for who does not see well.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, size: (i32, i32), large: bool) -> Self {
        let s = Scale(size.1);
        let height = if large { size.1 * 3 / 2 } else { size.1 };
        let summary_face = skin.face(height, Text::Summary, true);
        let text_face = skin.face(height, Text::Description, false);
        let strip_face = skin.face(s.0, Text::Date, false);
        let line_height = summary_face.height().max(text_face.height());
        let frame = Frame::new(skin, profile, size, line_height, Strip::height(&strip_face, s));
        let strip = Strip::new(&frame, strip_face, s);
        // half a line stays free at the top and at the bottom
        let page = (frame.body.h / line_height - 1).max(1) as usize;
        let (details, lines) = (Details::default(), Vec::new());
        Self { frame, strip, summary_face, text_face, details, lines, top: 0, page, line_height, stale: true }
    }

    pub fn set(&mut self, details: Details) {
        self.frame.set_title(details.title.clone());
        self.strip.set(details.around.clone());
        let same = (&details.summary, &details.text) == (&self.details.summary, &self.details.text);
        self.details = details;
        if same {
            return;
        }
        self.top = 0;
        self.stale = true;
        let (body, m) = (self.frame.body, &self.frame.m);
        let width = body.w - 2 * m.gap - m.scrollbar;
        let summary = self.summary_face.wrap(&self.details.summary, width);
        let text = self.text_face.wrap(&self.details.text, width);
        self.lines = summary.into_iter().map(|l| (true, l)).chain(text.into_iter().map(|l| (false, l))).collect();
    }

    /// What was added last is there to be read.
    pub fn show_end(&mut self) {
        self.top = self.lines.len().saturating_sub(self.page);
        self.stale = true;
    }

    pub fn details(&self) -> &Details {
        &self.details
    }

    pub fn set_clock(&mut self, clock: impl Into<String>) {
        self.frame.set_clock(clock.into());
    }

    /// The commands, and what the footer calls leaving and the options menu.
    pub fn set_commands(&mut self, confirm: impl Into<String>, options: impl Into<String>, commands: Vec<Command>) {
        self.frame.set_commands(confirm.into(), options.into(), commands);
    }

    pub fn commands(&self) -> &[Command] {
        self.frame.commands()
    }

    fn scroll(&mut self, to: usize) -> Reply {
        if to != self.top && to < self.lines.len().max(1) {
            self.top = to;
            self.stale = true;
        }
        Reply::Handled
    }

    fn draw_text(&self, canvas: &mut Canvas) {
        let (skin, m, r) = (&self.frame.skin, &self.frame.m, self.frame.body);
        canvas.fill(r, skin.theme.content[0]);
        let width = r.w - 2 * m.gap - m.scrollbar;
        for (i, (summary, line)) in self.lines.iter().skip(self.top).take(self.page).enumerate() {
            let f = if *summary { &self.summary_face } else { &self.text_face };
            let y = r.y + self.line_height / 2 + i as i32 * self.line_height;
            f.draw(canvas, r.x + m.gap, f.baseline(y, self.line_height), width, line, skin.theme.content_text);
        }
        let scrollbar = Rect::new(r.right() - m.scrollbar, r.y, m.scrollbar, r.h);
        draw_scrollbar(canvas, skin, m, scrollbar, self.lines.len().div_ceil(self.page), self.top / self.page);
    }
}

impl Screen for DetailsScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Up => self.scroll(self.top.saturating_sub(self.page)),
            Action::Down => self.scroll(self.top + self.page),
            Action::Confirm | Action::Info => Reply::Close,
            _ => self.frame.on_action(&action),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        self.frame.draw(canvas);
        self.strip.draw(canvas, &self.frame);
        if std::mem::take(&mut self.stale) {
            self.draw_text(canvas);
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.strip.invalidate();
        self.stale = true;
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Icons, Theme, text::tests::fonts};

    #[test]
    fn scrolls_by_pages_and_stops_at_the_ends() {
        let Some(fonts) = fonts() else { return };
        let skin = Rc::new(Skin {
            theme: Theme::default().into(),
            fonts,
            icons: Icons::default(),
            pictures: Default::default(),
            style: Default::default(),
            colon_off: Default::default(),
        });
        let mut d = DetailsScreen::new(skin, Rc::new(Profile::default()), (1280, 720), false);
        let text = "One line\n".repeat(d.page * 2);
        let details = Details { title: "Title".into(), summary: "Summary".into(), text, ..Details::default() };
        d.set(details.clone());
        assert_eq!(d.lines.len(), d.page * 2 + 1);
        let mut px = vec![0; 1280 * 720];
        d.on_action(Action::Up);
        assert_eq!(d.top, 0);
        for page in [1, 2, 2] {
            assert_eq!(d.on_action(Action::Down), Reply::Handled);
            assert_eq!(d.top, page * d.page);
            d.draw(&mut Canvas::new(&mut px, 1280, 720, 1280));
        }
        // the time goes on, the place in the text stays
        d.set(Details { around: Around { progress: Some(500), ..Around::default() }, ..details.clone() });
        assert_eq!(d.top, 2 * d.page);
        d.draw(&mut Canvas::new(&mut px, 1280, 720, 1280));
        let mut fresh = vec![0; 1280 * 720];
        d.invalidate();
        d.draw(&mut Canvas::new(&mut fresh, 1280, 720, 1280));
        assert!(px == fresh);
        d.set(Details { text: "Another".into(), ..details.clone() });
        assert_eq!((d.top, d.lines.len()), (0, 2));
        d.show_end();
        assert_eq!(d.top, 0);
        d.set(details);
        d.show_end();
        assert_eq!(d.top, d.page + 1);
        assert_eq!(d.on_action(Action::Confirm), Reply::Close);
    }
}
