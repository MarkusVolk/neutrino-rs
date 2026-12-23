//! Looks after the drives on a thread of its own: mounts what is plugged in, and formats and checks what the viewer
//! wants.

use nn_drives::{Device, Drives, FileSystem, Kind, Progress, RECORD, Record, Rules};
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};

/// A drive that is called so when it is made gets the directories for all that is kept on one.
pub const RECORDS: &str = "records";
const DIRECTORIES: [&str; 7] = ["movies", "pictures", "epg", "music", "logos", "plugins", "games"];
/// A smaller one is no drive for recordings.
const RECORD_SIZE: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rest {
    pub sleep: i64,
    pub noise: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// Something may have changed.
    Look,
    Mount(String),
    Unmount(String),
    Format {
        disk: String,
        fs: &'static FileSystem,
        label: String,
    },
    Check(String),
    /// The recordings go there from now on.
    Record(String),
    Rest(Rest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// All there are.
    Drives(Drives),
    /// This one was plugged in and can be used; true if recordings could go there.
    Came(Device, bool),
    /// It cannot be mounted.
    Useless(Device),
    /// It was pulled out.
    Gone(String),
    /// Neither was asked for.
    NewRecord(Record),
    /// The answers to the jobs.
    /// The device; true as above.
    Mounted(Option<(Device, bool)>),
    Unmounted(bool),
    Step(Progress),
    /// The new partition; true as above.
    Formatted(Option<(Device, bool)>),
    /// Whether there were errors; None if it did not work.
    Checked(Option<bool>),
    Chosen(Option<Record>),
}

pub struct Keeper(Sender<Job>);

impl Keeper {
    /// `tell` gets the first news as soon as all that is there is mounted.
    pub fn start(rules: Rules, record: Record, rest: Rest, tell: impl Fn(News) + Send + 'static) -> io::Result<Self> {
        let (jobs, inbox) = channel();
        let changed = jobs.clone();
        if let Err(e) = nn_drives::watch(move || changed.send(Job::Look).is_ok()) {
            eprintln!("[drives] {e}");
        }
        let worker = Worker { rules, record, rest, known: None, told: HashSet::new(), tell };
        std::thread::Builder::new().name("drives".into()).spawn(move || worker.run(inbox))?;
        Ok(Self(jobs))
    }

    pub fn start_job(&self, job: Job) {
        let _ = self.0.send(job);
    }
}

struct Worker<T> {
    rules: Rules,
    record: Record,
    rest: Rest,
    known: Option<Drives>,
    /// The disks that are of no use; said once is enough.
    told: HashSet<String>,
    tell: T,
}

fn log<A>(what: &str, done: io::Result<A>) -> Option<A> {
    done.inspect_err(|e| eprintln!("[drives] {what}: {e}")).ok()
}

/// The same partition, and not another one that got its name.
fn is_same(a: &Device, b: &Device) -> bool {
    a.name == b.name && a.uuid == b.uuid && a.fs == b.fs
}

impl<T: Fn(News)> Worker<T> {
    fn run(mut self, inbox: Receiver<Job>) {
        self.look();
        for job in inbox {
            let answer = match job {
                Job::Look => None,
                Job::Mount(name) => {
                    let device = self.mount(&name).then(|| self.device(&name)).flatten();
                    Some(News::Mounted(device.map(|device| (device, self.is_for_recordings(&name)))))
                }
                Job::Unmount(name) => Some(News::Unmounted(self.unmount(&name))),
                Job::Format { disk, fs, label } => Some(News::Formatted(self.format(&disk, fs, &label))),
                Job::Check(name) => Some(News::Checked(self.check(&name))),
                Job::Record(name) => Some(News::Chosen(self.choose(&name))),
                Job::Rest(rest) => {
                    self.rest = rest;
                    self.known.iter().for_each(|drives| self.put_to_rest(drives, |_| true));
                    continue;
                }
            };
            self.look();
            answer.into_iter().for_each(&self.tell);
        }
    }

    fn read(&self) -> Option<Drives> {
        log("lsblk", Drives::read(self.rules))
    }

    /// Mounts what is new and lets go of what is not there any more.
    fn look(&mut self) {
        let Some(mut now) = self.read() else { return };
        if nn_hal::is_root() && self.take_up(&now) {
            now = self.read().unwrap_or(now);
        }
        if self.known.as_ref() != Some(&now) {
            (self.tell)(News::Drives(now.clone()));
            self.known = Some(now);
        }
    }

    /// True if something was mounted or unmounted.
    fn take_up(&mut self, now: &Drives) -> bool {
        let before = self.known.take();
        let mut changed = false;
        let gone = before.iter().flat_map(|drives| &drives.0);
        for device in gone.filter(|old| !now.0.iter().any(|device| is_same(device, old))) {
            self.told.remove(&device.disk);
            if device.is_mounted() {
                log(&device.name, nn_drives::unmount(&device.name, true));
                (self.tell)(News::Gone(device.name.clone()));
                changed = true;
            }
        }
        let is_new = |device: &Device| !before.iter().flat_map(|drives| &drives.0).any(|old| is_same(old, device));
        self.put_to_rest(now, is_new);
        if let Some(record) = now.new_record(self.rules, &self.record) {
            self.record = record.clone();
            (self.tell)(News::NewRecord(record));
            changed |= self.free_record_place(now);
        }
        for device in now.come_by_themselves(self.rules, &self.record) {
            let is_record = !device.uuid.is_empty() && device.uuid == self.record.uuid;
            let is_misplaced = is_record && !device.points.iter().any(|point| point == Path::new(RECORD));
            if device.is_mounted() {
                // the one for the recordings has its place
                if !is_misplaced || log(&device.name, nn_drives::unmount(&device.name, false)).is_none() {
                    continue;
                }
            } else if !is_new(device) && !(is_record && changed) {
                // the viewer has unmounted it
                continue;
            }
            changed = true;
            if self.mount_device(device) && before.is_some() && is_new(device) {
                (self.tell)(News::Came(device.clone(), self.is_for_recordings(&device.name)));
            }
        }
        if before.is_some() {
            for device in &now.0 {
                let is_useless = is_new(device)
                    && device.kind != Kind::Rom
                    && !device.can_mount()
                    && !(device.is_disk() && device.has_parts)
                    && !matches!(device.fs.as_str(), "swap" | "crypto_LUKS" | "LVM2_member" | "linux_raid_member")
                    && !now.is_of_system(&device.disk)
                    && now.is_taken(&device.disk, self.rules, &self.record);
                if is_useless && self.told.insert(device.disk.clone()) {
                    (self.tell)(News::Useless(device.clone()));
                }
            }
        }
        changed
    }

    /// Another drive holds the recordings from now on, so the one before gets a place as all the others.
    fn free_record_place(&self, drives: &Drives) -> bool {
        let is_there = |device: &&Device| {
            device.uuid != self.record.uuid && device.points.iter().any(|point| point == Path::new(RECORD))
        };
        let Some(device) = drives.0.iter().find(is_there) else { return false };
        log(&device.name, nn_drives::unmount(&device.name, false)).is_some() && self.mount_device(device)
    }

    fn mount_device(&self, device: &Device) -> bool {
        let place = Drives::place(device, &self.record, nn_drives::is_used);
        println!("[drives] {} to {}", device.describe(), place.display());
        log(&device.name, nn_drives::mount(&device.path, &place)).is_some()
    }

    fn put_to_rest(&self, drives: &Drives, which: impl Fn(&Device) -> bool) {
        if !nn_hal::is_root() {
            return;
        }
        let noise = nn_drives::own_noise().then_some(self.rest.noise);
        let is_ours = |device: &&Device| {
            device.kind == Kind::Disk && which(device) && drives.is_taken(&device.disk, self.rules, &self.record)
        };
        for disk in drives.0.iter().filter(is_ours) {
            log(&disk.name, nn_drives::rest_after(&disk.path, self.rest.sleep, noise));
        }
    }

    // --- what the viewer wants ---

    fn device(&self, name: &str) -> Option<Device> {
        self.read()?.find(name).cloned()
    }

    fn mount(&self, name: &str) -> bool {
        let Some(device) = self.device(name) else { return false };
        if device.is_mounted() {
            return true;
        }
        if device.kind == Kind::Rom {
            nn_drives::eject(&device.path, false);
        }
        self.mount_device(&device)
    }

    fn unmount(&self, name: &str) -> bool {
        let Some(device) = self.device(name) else { return false };
        let done = log(name, nn_drives::unmount(name, false)).is_some();
        if done && device.kind == Kind::Rom {
            nn_drives::eject(&device.path, true);
        }
        done
    }

    fn is_for_recordings(&self, name: &str) -> bool {
        self.device(name).is_some_and(|device| {
            let can_write = |point: &Path| rustix::fs::access(point, rustix::fs::Access::WRITE_OK).is_ok();
            !device.uuid.is_empty()
                && device.uuid != self.record.uuid
                && device.size >= RECORD_SIZE
                && device.points.first().is_some_and(|point| can_write(point))
        })
    }

    /// What is made is known already when the drives are looked at again.
    fn format(&mut self, disk: &str, fs: &'static FileSystem, label: &str) -> Option<(Device, bool)> {
        let tell = |step| (self.tell)(News::Step(step));
        let part = log(disk, nn_drives::format(disk, fs, label, self.rules, tell))?;
        let device = self.device(&part)?;
        self.mount_device(&device);
        let device = self.device(&part)?;
        if label == RECORDS
            && let Some(point) = device.points.first()
        {
            for name in DIRECTORIES {
                log(name, std::fs::create_dir_all(point.join(name)));
            }
        }
        self.known = self.read();
        let is_good = self.is_for_recordings(&part);
        self.known.iter().for_each(|drives| (self.tell)(News::Drives(drives.clone())));
        Some((device, is_good))
    }

    fn check(&self, name: &str) -> Option<bool> {
        let device = self.device(name)?;
        let fs = FileSystem::of(&device.fs)?;
        log(name, nn_drives::unmount(name, false))?;
        let tell = |step| (self.tell)(News::Step(step));
        let errors = log(name, nn_drives::check(&device.path, fs, tell));
        // it goes where it was, one that was not mounted stays so
        if let Some(point) = device.points.first() {
            log(name, nn_drives::mount(&device.path, point));
        }
        errors
    }

    fn choose(&mut self, name: &str) -> Option<Record> {
        let drives = self.read()?;
        let device = drives.find(name).filter(|device| !device.uuid.is_empty())?;
        let old = std::mem::replace(&mut self.record, Record { uuid: device.uuid.clone(), auto: false });
        self.free_record_place(&drives);
        let is_free = !nn_drives::is_used(Path::new(RECORD));
        if is_free && log(name, nn_drives::unmount(name, false)).is_some() && self.mount_device(device) {
            log("movies", std::fs::create_dir_all(Path::new(RECORD).join("movies")));
            return Some(self.record.clone());
        }
        self.record = old;
        None
    }
}
