//! The terminal as the viewer has it: the screen of the program and the keys for it.

use crate::colours::{GROUND, of_cell};
use crate::keys::{Sym, Typed};
use crate::pictures::is_piece;
use crate::program::Size;
use crate::session::Session;
use crate::shapes;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::CursorShape;
use nn_ui::{Action, Canvas, CellFont, Ink, Mask, Rect, Reply, Screen};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

const ROWS: usize = 40;
/// Back held for so long is not for the program.
const HOLD: Duration = Duration::from_secs(1);
/// Some scripts have thousands of letters; the cache starts over then.
const LETTERS_MAX: usize = 2048;

/// A cell as it was drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    letter: char,
    /// An accent or the like above it.
    mark: Option<char>,
    text: u32,
    ground: u32,
    lines: Flags,
    /// In cells; 0 for the second half of a wide letter.
    width: u8,
}

pub struct TerminalScreen {
    title: String,
    /// Without it nobody types; the output stays until it was read.
    reads: bool,
    session: Session,
    size: Size,
    /// The corner of the first cell, and the size of the picture.
    corner: (i32, i32),
    font: CellFont,
    letters: HashMap<(char, u8), Option<Mask>>,
    drawn: Vec<Look>,
    /// The program is over, and whether it went well.
    ended: Option<bool>,
    /// How far the viewer has gone back in the output.
    scrolled: bool,
    held: Option<Instant>,
}

