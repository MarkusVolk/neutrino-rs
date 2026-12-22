//! From the source to the file, on two threads: one must never wait for the drive, as the demux holds only seconds.

use crate::Source;
use crate::source::Read;
use nn_dvb::ts::PACKET;
use rustix::fs::{Advice, fadvise, fstatvfs};
use rustix::io::Errno;
use std::fs::File;
use std::io;
use std::num::NonZeroU64;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// A player just behind the end of the file needs it to grow in steps no longer than it can bridge.
const WRITE_INTERVAL: Duration = Duration::from_millis(250);

/// The file grows in the memory of the system, and in such steps on the drive: large ones suit a USB disk, and less is
/// lost by a power cut than the system would hold back by itself.
const SYNC_STEP: u64 = 4 << 20;

const READ_SIZE: usize = 1360 * PACKET;
const READ_TIMEOUT: Duration = Duration::from_millis(50);

/// Why a recording ended without being stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    DiskFull,
    /// The file system has no longer files, as FAT with 4 GB. A new recording can follow.
    FileTooLong,
    /// The drive failed or was removed.
    Drive,
    /// The source has nothing more.
    SourceEnded,
    SourceFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    pub why: Why,
    /// What the system said.
    pub detail: String,
}

/// How a recording is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Bytes in the file.
    pub size: u64,
    /// Bytes left on the drive, as of the last look; None before the first.
    pub free: Option<u64>,
    /// How often data was lost before it came here.
    pub lost: u64,
    /// How often data was lost because the drive did not keep up.
    pub slow: u64,
    /// Damaged packets and gaps in the numbers of the packets.
    pub errors: u64,
    /// How many PIDs the source could not take.
    pub refused: u64,
    /// None while it runs.
    pub end: Option<End>,
}

#[derive(Default)]
struct Queue {
    data: Vec<u8>,
    /// New tables for the start of the file.
    tables: Option<Vec<u8>>,
    pids: Option<Vec<u16>>,
    stop: bool,
    /// The reader has left.
    complete: bool,
    end: Option<End>,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    /// There is something to write.
    filled: Condvar,
    /// There is room again.
    emptied: Condvar,
    size: AtomicU64,
    free: AtomicU64,
    lost: AtomicU64,
    slow: AtomicU64,
    errors: AtomicU64,
    refused: AtomicU64,
    clear: AtomicU64,
    scrambled: AtomicU64,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        // nothing panics while it holds the lock, and if it did, the data is still worth writing
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self, why: Why, detail: impl ToString) {
        let mut queue = self.lock();
        queue.end.get_or_insert(End { why, detail: detail.to_string() });
        self.filled.notify_all();
        self.emptied.notify_all();
    }
}

pub(crate) struct Engine {
    shared: Arc<Shared>,
    reader: Option<JoinHandle<Box<dyn Source>>>,
    writer: Option<JoinHandle<()>>,
}

impl Engine {
    /// `head` stands at the start of the file. Scrambling is watched on the first PID.
    pub fn start(
        mut source: Box<dyn Source>,
        file: File,
        head: &[u8],
        pids: &[u16],
        buffer: usize,
    ) -> Result<Self, (Why, io::Error)> {
        file.write_all_at(head, 0).map_err(|e| (why(&e), e))?;
        let refused = source.set_pids(pids).map_err(|e| (Why::SourceFailed, e))?;
        let shared = Arc::new(Shared::default());
        shared.refused.store(refused as u64, Relaxed);
        shared.size.store(head.len() as u64, Relaxed);
        let limit = buffer.max(2 * READ_SIZE);
        let mut engine = Self { shared: shared.clone(), reader: None, writer: None };
        let (watched, for_reader) = (pids.first().copied(), shared.clone());
        let builder = |name: &str| thread::Builder::new().name(name.into());
        // if the second thread does not start, dropping the engine ends the first
        let writer = builder("n:rec-write").spawn(move || Writer::new(file, &shared).run(limit / 2));
        engine.writer = Some(writer.map_err(|e| (Why::Drive, e))?);
        let reader = builder("n:rec-read").spawn(move || {
            read(&mut *source, &for_reader, limit, watched);
            for_reader.lock().complete = true;
            for_reader.filled.notify_all();
            source
        });
        match reader {
            Ok(reader) => engine.reader = Some(reader),
            Err(e) => {
                engine.shared.lock().complete = true;
                return Err((Why::SourceFailed, e));
            }
        }
        Ok(engine)
    }

