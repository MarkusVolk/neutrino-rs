use crate::{Error, Result};
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Ends the waiting of one zap from another thread, at once. It stays cancelled: every zap gets its own.
#[derive(Clone, Debug)]
pub struct Cancel(Arc<OwnedFd>);

impl Cancel {
    pub fn new() -> io::Result<Self> {
        Ok(Self(Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?)))
    }

    pub fn cancel(&self) {
        // fails only when the counter is full, and then it is cancelled already
        let _ = rustix::io::write(&*self.0, &1u64.to_ne_bytes());
    }

    pub fn is_cancelled(&self) -> bool {
        let mut fds = [PollFd::new(&*self.0, PollFlags::IN)];
        matches!(poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })), Ok(1))
    }

    /// Does nothing for a while; false when it was cancelled.
    pub fn sleep(&self, time: Duration) -> bool {
        matches!(self.wait(&*self.0, Instant::now() + time, "sleep"), Err(Error::Timeout(_)))
    }

    /// The same for a caller that gives up with an error.
    pub(crate) fn pause(&self, time: Duration) -> Result<()> {
        if self.sleep(time) { Ok(()) } else { Err(Error::Cancelled) }
    }

    /// Waits until the device has something to read.
    pub(crate) fn wait(&self, device: impl AsFd, deadline: Instant, what: &'static str) -> Result<()> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let left = Timespec { tv_sec: left.as_secs() as _, tv_nsec: left.subsec_nanos() as _ };
            let mut fds = [
                PollFd::new(&*self.0, PollFlags::IN),
                PollFd::from_borrowed_fd(device.as_fd(), PollFlags::IN | PollFlags::PRI),
            ];
            match poll(&mut fds, Some(&left)) {
                Ok(0) => return Err(Error::Timeout(what)),
                Ok(_) if !fds[0].revents().is_empty() => return Err(Error::Cancelled),
                Ok(_) if fds[1].revents().intersects(PollFlags::IN | PollFlags::PRI) => return Ok(()),
                // an error without data stays: waiting on would spin
                Ok(_) => return Err(Error::io(what, io::Error::other("device failed"))),
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(Error::io(what, e)),
            }
        }
    }
}

/// There is something to read once it is cancelled.
impl AsFd for Cancel {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_ends_by_data_cancel_and_time() {
        let cancel = Cancel::new().unwrap();
        let device = Cancel::new().unwrap();
        let soon = || Instant::now() + Duration::from_millis(5);
        assert!(matches!(cancel.wait(&*device.0, soon(), "x"), Err(Error::Timeout("x"))));
        device.cancel();
        assert!(cancel.wait(&*device.0, soon(), "x").is_ok());
        assert!(!cancel.is_cancelled());
        assert!(cancel.sleep(Duration::from_millis(1)));
        cancel.clone().cancel();
        assert!(cancel.is_cancelled());
        assert!(!cancel.sleep(Duration::from_secs(60)));
        assert!(matches!(cancel.pause(Duration::from_secs(60)), Err(Error::Cancelled)));
        assert!(Cancel::new().unwrap().pause(Duration::from_millis(1)).is_ok());
        let far = Instant::now() + Duration::from_secs(60);
        assert!(matches!(cancel.wait(&*device.0, far, "x"), Err(Error::Cancelled)));
    }
}
