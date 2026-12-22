//! What a key means to a program in a terminal, as xterm sends it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    Char(char),
    Enter,
    Escape,
    Backspace,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    Function(u8),
    Menu,
}

/// A key of a keyboard in the layout of the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typed {
    pub sym: Sym,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The key is held.
    pub repeats: bool,
}

impl From<Sym> for Typed {
    fn from(sym: Sym) -> Self {
        Self { sym, shift: false, ctrl: false, alt: false, repeats: false }
    }
}

/// With Ctrl held.
fn control(c: char) -> Option<u8> {
    Some(match c {
        'a'..='z' | 'A'..='Z' => c as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '/' | '7' | '-' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

impl Typed {
    /// `application`: the program wants the other codes for the cursor keys.
    pub(crate) fn bytes(&self, application: bool) -> Vec<u8> {
        let modifiers = 1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl);
        let letter = |c: char| match (modifiers, application && !matches!(c, 'P'..='S')) {
            (1, false) if !matches!(c, 'P'..='S') => format!("\x1b[{c}"),
            (1, _) => format!("\x1bO{c}"),
            _ => format!("\x1b[1;{modifiers}{c}"),
        };
        let number = |n: u8| if modifiers == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{modifiers}~") };
        let code = match self.sym {
            Sym::Up => letter('A'),
            Sym::Down => letter('B'),
            Sym::Right => letter('C'),
            Sym::Left => letter('D'),
            Sym::Home => letter('H'),
            Sym::End => letter('F'),
            Sym::Insert => number(2),
            Sym::Delete => number(3),
            Sym::PageUp => number(5),
            Sym::PageDown => number(6),
            Sym::Function(n @ 1..=4) => letter(char::from(b'P' + n - 1)),
            Sym::Function(n @ 5..=12) => number([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n) - 5]),
            Sym::Function(_) | Sym::Menu => String::new(),
            Sym::Tab if self.shift => "\x1b[Z".into(),
            Sym::Tab => self.plain("\t"),
            Sym::Enter => self.plain("\r"),
            Sym::Escape => self.plain("\x1b"),
            Sym::Backspace => self.plain(if self.ctrl { "\x08" } else { "\x7f" }),
            Sym::Char(c) => match control(c).filter(|_| self.ctrl) {
                Some(byte) => self.plain(&char::from(byte).to_string()),
                None => self.plain(&c.to_string()),
            },
        };
        code.into_bytes()
    }

    fn plain(&self, code: &str) -> String {
        if self.alt { format!("\x1b{code}") } else { code.to_owned() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(key: Typed) -> String {
        String::from_utf8(key.bytes(false)).unwrap()
    }

    #[test]
    fn as_xterm_does() {
        let shift = |sym: Sym| Typed { shift: true, ..sym.into() };
        let ctrl = |sym: Sym| Typed { ctrl: true, ..sym.into() };
        let alt = |sym: Sym| Typed { alt: true, ..sym.into() };
        let cases = [
            (Sym::Char('ä').into(), "ä"),
            (ctrl(Sym::Char('c')), "\x03"),
            (alt(Sym::Char('x')), "\x1bx"),
            (Sym::Enter.into(), "\r"),
            (Sym::Up.into(), "\x1b[A"),
            (ctrl(Sym::Right), "\x1b[1;5C"),
            (shift(Sym::Tab), "\x1b[Z"),
            (Sym::Delete.into(), "\x1b[3~"),
            (shift(Sym::PageUp), "\x1b[5;2~"),
            (Sym::Function(1).into(), "\x1bOP"),
            (ctrl(Sym::Function(2)), "\x1b[1;5Q"),
            (Sym::Function(5).into(), "\x1b[15~"),
            (Sym::Function(12).into(), "\x1b[24~"),
        ];
        for (key, code) in cases {
            assert_eq!(sent(key), code, "{key:?}");
        }
        assert_eq!(Typed::from(Sym::Up).bytes(true), b"\x1bOA");
        assert_eq!(ctrl(Sym::Up).bytes(true), b"\x1b[1;5A");
    }
}
