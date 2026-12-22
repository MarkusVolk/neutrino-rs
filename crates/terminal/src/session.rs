//! A program and its screen, which a thread keeps up to date.

use crate::colours::{GROUND, known};
use crate::pictures::{Part, Pictures, Splitter};
use crate::program::{self, Size};
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Handler, Processor, Rgb};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Lines that have gone out at the top and are kept.
const HISTORY: usize = 2000;

/// What the program has asked its terminal.
#[derive(Clone)]
pub(crate) struct Replies {
    text: Arc<Mutex<String>>,
    size: Size,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        let reply = match event {
            // a terminal that shows Sixel pictures
            Event::PtyWrite(text) if text == "\x1b[?6c" => "\x1b[?62;4;6c".into(),
            Event::PtyWrite(text) => text,
            Event::ColorRequest(index, format) => {
                let [_, r, g, b] = known(index).to_be_bytes();
                format(Rgb { r, g, b })
            }
            Event::TextAreaSizeRequest(format) => format(WindowSize {
                num_lines: self.size.rows as u16,
                num_cols: self.size.columns as u16,
                cell_width: self.size.cell.0 as u16,
                cell_height: self.size.cell.1 as u16,
            }),
            _ => return,
        };
        lock(&self.text).push_str(&reply);
    }
}

struct Grid(Size);

impl Dimensions for Grid {
    fn total_lines(&self) -> usize {
        self.0.rows
    }

    fn screen_lines(&self) -> usize {
        self.0.rows
    }

    fn columns(&self) -> usize {
        self.0.columns
    }
}

pub(crate) struct Emulator {
    pub term: Term<Replies>,
    pub pictures: Pictures,
    /// The program is over, and whether it went well.
    pub ended: Option<bool>,
    size: Size,
    parser: Processor,
    splitter: Splitter,
    replies: Arc<Mutex<String>>,
}

impl Emulator {
    pub fn new(size: Size) -> Self {
        let screen = (size.columns * size.cell.0, size.rows * size.cell.1);
        let config = Config { scrolling_history: HISTORY, ..Config::default() };
        let replies: Arc<Mutex<String>> = Arc::default();
        Self {
            term: Term::new(config, &Grid(size), Replies { text: replies.clone(), size }),
            pictures: Pictures::new(size.cell, screen),
            ended: None,
            size,
            parser: Processor::new(),
            splitter: Splitter::new(screen, GROUND),
            replies,
        }
    }

    /// The answer is what the program is told.
    pub fn feed(&mut self, bytes: &[u8]) -> String {
        let (term, parser, pictures) = (&mut self.term, &mut self.parser, &mut self.pictures);
        let columns = self.size.columns;
        self.splitter.split(bytes, |part| match part {
            Part::Text(text) => parser.advance(term, text),
            Part::Picture(picture) => {
                // its corner is the cursor, which goes to the line below
                for letters in pictures.keep(picture) {
                    let at = term.grid().cursor.point;
                    let row = &mut term.grid_mut()[at.line];
                    for (column, c) in (at.column.0..columns).zip(letters) {
                        row[Column(column)] = Cell { c, ..Cell::default() };
                    }
                    term.linefeed();
                }
            }
        });
        std::mem::take(&mut lock(&self.replies))
    }

    /// The lines on the screen, without the empty ones at its end.
    pub fn text(&self) -> String {
        let grid = self.term.grid();
        let first = -(grid.display_offset() as i32);
        let line = |at: i32| {
            let row = &grid[Line(at)];
            let line: String = (0..self.size.columns).map(|column| row[Column(column)].c).collect();
            line.trim_end().to_owned()
        };
        let lines: Vec<_> = (first..first + self.size.rows as i32).map(line).collect();
        lines.join("\n").trim_end().to_owned()
    }
}

struct Shared {
    emulator: Mutex<Emulator>,
    terminal: File,
    /// Somebody knows of the last change and will look at it.
    told: AtomicBool,
}

impl Shared {
    fn write(&self, bytes: &[u8]) {
        // a program that does not read is not worth waiting for
        if let Err(e) = (&self.terminal).write_all(bytes) {
            eprintln!("[terminal] {e}");
        }
    }

    fn feed(&self, bytes: &[u8]) {
        let reply = lock(&self.emulator).feed(bytes);
        if !reply.is_empty() {
            self.write(reply.as_bytes());
        }
    }