impl TerminalScreen {
    /// Runs the script. `tell` is called from another thread when `news` is to be asked.
    pub fn start(
        title: String,
        script: &Path,
        reads: bool,
        (width, height): (i32, i32),
        font: CellFont,
        tell: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let tall = (height as usize / ROWS).max(1);
        let cell = (font.width(tall).max(1), tall);
        let size = Size { columns: (width as usize / cell.0).max(2), rows: (height as usize / cell.1).max(1), cell };
        let middle = |all: i32, cells: usize, one: usize| (all - (cells * one) as i32) / 2;
        Ok(Self {
            title,
            reads,
            session: Session::start(script, size, tell)?,
            size,
            corner: (middle(width, size.columns, cell.0), middle(height, size.rows, cell.1)),
            font,
            letters: HashMap::new(),
            drawn: Vec::new(),
            ended: None,
            scrolled: false,
            held: None,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The viewer types into it, maybe a password.
    pub fn reads(&self) -> bool {
        self.reads
    }

    /// Looks whether the program is over. The answer is whether the terminal is of no use any more.
    pub fn news(&mut self) -> bool {
        self.ended = self.session.look().ended;
        self.reads && self.ended == Some(true)
    }

    pub fn has_ended(&self) -> bool {
        self.ended.is_some()
    }

    /// The lines that are shown.
    pub fn text(&self) -> String {
        self.session.look().text()
    }

    /// Goes back in the output, or forward again. The arrows do that as well then.
    pub fn scroll(&mut self, up: bool) {
        self.scroll_by(up, self.size.rows as i32 - 1);
    }

    fn scroll_by(&mut self, up: bool, lines: i32) {
        self.scrolled = self.session.scroll(if up { lines } else { -lines });
    }

    fn scroll_to_end(&mut self) {
        if std::mem::take(&mut self.scrolled) {
            self.session.scroll_to_end();
        }
    }

    /// What the viewer has written elsewhere.
    pub fn write(&mut self, text: &str) {
        self.scroll_to_end();
        self.session.write(text.as_bytes());
    }

    fn send(&mut self, key: impl Into<Typed>) -> Reply {
        if self.reads {
            self.scroll_to_end();
            self.session.write(&key.into().bytes(self.session.wants_application_keys()));
        }
        Reply::Handled
    }

    /// A tap is Escape for the program, held it ends the terminal.
    pub fn back(&mut self, repeats: bool, now: Instant) -> Reply {
        if self.ended.is_some() || !self.reads {
            return Reply::Close;
        }
        if repeats {
            let held = self.held.is_some_and(|since| now - since >= HOLD);
            return if held { Reply::Close } else { Reply::Handled };
        }
        self.held = Some(now);
        if self.scrolled {
            self.scroll_to_end();
            return Reply::Handled;
        }
        self.send(Sym::Escape)
    }

    /// Ctrl+C
    pub fn interrupt(&mut self) {
        self.send(Typed { ctrl: true, ..Sym::Char('c').into() });
    }

    pub fn typed(&mut self, key: Typed) -> Reply {
        if self.ended.is_some() {
            return Reply::Close;
        }
        match key.sym {
            Sym::Menu => return Reply::Options,
            Sym::Escape if !(key.shift || key.ctrl || key.alt) => return self.back(key.repeats, Instant::now()),
            Sym::PageUp | Sym::PageDown if key.shift => self.scroll(key.sym == Sym::PageUp),
            Sym::Up | Sym::Down if key.shift => self.scroll_by(key.sym == Sym::Up, self.size.rows as i32 / 2),
            _ => return self.send(key),
        }
        Reply::Handled
    }

    fn looks(&self) -> Vec<Look> {
        let emulator = self.session.look();
        let content = emulator.term.renderable_content();
        let offset = content.display_offset as i32;
        let shown = self.reads && self.ended.is_none() && content.cursor.shape != CursorShape::Hidden;
        let cursor = content.cursor.point;
        content
            .display_iter
            .map(|cell| {
                let mut flags = cell.flags;
                if shown && cell.point == cursor && offset == 0 {
                    flags.toggle(Flags::INVERSE);
                }
                let (text, ground) = of_cell(cell.fg, cell.bg, flags, content.colors);
                Look {
                    letter: cell.c,
                    mark: cell.zerowidth().and_then(|marks| marks.first().copied()),
                    text,
                    ground,
                    lines: flags & (Flags::ALL_UNDERLINES | Flags::STRIKEOUT),
                    width: match flags {
                        _ if flags.contains(Flags::WIDE_CHAR) => 2,
                        _ if flags.contains(Flags::WIDE_CHAR_SPACER) => 0,
                        _ => 1,
                    },
                }
            })
            .collect()
    }

    fn draw_cell(&mut self, canvas: &mut Canvas, look: Look, r: Rect) {
        canvas.fill(r, look.ground);
        if is_piece(look.letter) {
            self.session.look().pictures.draw(canvas, look.letter, r.x, r.y);
        } else if !shapes::draw(canvas, look.letter, r, look.text, look.ground) {
            let letters = [Some(look.letter), look.mark].into_iter().flatten().filter(|c| !c.is_whitespace());
            for letter in letters.filter(|c| !c.is_control()) {
                if self.letters.len() >= LETTERS_MAX {
                    self.letters.clear();
                }
                let font = &self.font;
                let mask = self.letters.entry((letter, look.width)).or_insert_with(|| {
                    let mut cover = vec![0; (r.w * r.h) as usize].into_boxed_slice();
                    let there = font.draw(letter, r.w as usize, r.h as usize, &mut cover);
                    there.then_some(Mask { w: r.w, h: r.h, cover })
                });
                if let Some(mask) = mask {
                    canvas.stamp(mask, r.x, r.y, &mut Ink::new(look.text));
                }
            }
        }
        if look.lines.intersects(Flags::ALL_UNDERLINES) {
            canvas.fill(Rect::new(r.x, r.bottom() - 2, r.w, 1), look.text);
        }
        if look.lines.contains(Flags::STRIKEOUT) {
            canvas.fill(Rect::new(r.x, r.y + r.h / 2, r.w, 1), look.text);
        }
    }
}

impl Screen for TerminalScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        if matches!(action, Action::VolumeUp | Action::VolumeDown | Action::Mute) {
            return Reply::Ignored;
        }
        let paged = matches!(
            action,
            Action::Up | Action::Down | Action::PageUp | Action::PageDown | Action::SeekBack | Action::SeekForward
        );
        if self.ended.is_some() && !(paged && !self.reads) {
            return Reply::Close;
        }
        match action {
            Action::SeekBack => self.scroll(true),
            Action::SeekForward => self.scroll(false),
            Action::Up | Action::Down if self.scrolled || !self.reads => {
                self.scroll_by(action == Action::Up, self.size.rows as i32 / 4);
            }
            Action::PageUp | Action::PageDown if self.scrolled || !self.reads => self.scroll(action == Action::PageUp),
            Action::Confirm if self.scrolled && self.reads => self.scroll_to_end(),
            Action::Confirm if !self.reads => return Reply::Handled,
            Action::Back => return self.back(false, Instant::now()),
            Action::MainMenu | Action::Context if self.reads => return Reply::Options,
            Action::MainMenu => return Reply::Close,
            Action::Up => return self.send(Sym::Up),
            Action::Down => return self.send(Sym::Down),
            Action::Left => return self.send(Sym::Left),
            Action::Right => return self.send(Sym::Right),
            Action::PageUp => return self.send(Sym::PageUp),
            Action::PageDown => return self.send(Sym::PageDown),
            Action::Confirm => return self.send(Sym::Enter),
            Action::Digit(digit) => return self.send(Sym::Char(char::from(b'0' + digit.min(9)))),
            Action::Text(c) => return self.send(Sym::Char(c)),
            Action::Command(name) => match name.as_str() {
                "red" if self.reads => return Reply::Run("keyboard".into()),
                "green" => self.interrupt(),
                "yellow" => return self.send(Sym::Tab),
                "backspace" => return self.send(Sym::Backspace),
                _ => return Reply::Ignored,
            },
            _ => return Reply::Ignored,
        }
        Reply::Handled
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let looks = self.looks();
        let before = std::mem::take(&mut self.drawn);
        if before.is_empty() {
            canvas.fill(canvas.bounds(), GROUND);
        }
        let (w, h) = (self.size.cell.0 as i32, self.size.cell.1 as i32);
        for (at, look) in looks.iter().enumerate().filter(|(_, look)| look.width > 0) {
            if before.get(at) != Some(look) {
                let (column, row) = ((at % self.size.columns) as i32, (at / self.size.columns) as i32);
                let r = Rect::new(self.corner.0 + column * w, self.corner.1 + row * h, w * i32::from(look.width), h);
                self.draw_cell(canvas, *look, r);
            }
        }
        self.drawn = looks;
    }

    fn invalidate(&mut self) {
        self.drawn.clear();
    }

    fn covers(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};

    /// The screen of a script; None where there is no font.
    fn screen(name: &str, script: &str, reads: bool) -> Option<(TerminalScreen, Receiver<()>, PathBuf)> {
        let font = Path::new(&std::env::var_os("HOME")?).join("git/neutrino/data/fonts/tuxtxt.ttf");
        if !font.exists() {
            return None;
        }
        let file = std::env::temp_dir().join(format!("nn-terminal-{}-{name}", std::process::id()));
        std::fs::write(&file, script).unwrap();
        let (sender, news) = channel();
        let tell = move || {
            let _ = sender.send(());
        };
        let font = CellFont::load(&[font]).unwrap();
        let screen = TerminalScreen::start(name.into(), &file, reads, (1280, 720), font, tell).unwrap();
        Some((screen, news, file))
    }

    fn wait_for(screen: &mut TerminalScreen, news: &Receiver<()>, is_it: impl Fn(&mut TerminalScreen) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !is_it(screen) {
            assert!(Instant::now() < end, "{}", screen.text());
            let _ = news.recv_timeout(Duration::from_millis(100));
        }
    }

    #[test]
    fn keys_and_the_end() {
        let script = "stty -echo; echo ready $TERM; read a; echo got $a; read b; exit 3";
        let Some((mut s, news, file)) = screen("keys", script, true) else { return };
        wait_for(&mut s, &news, |s| s.text().contains("ready xterm-256color"));
        s.write("wo");
        s.on_action(Action::Digit(7));
        s.on_action(Action::Confirm);
        wait_for(&mut s, &news, |s| s.text().contains("got wo7"));
        assert_eq!(s.on_action(Action::MainMenu), Reply::Options);
        assert_eq!(s.on_action(Action::Command("red".into())), Reply::Run("keyboard".into()));
        assert_eq!(s.on_action(Action::VolumeUp), Reply::Ignored);
        s.typed(Sym::Enter.into());
        wait_for(&mut s, &news, |s| !s.news() && s.has_ended());
        assert!(s.text().ends_with("[exit 3]"));
        assert_eq!(s.on_action(Action::Digit(1)), Reply::Close);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn back_is_escape_unless_it_is_held() {
        let script = "stty raw -echo; echo ready; head -c 1 | od -An -tx1; sleep 60";
        let Some((mut s, news, file)) = screen("back", script, true) else { return };
        wait_for(&mut s, &news, |s| s.text().contains("ready"));
        let now = Instant::now();
        assert_eq!(s.back(false, now), Reply::Handled);
        wait_for(&mut s, &news, |s| s.text().contains("1b"));
        assert_eq!(s.back(true, now + HOLD / 2), Reply::Handled);
        assert_eq!(s.back(true, now + HOLD), Reply::Close);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn output_to_read_stays() {
        let Some((mut s, news, file)) = screen("read", "seq 100", false) else { return };
        wait_for(&mut s, &news, |s| !s.news() && s.has_ended());
        assert!(s.text().ends_with("\n100"));
        s.on_action(Action::PageUp);
        assert!(!s.text().contains("100"));
        let mut pixels = vec![0; 1280 * 720];
        let mut canvas = Canvas::new(&mut pixels, 1280, 720, 1280);
        s.draw(&mut canvas);
        assert_eq!(canvas.take_damage(), Some(Rect::new(0, 0, 1280, 720)));
        s.draw(&mut canvas);
        assert_eq!(canvas.take_damage(), None);
        assert!(pixels.contains(&0xffff_ffff) && pixels.contains(&GROUND) && !pixels.contains(&0));
        assert_eq!(s.on_action(Action::Confirm), Reply::Close);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn leaving_ends_the_program() {
        let script = "trap 'echo x > \"$0.gone\"; exit' HUP; echo ready; while :; do sleep 0.05; done";
        let Some((mut s, news, file)) = screen("leave", script, true) else { return };
        wait_for(&mut s, &news, |s| s.text().contains("ready"));
        drop(s);
        let gone = file.with_extension("gone");
        let end = Instant::now() + Duration::from_secs(5);
        while !gone.exists() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_file(gone).unwrap();
        std::fs::remove_file(file).unwrap();
    }
}
