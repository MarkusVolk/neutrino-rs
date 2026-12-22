//! Whole keyboards, taken for as long as the viewer types: what the keys mean is up to the layout in
//! /etc/vconsole.conf. A remote control is left alone, and so are the keyboards of a desktop, where the window gets
//! the keys.

use crate::keys::{Sym, Typed};
use crate::program::{raw, wait};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    Key(Typed),
    /// The viewer has switched to the layout of this name.
    Layout(String),
}

#[repr(C)]
struct Names {
    rules: *const c_char,
    model: *const c_char,
    layout: *const c_char,
    variant: *const c_char,
    options: *const c_char,
}

#[link(name = "xkbcommon")]
unsafe extern "C" {
    fn xkb_context_new(flags: c_int) -> *mut c_void;
    fn xkb_context_unref(context: *mut c_void);
    fn xkb_keymap_new_from_names(context: *mut c_void, names: *const Names, flags: c_int) -> *mut c_void;
    fn xkb_keymap_unref(keymap: *mut c_void);
    fn xkb_keymap_layout_get_name(keymap: *mut c_void, layout: u32) -> *const c_char;
    fn xkb_state_new(keymap: *mut c_void) -> *mut c_void;
    fn xkb_state_unref(state: *mut c_void);
    fn xkb_state_update_key(state: *mut c_void, key: u32, direction: c_int) -> c_int;
    fn xkb_state_update_mask(state: *mut c_void, d: u32, la: u32, lo: u32, dl: u32, lal: u32, lol: u32) -> c_int;
    fn xkb_state_serialize_layout(state: *mut c_void, components: c_int) -> u32;
    fn xkb_state_key_get_one_sym(state: *mut c_void, key: u32) -> u32;
    fn xkb_state_mod_name_is_active(state: *mut c_void, name: *const c_char, kind: c_int) -> c_int;
    fn xkb_keysym_to_utf32(sym: u32) -> u32;
}

const LAYOUT_EFFECTIVE: c_int = 1 << 7;
const MODS_EFFECTIVE: c_int = 1 << 3;

/// The one switched to last, for the next time.
static LAYOUT: AtomicU32 = AtomicU32::new(0);

/// Frees what the library has made.
struct Owned(*mut c_void, unsafe extern "C" fn(*mut c_void));

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: made by the library, freed once by its own function
        unsafe { self.1(self.0) }
    }
}

impl Owned {
    fn new(made: *mut c_void, free: unsafe extern "C" fn(*mut c_void)) -> io::Result<Self> {
        if made.is_null() { Err(io::Error::other("no keymap")) } else { Ok(Self(made, free)) }
    }
}

struct Keymap {
    state: Owned,
    keymap: Owned,
    _context: Owned,
    /// As they are in the file.
    names: Vec<String>,
}

fn entry(text: &str, key: &str) -> String {
    let value = text.lines().rev().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
    value.unwrap_or("").trim_matches(|c: char| c.is_whitespace() || "\"'".contains(c)).to_owned()
}

fn symbol(sym: u32, unicode: Option<char>) -> Option<Sym> {
    Some(match sym {
        0xff0d | 0xff8d => Sym::Enter,
        0xff1b => Sym::Escape,
        0xff08 => Sym::Backspace,
        // with Shift it has another one
        0xff09 | 0xfe20 => Sym::Tab,
        0xff52 | 0xff97 => Sym::Up,
        0xff54 | 0xff99 => Sym::Down,
        0xff51 | 0xff96 => Sym::Left,
        0xff53 | 0xff98 => Sym::Right,
        0xff50 | 0xff95 => Sym::Home,
        0xff57 | 0xff9c => Sym::End,
        0xff55 | 0xff9a => Sym::PageUp,
        0xff56 | 0xff9b => Sym::PageDown,
        0xff63 | 0xff9e => Sym::Insert,
        0xffff | 0xff9f => Sym::Delete,
        0xff67 => Sym::Menu,
        0xffbe..=0xffc9 => Sym::Function((sym - 0xffbd) as u8),
        _ => Sym::Char(unicode.filter(|c| !c.is_control())?),
    })
}