    pub fn status(&self) -> Status {
        let get = |value: &AtomicU64| value.load(Relaxed);
        let shared = &self.shared;
        Status {
            size: get(&shared.size),
            // stored with one more, as 0 means not known
            free: NonZeroU64::new(get(&shared.free)).map(|free| free.get() - 1),
            lost: get(&shared.lost),
            slow: get(&shared.slow),
            errors: get(&shared.errors),
            refused: get(&shared.refused),
            end: shared.lock().end.clone(),
        }
    }

    /// Whether most of what came since the last call was scrambled.
    pub fn scrambled(&self) -> bool {
        let take = |value: &AtomicU64| value.swap(0, Relaxed);
        take(&self.shared.scrambled) > take(&self.shared.clear)
    }

    /// The reader takes over the PIDs, the writer the tables.
    pub fn change(&self, pids: Vec<u16>, tables: Vec<u8>) {
        let mut queue = self.shared.lock();
        (queue.pids, queue.tables) = (Some(pids), Some(tables));
        self.shared.filled.notify_all();
    }

    /// Writes what is there and closes the file. The source can go on with another one.
    pub fn stop(mut self) -> (Option<Box<dyn Source>>, Status) {
        let source = self.join();
        (source, self.status())
    }

    fn join(&mut self) -> Option<Box<dyn Source>> {
        self.shared.lock().stop = true;
        self.shared.emptied.notify_all();
        self.shared.filled.notify_all();
        let source = self.reader.take().and_then(|reader| reader.join().ok());
        // a reader that panicked did not say so itself
        self.shared.lock().complete = true;
        self.shared.filled.notify_all();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        source
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.join();
    }
}

fn read(source: &mut dyn Source, shared: &Shared, limit: usize, watched: Option<u16>) {
    let mut buffer = vec![0; READ_SIZE];
    let mut check = PacketCheck::new(watched);
    let mut was_full = false;
    loop {
        let mut queue = shared.lock();
        if queue.stop || queue.end.is_some() {
            return;
        }
        if queue.data.len() + READ_SIZE > limit {
            // the demux has to hold what comes meanwhile
            was_full = true;
            drop(shared.emptied.wait_timeout(queue, READ_TIMEOUT));
            continue;
        }
        let pids = queue.pids.take();
        drop(queue);
        if let Some(pids) = pids {
            // what runs already goes on
            shared.refused.store(source.set_pids(&pids).unwrap_or(1) as u64, Relaxed);
        }
        match source.read(&mut buffer, READ_TIMEOUT) {
            Ok(Read::Data(length)) => {
                was_full = false;
                let data = &buffer[..length];
                check.packets(data, shared);
                let mut queue = shared.lock();
                queue.data.extend_from_slice(data);
                shared.filled.notify_all();
            }
            Ok(Read::None) => {}
            Ok(Read::Lost) => {
                check.forget();
                let counter = if was_full { &shared.slow } else { &shared.lost };
                counter.fetch_add(1, Relaxed);
            }
            Ok(Read::End) => return shared.end(Why::SourceEnded, "no more data"),
            Err(e) => return shared.end(Why::SourceFailed, e),
        }
    }
}

struct Writer<'a> {
    file: File,
    shared: &'a Shared,
    /// Where the next data goes, and how far the drive has it for certain.
    at: u64,
    synced: u64,
}

impl<'a> Writer<'a> {
    fn new(file: File, shared: &'a Shared) -> Self {
        Self { file, shared, at: shared.size.load(Relaxed), synced: 0 }
    }

