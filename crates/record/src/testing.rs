use crate::Source;
use crate::source::Read;
use nn_dvb::ts::PACKET;
use std::fs;
use std::io::Result;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A directory of its own for a test, gone at the end.
pub struct Dir(PathBuf);

impl Dir {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nn-record-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A packet with a payload; its number counts to 15.
pub fn packet(pid: u16, number: u8) -> [u8; PACKET] {
    let mut packet = [number; PACKET];
    packet[0] = 0x47;
    packet[1..3].copy_from_slice(&pid.to_be_bytes());
    packet[3] = 0x10 | number & 0xf;
    packet
}

/// A source that does what it was told, then ends, or waits if it is endless. The packets have the first of its PIDs.
#[derive(Default)]
pub struct Script {
    pub steps: std::vec::IntoIter<Read>,
    pub endless: bool,
    pub number: u8,
    pub pids: Vec<u16>,
    /// Every set of PIDs it was given.
    pub given: Arc<Mutex<Vec<Vec<u16>>>>,
}

impl Script {
    pub fn new(steps: Vec<Read>) -> Self {
        Self { steps: steps.into_iter(), ..Default::default() }
    }

    pub fn endless(self) -> Self {
        Self { endless: true, ..self }
    }
}

impl Source for Script {
    fn set_pids(&mut self, pids: &[u16]) -> Result<usize> {
        self.pids = pids.to_vec();
        self.given.lock().unwrap().push(pids.to_vec());
        Ok(0)
    }

    fn read(&mut self, buffer: &mut [u8], _: Duration) -> Result<Read> {
        let step = self.steps.next().unwrap_or(if self.endless { Read::None } else { Read::End });
        if let Read::Data(length) = step {
            for slot in buffer[..length].chunks_mut(PACKET) {
                slot.copy_from_slice(&packet(self.pids[0], self.number));
                self.number = self.number.wrapping_add(1);
            }
        } else {
            std::thread::yield_now();
        }
        Ok(step)
    }
}
