//! Drives that are plugged in and pulled out, as the kernel tells it.

use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Command;
use std::time::Duration;

/// The events of a drive come one after the other; one look is enough for them all.
const QUIET: Duration = Duration::from_millis(400);

fn listen() -> io::Result<OwnedFd> {
    let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC;
    // SAFETY: plain calls; the address is as long as said and all zero is a valid one
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_KOBJECT_UEVENT);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let mut address: libc::sockaddr_nl = mem::zeroed();
        address.nl_family = libc::AF_NETLINK as _;
        address.nl_groups = 1;
        let size = mem::size_of_val(&address) as libc::socklen_t;
        if libc::bind(fd.as_raw_fd(), (&raw const address).cast(), size) < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }
}

fn is_of_drive(message: &[u8]) -> bool {
    message.split(|byte| *byte == 0).any(|part| part == b"SUBSYSTEM=block")
}

/// Waits for messages; None once it has been quiet for so long.
fn next(fd: &OwnedFd, wait: Option<Duration>) -> io::Result<Option<bool>> {
    let mut poll = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let time = wait.map_or(-1, |time| time.as_millis() as libc::c_int);
    let mut message = [0u8; 8192];
    // SAFETY: one entry, and the buffer is as long as said
    let length = unsafe {
        match libc::poll(&mut poll, 1, time) {
            0 => return Ok(None),
            1.. => libc::recv(fd.as_raw_fd(), message.as_mut_ptr().cast(), message.len(), 0),
            _ => -1,
        }
    };
    if length < 0 {
        let e = io::Error::last_os_error();
        return match e.raw_os_error() {
            // too many at once: something has changed for sure
            Some(libc::ENOBUFS) => Ok(Some(true)),
            Some(libc::EINTR) => Ok(Some(false)),
            _ => Err(e),
        };
    }
    Ok(Some(is_of_drive(&message[..length as usize])))
}

/// Calls each time drives have come or gone, on a thread of its own, until that says false.
pub fn watch(mut changed: impl FnMut() -> bool + Send + 'static) -> io::Result<()> {
    let fd = listen()?;
    std::thread::Builder::new().name("drives-watch".into()).spawn(move || {
        loop {
            match next(&fd, None) {
                Ok(Some(true)) => {}
                Ok(_) => continue,
                Err(e) => return eprintln!("[drives] no more news of drives: {e}"),
            }
            while matches!(next(&fd, Some(QUIET)), Ok(Some(_))) {}
            // lsblk asks udev, which has to look at the new ones first
            let _ = Command::new("udevadm").args(["settle", "--timeout=10"]).status();
            if !changed() {
                return;
            }
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drives() {
        assert!(is_of_drive(b"add@/devices/x/sdb\0ACTION=add\0SUBSYSTEM=block\0DEVTYPE=disk\0"));
        assert!(!is_of_drive(b"add@/devices/x/input5\0ACTION=add\0SUBSYSTEM=input\0"));
        assert!(!is_of_drive(b"libudev\0\xfe\xed"));
    }
}
