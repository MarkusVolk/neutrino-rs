use super::screen::{Options, Screen, decode};
use super::{Charset, PageNumber, Store};
use crate::Cue;
use crate::pes::Pes;

/// A page is some 2 KB; only one of them matters here, but the characters it uses can be on others.
const MEMORY: usize = 256 * 1024;

/// A page of teletext as subtitles.
#[derive(Debug)]
pub struct Subtitles {
    store: Store,
    page: PageNumber,
    charset: Option<Charset>,
    last: Option<Screen>,
}

impl Subtitles {
    /// `language` from the PMT, which decides about the characters.
    pub fn new(page: PageNumber, language: &str) -> Self {
        Self { store: Store::new(MEMORY), page, charset: Charset::of_language(language), last: None }
    }

    /// After a zap or a jump.
    pub fn reset(&mut self) {
        self.store.clear();
        self.last = None;
    }

    /// What is new on the page. It stays until the next cue.
    pub fn push(&mut self, pes: &Pes) -> Vec<Cue<Screen>> {
        let received = self.store.push(pes.data);
        let mut cues = Vec::new();
        for id in received.iter().map(|received| received.id).filter(|id| id.page == self.page) {
            let options = Options { charset: self.charset, level_2_5: true, reveal: false };
            // a page without a box would cover the picture
            let screen = decode(&self.store, id, &options);
            let screen = screen.filter(|screen| screen.boxed && screen.cells.iter().any(|cell| cell.is_seen()));
            if screen != self.last {
                self.last = screen.clone();
                cues.push(Cue { start: pes.pts, timeout: None, show: screen });
            }
        }
        cues
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;
    use crate::Pts;

    #[test]
    fn only_what_is_new() {
        let mut subtitles = Subtitles::new(PageNumber::new(0x150).unwrap(), "deu");
        let mut push = |pts, sent: Sent| {
            let packets = [sent.packets(), Sent::new(0x100, 0).packets()].concat();
            let cues = subtitles.push(&Pes { pts: Some(Pts::new(pts)), data: &data(&packets) });
            cues.into_iter().map(|cue| (cue.start, cue.show.map(|screen| screen.text()))).collect::<Vec<_>>()
        };
        let boxed = |text: &[u8]| Sent { boxed: true, ..Sent::new(0x150, 0).text(20, text) };
        assert_eq!(push(1, boxed(b"\x0b\x0bGr}~e")), [(Some(Pts::new(1)), Some("Grüße\n".into()))]);
        assert_eq!(push(2, boxed(b"\x0b\x0bGr}~e")), []);
        assert_eq!(push(3, Sent { boxed: true, ..Sent::new(0x150, 0) }), [(Some(Pts::new(3)), None)]);
        // the page without subtitles, and another page
        assert_eq!(push(4, Sent::new(0x150, 0).text(20, b"text")), []);
        assert_eq!(push(5, Sent { boxed: true, ..Sent::new(0x151, 0).text(20, b"\x0b\x0bno") }), []);
    }
}