impl Keymap {
    /// `config` is the text of vconsole.conf.
    fn new(config: &str) -> io::Result<Self> {
        let mut layout = entry(config, "XKBLAYOUT");
        if layout.is_empty() {
            layout = entry(config, "KEYMAP").split('-').next().unwrap_or("").into();
        }
        let text = |text: String| CString::new(text).unwrap_or_default();
        let given =
            [entry(config, "XKBMODEL"), layout.clone(), entry(config, "XKBVARIANT"), entry(config, "XKBOPTIONS")];
        let given = given.map(text);
        let [model, layouts, variant, options] =
            given.each_ref().map(|text| if text.is_empty() { null() } else { text.as_ptr() });
        let names = Names { rules: null(), model, layout: layouts, variant, options };
        // SAFETY: the texts live until the call is over; null means the default
        unsafe {
            let context = Owned::new(xkb_context_new(0), xkb_context_unref)?;
            let mut keymap = xkb_keymap_new_from_names(context.0, &names, 0);
            if keymap.is_null() {
                eprintln!("[keyboard] no layout {layout}");
                keymap = xkb_keymap_new_from_names(context.0, null(), 0);
            }
            let keymap = Owned::new(keymap, xkb_keymap_unref)?;
            let state = Owned::new(xkb_state_new(keymap.0), xkb_state_unref)?;
            xkb_state_update_mask(state.0, 0, 0, 0, 0, 0, LAYOUT.load(Ordering::Relaxed));
            let names = layout.split(',').map(|name| name.trim().to_uppercase()).collect();
            Ok(Self { state, keymap, _context: context, names })
        }
    }

    /// The numbers of the library are those of the kernel and 8.
    fn update(&self, code: u16, down: bool) {
        // SAFETY: the state is valid
        unsafe { xkb_state_update_key(self.state.0, u32::from(code) + 8, c_int::from(down)) };
    }

    fn name(&self, layout: u32) -> String {
        if let Some(name) = self.names.get(layout as usize).filter(|name| !name.is_empty()) {
            return name.clone();
        }
        // SAFETY: the text belongs to the keymap
        let name = unsafe { xkb_keymap_layout_get_name(self.keymap.0, layout) };
        if name.is_null() { "?".into() } else { unsafe { CStr::from_ptr(name) }.to_string_lossy().into() }
    }

    /// `value` as the kernel has it: 0 let go, 1 pressed, 2 held.
    fn press(&self, code: u16, value: i32) -> Vec<Press> {
        const KEY_MENU: u16 = 139;
        if value == 0 {
            self.update(code, false);
            return Vec::new();
        }
        if code == KEY_MENU {
            return if value == 1 { vec![Press::Key(Sym::Menu.into())] } else { Vec::new() };
        }
        let mut news = Vec::new();
        if value == 1 {
            self.update(code, true);
            // SAFETY: the state is valid
            let layout = unsafe { xkb_state_serialize_layout(self.state.0, LAYOUT_EFFECTIVE) };
            if LAYOUT.swap(layout, Ordering::Relaxed) != layout {
                news.push(Press::Layout(self.name(layout)));
            }
        }
        // SAFETY: the state is valid, the names are texts of C
        let held =
            |name: &CStr| unsafe { xkb_state_mod_name_is_active(self.state.0, name.as_ptr(), MODS_EFFECTIVE) > 0 };
        let sym = unsafe { xkb_state_key_get_one_sym(self.state.0, u32::from(code) + 8) };
        let unicode = char::from_u32(unsafe { xkb_keysym_to_utf32(sym) }).filter(|c| *c != '\0');
        if let Some(sym) = symbol(sym, unicode) {
            let (shift, ctrl, alt) = (held(c"Shift"), held(c"Control"), held(c"Mod1"));
            news.push(Press::Key(Typed { sym, shift, ctrl, alt, repeats: value == 2 }));
        }
        news
    }
}

// --- the devices ---

const KEY_MAX: usize = 0x2ff;
const EVENT: usize = size_of::<libc::input_event>();
type Keys = [u8; KEY_MAX / 8 + 1];

