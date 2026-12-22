//! Whole packets of a set of PIDs, as a recording needs them.

use crate::frontend::open_device;
use crate::psi::Demux;
use crate::{Error, Result, sys};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::time::Duration;

pub const PACKET: usize = 188;

/// What one call of `PacketReader::read` brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packets {
    /// So many bytes, whole packets.
    Data(usize),
    /// Nothing within the time.
    None,
    /// The buffer of the demux ran over and what was in it is lost; reading goes on.
    Lost,
}

/// Reads the packets of several PIDs from one demux; closing it ends the filter.
#[derive(Debug)]
pub struct PacketReader {
    device: File,
    path: PathBuf,
    pids: Vec<u16>,
}

impl PacketReader {
    /// `buffer` is the size of the demux buffer in bytes, which bridges the time between two calls of `read`.
    pub fn open(demux: Demux, buffer: usize) -> Result<Self> {
        let path = PathBuf::from(format!("/dev/dvb/adapter{}/demux{}", demux.adapter, demux.number));
        let device = open_device(&path)?;
        // a driver that does not take the size works with its own
        let _ = sys::set_demux_buffer(&device, buffer);
        Ok(Self { device, path, pids: Vec::new() })
    }

    /// Exactly these from now on; the others go on without a gap. The first call starts the filter with the first PID.
    /// A demux has only so many filters: the answer is how many of the others it did not take.
    pub fn set_pids(&mut self, pids: &[u16]) -> Result<usize> {
        if let Some(pid) = pids.iter().find(|pid| !is_stream_pid(**pid)) {
            return Err(Error::io(&self.path, std::io::Error::other(format!("no PID of a stream: {pid:#x}"))));
        }
        let (gone, new) = difference(&self.pids, pids);
        let mut refused = 0;
        for pid in new {
            if self.pids.is_empty() {
                sys::set_packet_filter(&self.device, pid).map_err(|e| Error::io(&self.path, e))?;
                sys::start_demux(&self.device).map_err(|e| Error::io(&self.path, e))?;
            } else if sys::add_pid(&self.device, pid).is_err() {
                refused += 1;
                continue;
            }
            self.pids.push(pid);
        }
        for pid in gone {
            sys::remove_pid(&self.device, pid).map_err(|e| Error::io(&self.path, e))?;
            self.pids.retain(|&known| known != pid);
        }
        Ok(refused)
    }

    /// Fills the front of `buffer`, which has room for one packet at least.
    pub fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<Packets> {
        let timeout = Timespec { tv_sec: timeout.as_secs() as _, tv_nsec: timeout.subsec_nanos() as _ };
        match poll(&mut [PollFd::new(&self.device, PollFlags::IN | PollFlags::PRI)], Some(&timeout)) {
            Ok(0) | Err(Errno::INTR) => return Ok(Packets::None),
            // an overflow comes as an error, which read() then names and clears
            Ok(_) => {}
            Err(e) => return Err(Error::io(&self.path, e)),
        }
        let room = buffer.len() - buffer.len() % PACKET;
        match self.device.read(&mut buffer[..room]) {
            Ok(0) => Err(Error::io(&self.path, std::io::Error::from(ErrorKind::UnexpectedEof))),
            Ok(len) => Ok(Packets::Data(len)),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(Packets::None),
            Err(e) if e.raw_os_error() == Some(Errno::OVERFLOW.raw_os_error()) => Ok(Packets::Lost),
            Err(e) => Err(Error::io(&self.path, e)),
        }
    }
}

/// Below are the tables, 0x1fff is stuffing.
pub fn is_stream_pid(pid: u16) -> bool {
    (0x10..0x1fff).contains(&pid)
}

/// What is no longer in the set and what is new in it.
fn difference(old: &[u16], new: &[u16]) -> (Vec<u16>, Vec<u16>) {
    let gone = old.iter().copied().filter(|pid| !new.contains(pid)).collect();
    let mut added: Vec<u16> = Vec::new();
    for &pid in new {
        if !old.contains(&pid) && !added.contains(&pid) {
            added.push(pid);
        }
    }
    (gone, added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_sets() {
        assert_eq!(difference(&[], &[5, 6, 5]), (vec![], vec![5, 6]));
        assert_eq!(difference(&[5, 6, 7], &[7, 8, 5]), (vec![6], vec![8]));
        assert_eq!([0, 1, 0xf, 0x10, 0x1ffe, 0x1fff].map(is_stream_pid), [false, false, false, true, true, false]);
    }
}
