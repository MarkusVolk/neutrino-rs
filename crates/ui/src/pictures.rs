//! Pictures that somebody else reads: a screen shows those that are there and gets the others later.

use crate::Image;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A screen full of covers has about fourteen.
const KEPT: usize = 48;
/// How many pixels all of them may have; the two used last are kept in any case.
const PIXELS: usize = 24 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub path: PathBuf,
    /// It has to fit into this.
    pub size: (i32, i32),
}

#[derive(Default)]
struct Kept {
    /// The one used last is at the end. Without a picture it cannot be read.
    known: Vec<(Wanted, Option<Rc<Image>>)>,
    /// The first that was missing at the last look.
    missing: Option<Wanted>,
    asked: Option<Wanted>,
}

/// Only one is read at a time, so that nobody waits for those that have gone from the screen.
#[derive(Default)]
pub struct Pictures(RefCell<Kept>);

/// What is known of a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    Not,
    Unreadable,
    There(Rc<Image>),
}

impl Pictures {
    pub fn get(&self, path: &Path, size: (i32, i32)) -> Known {
        let kept = &mut *self.0.borrow_mut();
        if let Some(at) = kept.known.iter().rposition(|(w, _)| w.path == path && w.size == size) {
            let found = kept.known.remove(at);
            let image = found.1.clone();
            kept.known.push(found);
            return image.map_or(Known::Unreadable, Known::There);
        }
        kept.missing.get_or_insert_with(|| Wanted { path: path.to_owned(), size });
        Known::Not
    }

    /// The next one to read. The answer comes with `put`, and after that the screen is to be drawn again.
    pub fn next(&self) -> Option<Wanted> {
        let kept = &mut *self.0.borrow_mut();
        if kept.asked.is_some() {
            return None;
        }
        kept.asked = kept.missing.take();
        kept.asked.clone()
    }

    pub fn put(&self, wanted: Wanted, image: Option<Image>) {
        let kept = &mut *self.0.borrow_mut();
        if kept.asked.as_ref() == Some(&wanted) {
            kept.asked = None;
        }
        // what is missing now is told at the next look
        kept.missing = None;
        kept.known.retain(|(known, _)| *known != wanted);
        kept.known.push((wanted, image.map(Rc::new)));
        let pixels = |image: &Option<Rc<Image>>| {
            image.as_ref().map_or(0, |image| image.width() as usize * image.height() as usize)
        };
        while kept.known.len() > KEPT
            || kept.known.len() > 2 && kept.known.iter().map(|(_, image)| pixels(image)).sum::<usize>() > PIXELS
        {
            kept.known.remove(0);
        }
    }

    /// There is another picture in the file.
    pub fn forget(&self, path: &Path) {
        self.0.borrow_mut().known.retain(|(known, _)| known.path != path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_after_the_other() {
        let pictures = Pictures::default();
        let get = |name: &str| pictures.get(Path::new(name), (1, 1));
        let wanted = |name: &str| Wanted { path: name.into(), size: (1, 1) };
        assert_eq!((get("a"), get("b")), (Known::Not, Known::Not));
        assert_eq!(pictures.next(), Some(wanted("a")));
        assert_eq!(pictures.next(), None);
        let image = Image::new(1, 1, vec![7]);
        pictures.put(wanted("a"), Some(image.clone()));
        assert_eq!(pictures.next(), None);
        assert_eq!((get("a"), get("b")), (Known::There(Rc::new(image)), Known::Not));
        assert_eq!(pictures.next(), Some(wanted("b")));
        pictures.put(wanted("b"), None);
        assert_eq!(get("b"), Known::Unreadable);
        assert_eq!(pictures.next(), None);
        pictures.forget(Path::new("b"));
        assert_eq!(get("b"), Known::Not);
    }

    #[test]
    fn keeps_those_in_use() {
        let pictures = Pictures::default();
        for i in 0..2 * KEPT {
            pictures.put(Wanted { path: format!("{i}").into(), size: (1, 1) }, None);
            assert_eq!(pictures.get(Path::new("0"), (1, 1)), Known::Unreadable);
        }
        assert_eq!(pictures.get(Path::new("1"), (1, 1)), Known::Not);
    }

    #[test]
    fn large_ones_do_not_pile_up() {
        let pictures = Pictures::default();
        let big = Image::new(4096, 2048, vec![0; 4096 * 2048]);
        for i in 0..5 {
            pictures.put(Wanted { path: format!("{i}").into(), size: (1, 1) }, Some(big.clone()));
        }
        assert_eq!(pictures.0.borrow().known.len(), 3);
    }
}
