//! A code for the camera of a phone, with a text beside it.

use crate::frame::Frame;
use crate::window::Scale;
use crate::{Action, Canvas, Face, Profile, Rect, Reply, Screen, Skin};
use qrcodegen::{QrCode, QrCodeEcc};
use std::rc::Rc;

const BLACK: u32 = 0xff00_0000;
const WHITE: u32 = 0xffff_ffff;
/// What has to stay white around it, in dots.
const QUIET: i32 = 4;

pub struct CodeScreen {
    frame: Frame,
    face: Rc<Face>,
    code: Option<QrCode>,
    text: String,
    stale: bool,
}

impl CodeScreen {
    /// `code` is what the phone reads. What is too long for a code is not drawn.
    pub fn new(
        skin: Rc<Skin>,
        profile: Rc<Profile>,
        size: (i32, i32),
        title: String,
        code: &str,
        text: String,
    ) -> Self {
        let face = skin.fonts.face(Scale(size.1).px(17), false);
        let mut frame = Frame::new(skin, profile, size, face.height(), 0);
        frame.set_title(title);
        Self { frame, face, code: QrCode::encode_text(code, QrCodeEcc::Medium).ok(), text, stale: true }
    }

    pub fn title(&self) -> &str {
        self.frame.title()
    }

    pub fn set_clock(&mut self, clock: impl Into<String>) {
        self.frame.set_clock(clock.into());
    }

    /// The square with the code, and how large a dot is.
    fn place(&self) -> (Rect, i32) {
        let (r, gap) = (self.frame.body, 2 * self.frame.m.gap);
        let dots = self.code.as_ref().map_or(0, QrCode::size) + 2 * QUIET;
        let dot = ((r.h - 2 * gap).min(r.w / 2 - 2 * gap) / dots).max(1);
        let side = dot * dots;
        (Rect::new(r.x + gap, r.y + (r.h - side) / 2, side, side), dot)
    }

    fn draw_body(&self, canvas: &mut Canvas) {
        let (theme, r, gap) = (&self.frame.skin.theme, self.frame.body, 2 * self.frame.m.gap);
        canvas.fill(r, theme.content[0]);
        let (place, dot) = self.place();
        if let Some(code) = &self.code {
            canvas.fill(place, WHITE);
            for y in 0..code.size() {
                for x in (0..code.size()).filter(|x| code.get_module(*x, y)) {
                    canvas.fill(Rect::new(place.x + (x + QUIET) * dot, place.y + (y + QUIET) * dot, dot, dot), BLACK);
                }
            }
        }
        let (left, height) = (place.right() + gap, self.face.height());
        let width = r.right() - left - gap;
        let lines = self.face.wrap(&self.text, width);
        let mut y = r.y + ((r.h - lines.len() as i32 * height) / 2).max(0);
        for line in lines.iter().take((r.h / height) as usize) {
            self.face.draw(canvas, left, self.face.baseline(y, height), width, line, theme.content_text);
            y += height;
        }
    }
}

impl Screen for CodeScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        if action == Action::Confirm { Reply::Close } else { self.frame.on_action(&action) }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        self.frame.draw(canvas);
        if std::mem::take(&mut self.stale) {
            self.draw_body(canvas);
        }
    }

    fn invalidate(&mut self) {
        self.frame.invalidate();
        self.stale = true;
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    #[test]
    fn a_code_is_whole_and_beside_the_text() {
        for skin in skins() {
            let text = "Scan the code. ".repeat(40);
            let mut screen = CodeScreen::new(
                skin,
                Rc::new(Profile::default()),
                (1280, 720),
                "Pair".into(),
                "https://192.168.100.200:8443/remote.html?pair=abcdefghjk",
                text,
            );
            let (place, dot) = screen.place();
            assert!(dot >= 4 && place.y >= screen.frame.body.y && place.bottom() <= screen.frame.body.bottom());
            let mut stage = Stage::new();
            stage.draw(&mut screen);
            screen.set_clock("12:00");
            stage.draw(&mut screen);
            stage.assert_fresh(&mut screen);
            assert_eq!(screen.on_action(Action::Confirm), Reply::Close);
        }
    }
}
