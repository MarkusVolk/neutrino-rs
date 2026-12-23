//! One picture on the whole screen, which can be looked at closely.

use crate::pictures::Known;
use crate::{Action, Canvas, Image, Reply, Screen, Skin};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// In halves. A picture larger than this would take more memory than a box has to spare.
const ZOOMS: [i32; 3] = [2, 3, 4];

pub struct PhotoScreen {
    skin: Rc<Skin>,
    size: (i32, i32),
    path: Option<PathBuf>,
    /// Read when there is nothing else to do.
    next: Option<PathBuf>,
    /// The one before stays until the other is there.
    shown: Option<Rc<Image>>,
    /// What is said instead of one that cannot be read.
    text: String,
    is_broken: bool,
    zoom: usize,
    /// Its middle is so far beside that of the screen.
    place: (i32, i32),
    stale: bool,
}

impl PhotoScreen {
    pub fn new(skin: Rc<Skin>, size: (i32, i32), text: String) -> Self {
        Self {
            skin,
            size,
            path: None,
            next: None,
            shown: None,
            text,
            is_broken: false,
            zoom: 0,
            place: (0, 0),
            stale: true,
        }
    }

    /// Shows another one, as a whole. Without a path it is still to come.
    pub fn set(&mut self, path: Option<PathBuf>, next: Option<PathBuf>) {
        if self.path != path {
            (self.zoom, self.place, self.is_broken) = (0, (0, 0), false);
        }
        (self.path, self.next, self.stale) = (path, next, true);
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// A picture was read.
    pub fn renew(&mut self) {
        self.stale = true;
    }

    pub fn is_zoomed(&self) -> bool {
        self.zoom > 0
    }

    pub fn can_zoom(&self, closer: bool) -> bool {
        if closer { self.zoom + 1 < ZOOMS.len() } else { self.zoom > 0 }
    }

    pub fn zoom(&mut self, closer: bool) {
        if !self.can_zoom(closer) {
            return;
        }
        let before = ZOOMS[self.zoom];
        self.zoom = if closer { self.zoom + 1 } else { self.zoom - 1 };
        let part = |at: i32| at * ZOOMS[self.zoom] / before;
        self.place = (part(self.place.0), part(self.place.1));
        self.stale = true;
    }

    /// Shows what is further to one side, in steps of a quarter of the screen.
    pub fn go(&mut self, (x, y): (i32, i32)) {
        self.place = (self.place.0 - x * self.size.0 / 4, self.place.1 - y * self.size.1 / 4);
        self.stale = true;
    }

    fn wanted(&self) -> (i32, i32) {
        (self.size.0 * ZOOMS[self.zoom] / 2, self.size.1 * ZOOMS[self.zoom] / 2)
    }

    fn look(&mut self) {
        let Some(path) = &self.path else { return };
        match self.skin.pictures.get(path, self.wanted()) {
            Known::There(image) => {
                (self.shown, self.is_broken) = (Some(image), false);
                if let Some(next) = &self.next {
                    self.skin.pictures.get(next, self.size);
                }
            }
            Known::Unreadable => (self.shown, self.is_broken) = (None, true),
            Known::Not => {}
        }
    }
}

impl Screen for PhotoScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Back => Reply::Close,
            _ => Reply::Ignored,
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        self.look();
        let (w, h) = self.size;
        // nothing of the picture of the TV shines through
        canvas.fill(canvas.bounds(), 0xff00_0000);
        if let Some(image) = &self.shown {
            let (iw, ih) = (image.width(), image.height());
            // it never leaves the screen at one side while there is more at the other
            let most = |image: i32, screen: i32| ((image - screen) / 2).max(0);
            self.place.0 = self.place.0.clamp(-most(iw, w), most(iw, w));
            self.place.1 = self.place.1.clamp(-most(ih, h), most(ih, h));
            canvas.blit(image, (w - iw) / 2 + self.place.0, (h - ih) / 2 + self.place.1);
        }
        if self.is_broken {
            let face = self.skin.fonts.face(h / 36, false);
            let width = face.width(&self.text).min(w);
            let y = (h - face.height()) / 2;
            face.draw(canvas, (w - width) / 2, face.baseline(y, face.height()), width, &self.text, 0xffff_ffff);
        }
    }

    fn invalidate(&mut self) {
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

    /// GUI-PIC-11, 12
    #[test]
    fn a_picture_and_parts_of_it() {
        let Some(skin) = skins().next() else { return };
        let mut screen = PhotoScreen::new(skin.clone(), (1280, 720), "Cannot be read".into());
        let mut stage = Stage::new();
        screen.set(Some("a".into()), Some("b".into()));
        assert!(stage.draw(&mut screen).is_some());
        let wanted = skin.pictures.next().unwrap();
        assert_eq!((wanted.path.as_path(), wanted.size), (Path::new("a"), (1280, 720)));
        skin.pictures.put(wanted, Some(Image::new(960, 720, vec![0xff12_3456; 960 * 720])));
        assert_eq!(stage.draw(&mut screen), None);
        screen.renew();
        stage.draw(&mut screen);
        assert_eq!(screen.shown.as_ref().map(|image| image.width()), Some(960));
        // the next one is read ahead
        let wanted = skin.pictures.next().unwrap();
        assert_eq!(wanted.path, Path::new("b"));
        skin.pictures.put(wanted, None);
        assert!(screen.can_zoom(true) && !screen.can_zoom(false));
        screen.zoom(true);
        screen.zoom(true);
        screen.zoom(true);
        screen.go((9, 0));
        stage.draw(&mut screen);
        assert!(screen.is_zoomed() && !screen.can_zoom(true));
        let wanted = skin.pictures.next().unwrap();
        assert_eq!((wanted.path.as_path(), wanted.size), (Path::new("a"), (2560, 1440)));
        skin.pictures.put(wanted, Some(Image::new(1920, 1440, vec![0xff65_4321; 1920 * 1440])));
        screen.go((9, 0));
        screen.renew();
        stage.draw(&mut screen);
        assert_eq!(screen.place, (-320, 0));
        stage.assert_fresh(&mut screen);
        screen.set(Some("b".into()), None);
        stage.draw(&mut screen);
        assert!(screen.is_broken && !screen.is_zoomed());
    }
}
