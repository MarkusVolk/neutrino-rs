//! Where the packets of a recording come from.

use nn_dvb::ts::{PacketReader, Packets};
use std::io::{Error, Result};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// So many bytes, whole packets.
    Data(usize),
    /// Nothing within the time.
    None,
    /// Something was lost, reading goes on.
    Lost,
    /// Nothing will come any more.
    End,
}

/// A transport stream. The demux is one; for a web channel it is what makes a transport stream of the address, with its
/// own tables in it, see `Job::pmt`.
pub trait Source: Send {
    /// Exactly these from now on, also while it runs; how many it could not take. A source without a choice takes no
    /// notice.
    fn set_pids(&mut self, pids: &[u16]) -> Result<usize>;

    /// Waits no longer than `timeout`, so that a recording can be stopped.
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<Read>;
}

impl Source for PacketReader {
    fn set_pids(&mut self, pids: &[u16]) -> Result<usize> {
        PacketReader::set_pids(self, pids).map_err(Error::other)
    }

    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<Read> {
        const SMALL: usize = 64 << 10;
        const PAUSE: Duration = Duration::from_millis(20);
        match PacketReader::read(self, buffer, timeout).map_err(Error::other)? {
            Packets::Data(length) => {
                // the demux wakes up for every few packets; its buffer holds seconds
                if length < SMALL.min(buffer.len() / 2) {
                    std::thread::sleep(PAUSE);
                }
                Ok(Read::Data(length))
            }
            Packets::None => Ok(Read::None),
            Packets::Lost => Ok(Read::Lost),
        }
    }
}