    /// Reads until the program has closed its side. False if the viewer has left before.
    fn follow(&self, left: &UnixStream, tell: &dyn Fn()) -> bool {
        let mut bytes = [0; 4096];
        loop {
            let hold = lock(&self.emulator).parser.sync_timeout().sync_timeout();
            let time = hold.map(|until| until.saturating_duration_since(Instant::now()));
            match program::wait([program::raw(&self.terminal), program::raw(left)], time) {
                Err(_) | Ok([_, true]) => return false,
                Ok([false, false]) => {
                    // the end of what is to be shown at once did not come
                    if hold.is_some_and(|until| until <= Instant::now()) {
                        let emulator = &mut *lock(&self.emulator);
                        emulator.parser.stop_sync(&mut emulator.term);
                    }
                }
                Ok(_) => match (&self.terminal).read(&mut bytes) {
                    Ok(0) => return true,
                    Ok(n) => {
                        self.feed(&bytes[..n]);
                        if self.told.load(Ordering::Acquire) && n == bytes.len() {
                            // who draws has to get a chance
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                    // the way a terminal says that nobody has it open
                    Err(_) => return true,
                },
            }
            self.tell(tell);
        }
    }

    fn tell(&self, tell: &dyn Fn()) {
        if !self.told.swap(true, Ordering::AcqRel) {
            tell();
        }
    }
}

/// Once dropped the program ends.
pub struct Session {
    shared: Arc<Shared>,
    _here: UnixStream,
}

impl Session {
    /// `tell` is called from another thread when there is something new; not again before `look`.
    pub(crate) fn start(script: &Path, size: Size, tell: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (here, there) = UnixStream::pair()?;
        let (terminal, mut child) = program::start(script, size)?;
        let shared =
            Arc::new(Shared { emulator: Mutex::new(Emulator::new(size)), terminal, told: AtomicBool::new(false) });
        let session = Self { shared: shared.clone(), _here: here };
        std::thread::Builder::new().name("terminal".into()).spawn(move || {
            let mut stays = shared.follow(&there, &tell);
            // it may have closed the terminal long before its end
            while stays && matches!(child.try_wait(), Ok(None)) {
                stays = matches!(program::wait([program::raw(&there)], Some(Duration::from_millis(50))), Ok([false]));
            }
            if !stays {
                drop(shared);
                return program::end(&mut child);
            }
            let status = child.wait().ok();
            let said = match status.map(|status| (status.code(), status.signal())) {
                Some((Some(0), _)) => String::new(),
                Some((Some(code), _)) => format!("\r\n[exit {code}]"),
                Some((_, Some(signal))) => format!("\r\n[signal {signal}]"),
                _ => "\r\n[?]".into(),
            };
            let mut emulator = lock(&shared.emulator);
            emulator.feed(said.as_bytes());
            emulator.ended = Some(said.is_empty());
            drop(emulator);
            shared.tell(&tell);
        })?;
        Ok(session)
    }

    /// From here on `tell` is called again.
    pub(crate) fn look(&self) -> MutexGuard<'_, Emulator> {
        self.shared.told.store(false, Ordering::Release);
        lock(&self.shared.emulator)
    }

    pub(crate) fn write(&self, bytes: &[u8]) {
        self.shared.write(bytes);
    }

    /// Whether the program wants the other codes of the cursor keys.
    pub(crate) fn wants_application_keys(&self) -> bool {
        lock(&self.shared.emulator).term.mode().contains(TermMode::APP_CURSOR)
    }

    /// By so many lines, up if above zero. The answer is whether these are not the last ones.
    pub(crate) fn scroll(&self, lines: i32) -> bool {
        let term = &mut lock(&self.shared.emulator).term;
        term.scroll_display(Scroll::Delta(lines));
        term.grid().display_offset() > 0
    }

    pub(crate) fn scroll_to_end(&self) {
        lock(&self.shared.emulator).term.scroll_display(Scroll::Bottom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emulator() -> Emulator {
        Emulator::new(Size { columns: 20, rows: 4, cell: (4, 6) })
    }

    #[test]
    fn answers() {
        let mut e = emulator();
        assert_eq!(e.feed(b"\x1b[c"), "\x1b[?62;4;6c");
        assert_eq!(e.feed(b"ab\x1b[6n"), "\x1b[1;3R");
        assert_eq!(e.feed(b"\x1b[14t"), "\x1b[4;24;80t");
        assert!(e.feed(b"\x1b]11;?\x07").contains("rgb:2424/2424/2424"));
    }

    #[test]
    fn letters_and_lines() {
        let mut e = emulator();
        e.feed(b"\x1b(0qx\x1b(B one\r\ntwo");
        assert_eq!(e.text(), "─│ one\ntwo");
        e.feed(b"\r\n3\r\n4\r\n5");
        assert_eq!(e.text(), "two\n3\n4\n5");
        e.term.scroll_display(Scroll::Delta(1));
        assert!(e.text().ends_with(" one\ntwo\n3\n4"));
    }

    #[test]
    fn pictures_scroll_with_the_text() {
        let mut e = emulator();
        // two cells wide and two high
        e.feed(b"\r\n\n\n>\x1bPq#1!5~-!5~\x1b\\<");
        let pieces = e.text().chars().filter(|c| crate::pictures::is_piece(*c)).count();
        assert_eq!(pieces, 4);
        // below the picture, in the column where it begins
        assert!(e.text().ends_with("\n <"));
        assert!(e.text().starts_with("\n>"));
    }
}