    fn run(mut self, enough: usize) {
        self.look_at_drive();
        if let Err(e) = self.work(enough) {
            // the last packet may be cut
            let _ = self.file.set_len(self.at - self.at % PACKET as u64);
            self.shared.end(why(&e), e);
        }
    }

    fn work(&mut self, enough: usize) -> io::Result<()> {
        let mut data = Vec::new();
        loop {
            let deadline = Instant::now() + WRITE_INTERVAL;
            let mut queue = self.shared.lock();
            while !queue.complete && queue.tables.is_none() && queue.data.len() < enough {
                let left = deadline.saturating_duration_since(Instant::now());
                // without data there is nothing to hurry for
                let left = if left.is_zero() && queue.data.is_empty() { WRITE_INTERVAL } else { left };
                if left.is_zero() {
                    break;
                }
                let waited = self.shared.filled.wait_timeout(queue, left);
                queue = waited.unwrap_or_else(|e| e.into_inner()).0;
            }
            std::mem::swap(&mut queue.data, &mut data);
            let (tables, complete) = (queue.tables.take(), queue.complete);
            drop(queue);
            self.shared.emptied.notify_all();

            self.append(&data)?;
            data.clear();
            if let Some(tables) = tables {
                self.file.write_all_at(&tables, 0)?;
            }
            if complete || self.at - self.synced >= SYNC_STEP {
                self.sync()?;
            }
            if complete {
                return Ok(());
            }
        }
    }

    fn append(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            match self.file.write_at(data, self.at) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(length) => {
                    self.at += length as u64;
                    self.shared.size.store(self.at, Relaxed);
                    data = &data[length..];
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_data()?;
        // a recording must not push everything else out of the memory
        let _ = fadvise(&self.file, 0, None, Advice::DontNeed);
        self.synced = self.at;
        self.look_at_drive();
        Ok(())
    }

    fn look_at_drive(&self) {
        if let Ok(drive) = fstatvfs(&self.file) {
            self.shared.free.store(drive.f_bavail.saturating_mul(drive.f_frsize) + 1, Relaxed);
        }
    }
}

/// What a failed write means. That a drive was pulled out shows as a plain I/O error.
pub(crate) fn why(error: &io::Error) -> Why {
    match Errno::from_io_error(error) {
        Some(Errno::NOSPC | Errno::DQUOT) => Why::DiskFull,
        Some(Errno::FBIG) => Why::FileTooLong,
        _ => Why::Drive,
    }
}

/// Counts what a look at the headers of the packets tells.
struct PacketCheck {
    /// The last number of each PID; more than 15 is none.
    last: Vec<u8>,
    watched: Option<u16>,
}

impl PacketCheck {
    const NONE: u8 = 0xff;

    fn new(watched: Option<u16>) -> Self {
        Self { last: vec![Self::NONE; 0x2000], watched }
    }

    /// After a known loss a gap is no news.
    fn forget(&mut self) {
        self.last.fill(Self::NONE);
    }