fn has(keys: &Keys, code: u16) -> bool {
    keys[usize::from(code) / 8] >> (code % 8) & 1 == 1
}

/// The keys a device has, or those that are held.
fn keys_of(device: &File, request: u32) -> Option<Keys> {
    let mut keys = [0; KEY_MAX / 8 + 1];
    let request = 0x8000_4500 | request | (keys.len() as u32) << 16;
    // SAFETY: the kernel writes at most the size that is part of the request
    (unsafe { libc::ioctl(raw(device), request as _, keys.as_mut_ptr()) } >= 0).then_some(keys)
}

const HAS: u32 = 0x21;
const HOLDS: u32 = 0x18;

/// Letters, space and Shift; a remote control has not all of them.
fn is_keyboard(device: &File) -> bool {
    let Some(keys) = keys_of(device, HAS) else { return false };
    (16..=25).chain(30..=38).chain(44..=50).chain([57, 42]).all(|code| has(&keys, code))
}

/// EVIOCGRAB: while it is ours nobody else gets its keys. It is given back when it is closed.
fn take(device: &File) -> bool {
    // SAFETY: the argument is a number
    unsafe { libc::ioctl(raw(device), 0x4004_4590u32 as _, 1 as c_int) == 0 }
}

fn keyboards() -> Vec<File> {
    let files = std::fs::read_dir("/dev/input").into_iter().flatten().flatten();
    let events = files.filter(|file| file.file_name().to_string_lossy().starts_with("event"));
    let open = |path| File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok();
    events.filter_map(|file| open(file.path())).filter(|device| is_keyboard(device) && take(device)).collect()
}

fn changed() -> Option<SystemTime> {
    std::fs::metadata("/dev/input").ok()?.modified().ok()
}

/// The keyboards as they are now, until one comes or goes. False if the viewer has left.
fn follow(left: &UnixStream, tell: &dyn Fn(Press)) -> io::Result<bool> {
    const MODIFIERS: [u16; 8] = [42, 54, 29, 97, 56, 100, 125, 126];
    let before = changed();
    let devices = keyboards();
    let keymap = Keymap::new(&std::fs::read_to_string("/etc/vconsole.conf").unwrap_or_default())?;
    for keys in devices.iter().filter_map(|device| keys_of(device, HOLDS)) {
        MODIFIERS.iter().filter(|code| has(&keys, **code)).for_each(|code| keymap.update(*code, true));
    }
    loop {
        // more keyboards than that nobody uses at once
        let mut files: [RawFd; 9] = [-1; 9];
        files[0] = raw(left);
        files[1..].iter_mut().zip(&devices).for_each(|(file, device)| *file = raw(device));
        let ready = wait(files, Some(Duration::from_secs(1)))?;
        if ready[0] {
            return Ok(false);
        }
        for mut device in devices.iter().take(8) {
            let mut bytes = [0; 16 * EVENT];
            while let Ok(n) = device.read(&mut bytes) {
                for event in bytes[..n].as_chunks::<EVENT>().0 {
                    // type, code and value are the last eight bytes on 32 and 64 bit
                    let [.., k0, k1, c0, c1, v0, v1, v2, v3] = *event;
                    if u16::from_ne_bytes([k0, k1]) == 1 {
                        let value = i32::from_ne_bytes([v0, v1, v2, v3]);
                        keymap.press(u16::from_ne_bytes([c0, c1]), value).into_iter().for_each(tell);
                    }
                }
                if n == 0 {
                    break;
                }
            }
        }
        if changed() != before {
            return Ok(true);
        }
    }
}

