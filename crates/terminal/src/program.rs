//! A program on a pseudo terminal.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Of a terminal in cells, and of a cell in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub rows: usize,
    pub cell: (usize, usize),
}

/// Waits until one of them has something, or for so long. The answer is what became of each.
pub fn wait<const N: usize>(files: [RawFd; N], time: Option<Duration>) -> io::Result<[bool; N]> {
    let mut polled = files.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    let time = time.map_or(-1, |time| time.as_millis().min(i32::MAX as u128) as i32);
    // SAFETY: the array is valid and as long as it says
    if unsafe { libc::poll(polled.as_mut_ptr(), N as libc::nfds_t, time) } < 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::Interrupted { Ok([false; N]) } else { Err(e) };
    }
    Ok(polled.map(|p| p.revents != 0))
}

fn open(size: Size) -> io::Result<(OwnedFd, OwnedFd)> {
    let (mut ours, mut theirs) = (-1, -1);
    let short = |n: usize| n.min(usize::from(u16::MAX)) as u16;
    let window = libc::winsize {
        ws_row: short(size.rows),
        ws_col: short(size.columns),
        ws_xpixel: short(size.columns * size.cell.0),
        ws_ypixel: short(size.rows * size.cell.1),
    };
    // SAFETY: the pointers are valid; the descriptors are new and nobody else has them
    unsafe {
        if libc::openpty(&mut ours, &mut theirs, std::ptr::null_mut(), std::ptr::null_mut(), &window) < 0 {
            return Err(io::Error::last_os_error());
        }
        let files = (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs));
        libc::fcntl(ours, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(ours, libc::F_SETFL, libc::O_NONBLOCK);
        Ok(files)
    }
}

/// Runs the script in a session of its own. The answer is our end of its terminal.
pub fn start(script: &Path, size: Size) -> io::Result<(File, Child)> {
    let (ours, theirs) = open(size)?;
    let home = std::env::home_dir().filter(|home| home.is_dir()).unwrap_or_else(|| "/".into());
    let mut command = Command::new("/bin/sh");
    command.arg(script).env("TERM", "xterm-256color").env("COLORTERM", "truecolor").env("HOME", &home);
    command.env_remove("LINES").env_remove("COLUMNS").current_dir(home);
    // the keyboard types UTF-8, which programs do not take in the C locale
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let kind = set("LC_ALL").or_else(|| set("LC_CTYPE")).or_else(|| set("LANG")).unwrap_or_default().to_lowercase();
    if !kind.contains("utf-8") && !kind.contains("utf8") {
        command.env_remove("LC_ALL").env("LC_CTYPE", "C.UTF-8");
    }
    command.stdin(Stdio::from(theirs.try_clone()?)).stdout(Stdio::from(theirs.try_clone()?)).stderr(theirs);
    let prepare = || {
        // SAFETY: only system calls, as between fork and exec there is nothing else to use
        unsafe {
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC);
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    };
    // SAFETY: as above
    unsafe { command.pre_exec(prepare) };
    Ok((File::from(ours), command.spawn()?))
}

/// Ends a program whose terminal has gone. One that does not mind has a second before it is killed.
pub fn end(child: &mut Child) {
    let group = child.id() as i32;
    for _ in 0..20 {
        match child.try_wait() {
            Ok(None) => {}
            _ => return,
        }
        // SAFETY: sends a signal to the group of a child that was not waited for yet
        unsafe { libc::kill(-group, libc::SIGHUP) };
        std::thread::sleep(Duration::from_millis(50));
    }
    // SAFETY: as above
    unsafe { libc::kill(-group, libc::SIGKILL) };
    let _ = child.wait();
}

pub fn raw(file: &impl AsRawFd) -> RawFd {
    file.as_raw_fd()
}