    fn packets(&mut self, data: &[u8], shared: &Shared) {
        let (mut errors, mut clear, mut scrambled) = (0, 0, 0);
        for packet in data.as_chunks::<PACKET>().0 {
            let pid = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
            if packet[0] != 0x47 || packet[1] & 0x80 != 0 {
                errors += 1;
                continue;
            }
            // without a payload the number does not count on
            if packet[3] & 0x10 == 0 || pid == 0x1fff {
                continue;
            }
            if self.watched == Some(pid) {
                if packet[3] & 0xc0 == 0 { clear += 1 } else { scrambled += 1 }
            }
            let number = packet[3] & 0xf;
            let last = std::mem::replace(&mut self.last[usize::from(pid)], number);
            let announced = packet[3] & 0x20 != 0 && packet[4] > 0 && packet[5] & 0x80 != 0;
            // the same number again is a packet that was sent twice
            if last != Self::NONE && !announced && number != last && number != (last + 1) & 0xf {
                errors += 1;
            }
        }
        shared.errors.fetch_add(errors, Relaxed);
        shared.clear.fetch_add(clear, Relaxed);
        shared.scrambled.fetch_add(scrambled, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Dir, Script, packet};
    use std::fs;

    fn run(name: &str, steps: Vec<Read>) -> (Vec<u8>, Status) {
        let dir = Dir::new(name);
        let path = dir.path("a.ts");
        let source = Script::new(steps);
        let engine = Engine::start(Box::new(source), File::create(&path).unwrap(), b"head", &[0x100], 0).ok().unwrap();
        while engine.status().end.is_none() {
            thread::yield_now();
        }
        let (_, status) = engine.stop();
        (fs::read(path).unwrap(), status)
    }

    #[test]
    fn everything_that_came_is_in_the_file() {
        // more than fits in the buffer at once
        let steps = vec![Read::Data(READ_SIZE); 20];
        let (data, status) = run("engine", steps);
        assert_eq!((data.len(), status.size), (4 + 20 * READ_SIZE, 4 + 20 * READ_SIZE as u64));
        assert!(data.starts_with(b"head"));
        assert!(data[4..].chunks(PACKET).enumerate().all(|(i, p)| p == packet(0x100, i as u8)));
        assert_eq!(status.end.unwrap().why, Why::SourceEnded);
        assert!(status.free.is_some() && status.errors == 0 && status.lost == 0 && status.slow == 0);
    }

    #[test]
    fn a_loss_does_not_end_it() {
        let (data, status) = run("lost", vec![Read::Data(PACKET), Read::Lost, Read::None, Read::Data(PACKET)]);
        assert_eq!((data.len(), status.lost, status.slow), (4 + 2 * PACKET, 1, 0));
    }

    #[test]
    fn a_full_drive() {
        let full = File::options().write(true).open("/dev/full").unwrap();
        let (why, _) = Engine::start(Box::new(Script::new(vec![])), full, b"head", &[1], 0).err().unwrap();
        assert_eq!(why, Why::DiskFull);
        // later, on the thread
        let full = File::options().write(true).open("/dev/full").unwrap();
        let source = Script::new(vec![Read::Data(PACKET), Read::None]).endless();
        let engine = Engine::start(Box::new(source), full, b"", &[1], 0).ok().unwrap();
        while engine.status().end.is_none() {
            thread::yield_now();
        }
        let (source, status) = engine.stop();
        assert_eq!((source.is_some(), status.end.unwrap().why), (true, Why::DiskFull));
    }

    #[test]
    fn errors_have_a_meaning() {
        let of = |errno: Errno| why(&io::Error::from(errno));
        assert_eq!([Errno::NOSPC, Errno::FBIG, Errno::IO].map(of), [Why::DiskFull, Why::FileTooLong, Why::Drive]);
    }

    #[test]
    fn gaps_and_scrambled_packets() {
        let shared = Shared::default();
        let mut check = PacketCheck::new(Some(0x100));
        let count = |check: &mut PacketCheck, numbers: &[u8]| {
            check.packets(&numbers.iter().flat_map(|&n| packet(0x100, n)).collect::<Vec<_>>(), &shared);
            shared.errors.swap(0, Relaxed)
        };
        assert_eq!(count(&mut check, &[14, 15, 0, 0, 1]), 0);
        assert_eq!(count(&mut check, &[3, 4, 9]), 2);
        check.forget();
        assert_eq!(count(&mut check, &[1]), 0);
        let mut bad = packet(0x100, 2);
        bad[1] |= 0x80;
        check.packets(&bad, &shared);
        let mut locked = packet(0x100, 2);
        locked[3] |= 0x80;
        check.packets(&locked, &shared);
        assert_eq!([&shared.errors, &shared.scrambled, &shared.clear].map(|v| v.load(Relaxed)), [1, 1, 9]);
    }
}