/// What libstb-hal writes for a key in its window: a code of the kernel or a character, and what is held with it.
fn from_window(bytes: [u8; 12]) -> Option<Typed> {
    let number = |at: usize| u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let (code, unicode, held) = (number(0), number(4), number(8));
    let sym = match code {
        0 => Sym::Char(char::from_u32(unicode)?),
        1 => Sym::Escape,
        14 => Sym::Backspace,
        15 => Sym::Tab,
        28 => Sym::Enter,
        59..=68 => Sym::Function((code - 58) as u8),
        87 | 88 => Sym::Function((code - 76) as u8),
        102 => Sym::Home,
        103 => Sym::Up,
        104 => Sym::PageUp,
        105 => Sym::Left,
        106 => Sym::Right,
        107 => Sym::End,
        108 => Sym::Down,
        109 => Sym::PageDown,
        110 => Sym::Insert,
        111 => Sym::Delete,
        _ => return None,
    };
    Some(Typed { sym, shift: held & 1 != 0, ctrl: held & 2 != 0, alt: held & 4 != 0, repeats: false })
}

/// Has the keyboards until it is dropped.
pub struct Keyboard {
    _here: UnixStream,
}

impl Keyboard {
    fn start(run: impl FnOnce(UnixStream) + Send + 'static) -> io::Result<Self> {
        let (here, there) = UnixStream::pair()?;
        std::thread::Builder::new().name("keyboard".into()).spawn(move || run(there))?;
        Ok(Self { _here: here })
    }

    /// Those of the box.
    pub fn open(tell: impl Fn(Press) + Send + 'static) -> io::Result<Self> {
        Self::start(move |left| {
            loop {
                match follow(&left, &tell) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(e) => return eprintln!("[keyboard] {e}"),
                }
            }
        })
    }

    /// That of the window. The answer is where libstb-hal has to write.
    pub fn of_window(tell: impl Fn(Press) + Send + 'static) -> io::Result<(Self, OwnedFd)> {
        let (mut reader, writer) = io::pipe()?;
        let keyboard = Self::start(move |left| {
            while let Ok([true, false]) = wait([raw(&reader), raw(&left)], None) {
                let mut bytes = [0; 12];
                if reader.read_exact(&mut bytes).is_err() {
                    return;
                }
                from_window(bytes).map(Press::Key).into_iter().for_each(&tell);
            }
        })?;
        Ok((keyboard, writer.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GERMAN: &str = "KEYMAP=xx\nXKBLAYOUT=\"de,us\"\nXKBOPTIONS=grp:alt_shift_toggle\n";

    #[test]
    fn reads_the_file() {
        assert_eq!(entry(GERMAN, "XKBLAYOUT"), "de,us");
        assert_eq!(entry(GERMAN, "XKB"), "");
    }

    #[test]
    fn keys_of_a_layout() {
        let Ok(keymap) = Keymap::new(GERMAN) else { return };
        if keymap.press(26, 1) != [Press::Key(Sym::Char('ü').into())] {
            // no layouts on this machine
            return;
        }
        let tap = |code| (keymap.press(code, 1), keymap.press(code, 0)).0;
        assert_eq!(tap(28), [Press::Key(Sym::Enter.into())]);
        keymap.press(29, 1);
        assert_eq!(tap(46), [Press::Key(Typed { ctrl: true, ..Sym::Char('c').into() })]);
        keymap.press(29, 0);
        // AltGr
        keymap.press(100, 1);
        assert_eq!(tap(16), [Press::Key(Sym::Char('@').into())]);
        keymap.press(100, 0);
        keymap.press(56, 1);
        assert_eq!(keymap.press(42, 1), [Press::Layout("US".into())]);
        keymap.press(42, 0);
        keymap.press(56, 0);
        assert_eq!(tap(26), [Press::Key(Sym::Char('[').into())]);
        LAYOUT.store(0, Ordering::Relaxed);
    }

    #[test]
    fn keys_of_the_window() {
        let key = |code: u32, unicode: u32, held: u32| {
            from_window([code, unicode, held].map(u32::to_ne_bytes).as_flattened().try_into().unwrap())
        };
        assert_eq!(key(0, 0xe4, 0), Some(Sym::Char('ä').into()));
        assert_eq!(key(0, 99, 2), Some(Typed { ctrl: true, ..Sym::Char('c').into() }));
        assert_eq!(key(88, 0, 0), Some(Sym::Function(12).into()));
        assert_eq!(key(500, 0, 0), None);
    }
}
