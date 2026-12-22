use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;

/// The values are those of the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    Up = 0,
    Down = 1,
    Repeat = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: u16,
    pub state: KeyState,
}

const EVENT: usize = size_of::<libc::input_event>();
const EV_KEY: u16 = 1;

/// The keys that libstb-hal gathers from the window, remotes, gamepads and CEC.
pub struct Input {
    fifo: File,
    buf: Vec<u8>,
}

impl Input {
    /// After `Hal::open`, which creates the FIFO.
    pub fn open() -> io::Result<Self> {
        let fifo = File::options()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open("/tmp/neutrino.input")?;
        Ok(Self { fifo, buf: Vec::new() })
    }

    /// Waits up to `timeout_ms` (-1: without end) and returns what has come.
    pub fn wait(&mut self, timeout_ms: i32) -> io::Result<Vec<KeyEvent>> {
        let mut p = libc::pollfd { fd: self.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd
        if unsafe { libc::poll(&mut p, 1, timeout_ms) } < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == ErrorKind::Interrupted { Ok(Vec::new()) } else { Err(e) };
        }
        let mut chunk = [0; 16 * EVENT];
        loop {
            match self.fifo.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let whole = self.buf.len() / EVENT * EVENT;
        let events = self.buf[..whole].as_chunks::<EVENT>().0.iter().filter_map(|raw| parse(raw)).collect();
        self.buf.drain(..whole);
        Ok(events)
    }
}

impl AsRawFd for Input {
    fn as_raw_fd(&self) -> RawFd {
        self.fifo.as_raw_fd()
    }
}

fn parse(raw: &[u8]) -> Option<KeyEvent> {
    // type, code and value are the last eight bytes on 32 and 64 bit
    let tail = &raw[raw.len() - 8..];
    let kind = u16::from_ne_bytes([tail[0], tail[1]]);
    let code = u16::from_ne_bytes([tail[2], tail[3]]);
    let state = match i32::from_ne_bytes([tail[4], tail[5], tail[6], tail[7]]) {
        0 => KeyState::Up,
        1 => KeyState::Down,
        2 => KeyState::Repeat,
        _ => return None,
    };
    (kind == EV_KEY).then_some(KeyEvent { code, state })
}

const KEY_EXIT: usize = 174;
const KEY_MAX: usize = 0x2ff;

/// The exit key of the remote controls, read beside a program that has the keys.
pub struct ExitKey {
    devices: Vec<File>,
}

impl ExitKey {
    pub fn open() -> Self {
        let files = std::fs::read_dir("/dev/input").into_iter().flatten().flatten();
        let events = files.filter(|file| file.file_name().to_string_lossy().starts_with("event"));
        let open = |path| File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok();
        Self { devices: events.filter_map(|file| open(file.path())).filter(has_exit).collect() }
    }

    /// Since the last time.
    pub fn was_pressed(&mut self) -> bool {
        let mut pressed = false;
        self.devices.retain_mut(|device| {
            let mut raw = [0; 16 * EVENT];
            loop {
                match device.read(&mut raw) {
                    Ok(n) if n > 0 => {
                        let events = raw[..n].as_chunks::<EVENT>().0.iter().filter_map(|raw| parse(raw));
                        let exit = KeyEvent { code: KEY_EXIT as u16, state: KeyState::Down };
                        pressed |= events.into_iter().any(|event| event == exit);
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                    // it was unplugged
                    _ => return false,
                }
            }
        });
        pressed
    }
}

fn has_exit(device: &File) -> bool {
    let mut keys = [0u8; KEY_MAX / 8 + 1];
    // EVIOCGBIT(EV_KEY, size)
    let request = 0x8000_4520 | u32::from(EV_KEY) | (keys.len() as u32) << 16;
    // SAFETY: the kernel writes at most the size that is part of the request
    let got = unsafe { libc::ioctl(device.as_raw_fd(), request as _, keys.as_mut_ptr()) };
    got >= 0 && keys[KEY_EXIT / 8] & 1 << (KEY_EXIT % 8) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: u16, code: u16, value: i32) -> Vec<u8> {
        let mut v = vec![0; EVENT - 8];
        v.extend(kind.to_ne_bytes());
        v.extend(code.to_ne_bytes());
        v.extend(value.to_ne_bytes());
        v
    }

    #[test]
    fn keys_only() {
        assert_eq!(parse(&raw(1, 103, 1)), Some(KeyEvent { code: 103, state: KeyState::Down }));
        assert_eq!(parse(&raw(1, 103, 2)), Some(KeyEvent { code: 103, state: KeyState::Repeat }));
        assert_eq!(parse(&raw(0, 0, 0)), None);
        assert_eq!(parse(&raw(1, 103, 7)), None);
    }
}
