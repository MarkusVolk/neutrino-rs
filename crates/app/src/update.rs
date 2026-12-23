//! The images of the box: what the addresses of the viewer offer, loading one, and the slots, which the program of the
//! box lists, writes and starts. One thing at a time, on a thread of its own.

use nn_hal::child;
use std::io::{self, ErrorKind, Read};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const SLOTS: &str = "slot-update";
/// With this it ends if the slot has no room.
const NO_ROOM: i32 = 2;
/// What says which image runs.
const RUNNING: [&str; 2] = ["/usr/share/tuxbox/image_metadata.conf", "/etc/image-version"];

/// What a stamp in a list of images says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Version {
    /// A digit is an image; '?' if nothing is known.
    pub kind: char,
    pub number: String,
    /// Year, month, day, hour and minute, as they are written.
    stamp: String,
}

impl Version {
    pub fn parse(text: &str) -> Self {
        let digits = |from: usize, count: usize| {
            text.as_bytes().get(from..from + count).is_some_and(|part| part.iter().all(u8::is_ascii_digit))
        };
        let (kind, number, stamp) = if digits(1, 18) {
            (text.chars().next(), 1..7, 7..19)
        } else if digits(1, 15) {
            (text.chars().next(), 1..4, 4..16)
        } else if digits(0, 12) {
            (Some('9'), 0..6, 0..12)
        } else {
            return Self { kind: '?', ..Self::default() };
        };
        let (major, minor) = (number.start, number.end - 2);
        let number = format!("{}.{}", &text[major..minor], &text[minor..number.end]);
        Self { kind: kind.unwrap_or('?'), number, stamp: text[stamp].to_owned() }
    }

    pub fn date(&self) -> String {
        match self.stamp.as_str() {
            "" => String::new(),
            stamp => format!("{}.{}.{}", &stamp[6..8], &stamp[4..6], &stamp[..4]),
        }
    }

    pub fn time(&self) -> String {
        match self.stamp.as_str() {
            "" => String::new(),
            stamp => format!("{}:{}", &stamp[8..10], &stamp[10..12]),
        }
    }

    pub fn is_image(&self) -> bool {
        self.kind.is_ascii_digit()
    }

    pub fn is_newer(&self, than: &Self) -> bool {
        self.is_image() && self.stamp > than.stamp
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    Empty,
    Written,
    Running,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub number: u32,
    pub state: SlotState,
    /// It is the one the box starts.
    pub next: bool,
    pub version: Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub address: String,
    pub version: Version,
    pub md5: String,
    pub name: String,
    /// The list it is in.
    pub list: String,
}

impl Image {
    /// What the box can write.
    pub fn is_for_slot(&self) -> bool {
        self.version.is_image() && file_name(&self.address).is_some_and(|name| name.ends_with(".zip"))
    }
}

/// An image to be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zip {
    pub path: PathBuf,
    /// It goes when it is written.
    pub is_loaded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// The images of the lists whose addresses are in this file. `looks`: only whether there is a newer one.
    Find {
        addresses: PathBuf,
        looks: bool,
    },
    /// Into this directory.
    Load(Image, PathBuf),
    Slots(Option<Zip>),
    Write {
        zip: Zip,
        slot: u32,
        boot: bool,
    },
    /// Restarts the box, unless this one runs.
    Start(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Lists,
    Load,
    Check,
    Slots,
    Prepare,
    Unzip,
    Kernel,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadFault {
    /// The directory is in the memory of the box.
    InMemory,
    NotLoaded,
    WrongSum,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    Done,
    /// The box restarts by itself.
    Restart,
    NoRoom,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Step(Step, u8),
    /// What runs, and what there is.
    Found(Version, Vec<Image>),
    Newer(bool),
    Loaded(Result<Zip, LoadFault>),
    Slots(Vec<Slot>, Option<Zip>),
    Written(u32, Written),
    /// The slot, and why it could not be started.
    Started(u32, Result<(), String>),
}

pub fn has_slots() -> bool {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths).any(|dir| dir.join(SLOTS).is_file())
}

fn file_name(address: &str) -> Option<&str> {
    let name = address.split(['?', '#']).next()?.rsplit('/').next()?;
    (!name.is_empty() && !name.starts_with('.')).then_some(name)
}

/// The lines of a file or of a program, which may end each with a carriage return only.
fn lines(mut from: impl Read, mut tell: impl FnMut(&str)) {
    let (mut line, mut part) = (Vec::new(), [0; 4096]);
    while let Ok(count @ 1..) = from.read(&mut part) {
        for byte in &part[..count] {
            if !matches!(byte, b'\n' | b'\r') {
                line.push(*byte);
            } else if !line.is_empty() {
                tell(&String::from_utf8_lossy(&line));
                line.clear();
            }
        }
    }
    if !line.is_empty() {
        tell(&String::from_utf8_lossy(&line));
    }
}

#[derive(Default)]
struct State {
    child: Option<Child>,
    stopped: bool,
}

/// The program that works, if there is one.
#[derive(Clone, Default)]
struct Running(Arc<Mutex<State>>);

impl Running {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs it to its end; the answer is its exit code. `errors`: its messages are read, not its output.
    fn run(&self, mut command: Command, errors: bool, tell: impl FnMut(&str)) -> io::Result<Option<i32>> {
        command.stdin(Stdio::null());
        if errors {
            command.stdout(Stdio::null()).stderr(Stdio::piped());
        } else {
            command.stdout(Stdio::piped());
        }
        child::in_own_session(&mut command);
        let output: OwnedFd = {
            let mut state = self.state();
            if state.stopped {
                return Err(ErrorKind::Interrupted.into());
            }
            let child = state.child.insert(command.spawn()?);
            let output =
                if errors { child.stderr.take().map(OwnedFd::from) } else { child.stdout.take().map(OwnedFd::from) };
            output.ok_or(ErrorKind::BrokenPipe)?
        };
        lines(std::fs::File::from(output), tell);
        // while it is not waited for, its number is its own
        let Some(mut child) = self.state().child.take() else { return Ok(None) };
        Ok(child.wait()?.code())
    }

    fn stop(&self) {
        let mut state = self.state();
        state.stopped = true;
        if let Some(child) = &state.child {
            child::end_group(child.id(), false);
        }
    }

    fn is_stopped(&self) -> bool {
        self.state().stopped
    }
}

#[derive(Default)]
pub struct Updates(Option<Running>);

impl Updates {
    /// Ends what is under way. `tell` is not called any more once it was stopped.
    pub fn start(&mut self, job: Job, tell: impl Fn(News) + Send + 'static) -> io::Result<()> {
        self.stop();
        let running = Running::default();
        self.0 = Some(running.clone());
        let work = move || {
            let say = |news| {
                if !running.is_stopped() {
                    tell(news);
                }
            };
            say(Worker { running: &running, say: &say, slots: SLOTS }.work(job));
        };
        std::thread::Builder::new().name("update".into()).spawn(work).map(drop)
    }

    pub fn stop(&mut self) {
        if let Some(running) = self.0.take() {
            running.stop();
        }
    }
}

struct Worker<'w> {
    running: &'w Running,
    say: &'w dyn Fn(News),
    slots: &'w str,
}

impl Worker<'_> {
    fn work(&self, job: Job) -> News {
        match job {
            Job::Find { addresses, looks } => {
                (self.say)(News::Step(Step::Lists, 0));
                let running = running_version(&RUNNING);
                let images = self.find(&addresses);
                if looks {
                    News::Newer(images.iter().any(|image| image.version.is_newer(&running)))
                } else {
                    News::Found(running, images)
                }
            }
            Job::Load(image, dir) => News::Loaded(self.load(&image, &dir)),
            Job::Slots(zip) => {
                (self.say)(News::Step(Step::Slots, 0));
                News::Slots(self.list(), zip)
            }
            Job::Write { zip, slot, boot } => {
                let written = self.write(&zip.path, slot, boot);
                if zip.is_loaded && matches!(written, Written::Done | Written::Restart) {
                    let _ = std::fs::remove_file(&zip.path);
                }
                News::Written(slot, written)
            }
            Job::Start(slot) => {
                (self.say)(News::Step(Step::Prepare, 0));
                let (code, why) = self.slot_update(&["-s", &slot.to_string(), "-b"], None, |_| {});
                News::Started(slot, if code == Some(0) { Ok(()) } else { Err(why) })
            }
        }
    }

    /// Loads it into a file, with its progress.
    fn fetch(&self, address: &str, into: &Path, mut tell: impl FnMut(u8)) -> bool {
        let mut command = Command::new("curl");
        command.args(["-#fLg", "--proto", "=http,https", "--max-redirs", "10", "--connect-timeout", "20"]);
        // whatever stands still is over
        command.args(["--speed-limit", "1", "--speed-time", "60", "-A", "neutrino-rs", "-o"]);
        command.arg(into).args(["--url", address]);
        let mut before = 0;
        let code = self.running.run(command, true, |line| {
            let number = line.trim_end().strip_suffix('%').and_then(|line| line.rsplit([' ', '#']).next());
            match number.and_then(|number| number.parse::<f32>().ok()).map(|number| number as u8) {
                Some(number) if number != before => {
                    before = number;
                    tell(number);
                }
                None if line.starts_with("curl:") => eprintln!("[update] {address}: {line}"),
                _ => {}
            }
        });
        matches!(code, Ok(Some(0)))
    }

    fn find(&self, addresses: &Path) -> Vec<Image> {
        let text = std::fs::read_to_string(addresses).unwrap_or_default();
        let file = temporary("list");
        let mut images = Vec::new();
        for list in text.split_whitespace().filter(|address| address.contains("://")) {
            if self.fetch(list, &file, |_| {}) {
                images.extend(read_list(list, &std::fs::read(&file).unwrap_or_default()));
            }
        }
        let _ = std::fs::remove_file(&file);
        images
    }

    fn load(&self, image: &Image, dir: &Path) -> Result<Zip, LoadFault> {
        if is_in_memory(dir) {
            return Err(LoadFault::InMemory);
        }
        let path = dir.join(file_name(&image.address).ok_or(LoadFault::NotLoaded)?);
        // it has its name only when it is whole
        let part = path.with_extension("part");
        let result = self.load_into(image, &part).and_then(|()| {
            std::fs::rename(&part, &path).map_err(|e| {
                eprintln!("[update] {}: {e}", path.display());
                LoadFault::NotLoaded
            })
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result.map(|()| Zip { path, is_loaded: true })
    }

    fn load_into(&self, image: &Image, part: &Path) -> Result<(), LoadFault> {
        (self.say)(News::Step(Step::Load, 0));
        if !self.fetch(&image.address, part, |percent| (self.say)(News::Step(Step::Load, percent))) {
            return Err(LoadFault::NotLoaded);
        }
        (self.say)(News::Step(Step::Check, 100));
        let mut command = Command::new("md5sum");
        command.arg(part);
        let mut sum = String::new();
        let done = self.running.run(command, false, |line| {
            sum = line.trim_start_matches('\\').split(' ').next().unwrap_or_default().to_owned();
        });
        if done.is_ok() && !sum.is_empty() && sum.eq_ignore_ascii_case(&image.md5) {
            Ok(())
        } else {
            Err(LoadFault::WrongSum)
        }
    }

    // --- the slots ---

    /// Its exit code and its last error.
    fn slot_update(&self, args: &[&str], zip: Option<&Path>, mut tell: impl FnMut(&str)) -> (Option<i32>, String) {
        let mut command = Command::new(self.slots);
        command.arg("-q").args(args).args(zip);
        let mut why = String::new();
        let code = self.running.run(command, false, |line| match line.strip_prefix("error ") {
            Some(text) => text.clone_into(&mut why),
            None => tell(line),
        });
        match code {
            Ok(code) => (code, why),
            Err(e) => (None, e.to_string()),
        }
    }

    fn list(&self) -> Vec<Slot> {
        let mut slots = Vec::new();
        self.slot_update(&["-l"], None, |line| slots.extend(read_slot(line)));
        slots
    }

    fn write(&self, zip: &Path, slot: u32, boot: bool) -> Written {
        (self.say)(News::Step(Step::Prepare, 0));
        let number = slot.to_string();
        let args = ["-s", &number, "-b"];
        let mut end = None;
        let (code, why) = self.slot_update(&args[..if boot { 3 } else { 2 }], Some(zip), |line| match line {
            "done" => end = Some(Written::Done),
            "restart" => end = Some(Written::Restart),
            _ => (self.say)(read_step(line)),
        });
        match (code, end) {
            (_, Some(Written::Restart)) => Written::Restart,
            (Some(NO_ROOM), _) => Written::NoRoom,
            (Some(0), Some(end)) => end,
            _ => Written::Failed(why),
        }
    }
}

fn temporary(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("neutrino-rs-update-{}.{name}", std::process::id()))
}

fn is_in_memory(dir: &Path) -> bool {
    const TMPFS: i64 = 0x0102_1994;
    const RAMFS: i64 = 0x8584_58f6;
    rustix::fs::statfs(dir).is_ok_and(|fs| [TMPFS, RAMFS].contains(&(fs.f_type & 0xffff_ffff)))
}

/// The first of these files that has one.
fn running_version(files: &[&str]) -> Version {
    let of = |file: &&str| {
        let text = std::fs::read_to_string(file).ok()?;
        let stamp = text.lines().find_map(|line| line.trim().strip_prefix("version="))?;
        Some(Version::parse(stamp.trim()))
    };
    files.iter().find_map(of).unwrap_or_else(|| Version::parse(""))
}

/// Address, version, sum and name in each line. What has no host lies beside the list.
fn read_list(list: &str, text: &[u8]) -> Vec<Image> {
    let folder = &list[..list.rfind('/').map_or(0, |at| at + 1)];
    let shown = list.split("://").nth(1).unwrap_or(list).split('?').next().unwrap_or_default();
    let image = |line: &str| {
        let mut parts = line.trim().splitn(4, char::is_whitespace).map(str::trim);
        let (address, version, md5) = (parts.next()?, parts.next()?, parts.next()?);
        Some(Image {
            address: if address.contains("://") { address.to_owned() } else { format!("{folder}{address}") },
            version: Version::parse(version),
            md5: md5.to_owned(),
            name: parts.next().unwrap_or_default().to_owned(),
            list: shown.to_owned(),
        })
    };
    String::from_utf8_lossy(text).lines().filter_map(image).collect()
}

fn read_slot(line: &str) -> Option<Slot> {
    let mut words = line.split_whitespace();
    let number = words.next()?.parse().ok()?;
    let state = match words.next()? {
        "running" => SlotState::Running,
        "written" => SlotState::Written,
        "empty" => SlotState::Empty,
        _ => return None,
    };
    let next = words.next()? == "1";
    Some(Slot { number, state, next, version: Version::parse(words.next().unwrap_or_default()) })
}

fn read_step(line: &str) -> News {
    let mut words = line.strip_prefix("progress ").unwrap_or_default().split(' ');
    let percent = words.next().and_then(|word| word.parse().ok()).unwrap_or(0);
    let step = match words.next() {
        Some("unzip") => Step::Unzip,
        Some("kernel") => Step::Kernel,
        Some("rootfs") => Step::System,
        _ => Step::Prepare,
    };
    News::Step(step, percent.min(100))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn stamps_of_images() {
        let version = Version::parse("0202612202612231530");
        assert_eq!((version.kind, version.number.as_str()), ('0', "2026.12"));
        assert_eq!((version.date(), version.time()), ("23.12.2026".into(), "15:30".into()));
        let old = Version::parse("2320202612221000");
        assert_eq!((old.kind, old.number.as_str(), old.date().as_str()), ('2', "3.20", "22.12.2026"));
        assert!(version.is_newer(&old) && !old.is_newer(&version) && !old.is_newer(&old));
        let own = Version::parse("20261222194249");
        assert_eq!((own.kind, own.number.as_str(), own.time().as_str()), ('9', "2026.12", "19:42"));
        for text in ["", "-", "1.0", "ä23456789012345678"] {
            assert_eq!((Version::parse(text).kind, Version::parse(text).date()), ('?', String::new()));
        }
        assert!(own.is_newer(&Version::parse("")) && !Version::parse("T320202712221000").is_newer(&old));
    }

    #[test]
    fn lists_of_images() {
        let text =
            b"box.zip 20261223010203 0AB1 A new image\nhttp://b.example/x.txt T320202712221000 1 Read me\nhalf 1\n";
        let images = read_list("https://a.example/box/list.txt?x=1", text);
        assert_eq!(images.len(), 2);
        assert_eq!(
            (images[0].address.as_str(), images[0].name.as_str()),
            ("https://a.example/box/box.zip", "A new image")
        );
        assert_eq!((images[0].list.as_str(), images[0].is_for_slot()), ("a.example/box/list.txt", true));
        assert_eq!((images[1].address.as_str(), images[1].is_for_slot()), ("http://b.example/x.txt", false));
        assert_eq!(
            [file_name("http://x/"), file_name("http://x/a.zip?b=/c"), file_name("x/..")],
            [None, Some("a.zip"), None]
        );
    }

    struct Bench(PathBuf);

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Bench {
        fn new(name: &str, script: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nn-update-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let bench = Self(dir);
            std::fs::write(bench.program(), format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(bench.program(), std::fs::Permissions::from_mode(0o755)).unwrap();
            bench
        }

        fn program(&self) -> PathBuf {
            self.0.join("slots")
        }

        fn work(&self, job: Job) -> (News, Vec<News>) {
            let said = RefCell::new(Vec::new());
            let (running, say) = (Running::default(), |news| said.borrow_mut().push(news));
            let program = self.program();
            let news = Worker { running: &running, say: &say, slots: program.to_str().unwrap() }.work(job);
            (news, said.into_inner())
        }
    }

    #[test]
    fn slots_are_listed_and_written() {
        let bench = Bench::new(
            "slots",
            "case \"$*\" in\n\
            '-q -l') echo '1 running 1 20261222194249 image'; echo '2 empty 0 - -'; echo '3 odd 0 - -';;\n\
            '-q -s 2 '*) echo 'progress 5 prepare'; echo 'progress 50 rootfs'; echo done;;\n\
            '-q -s 3 -b '*) echo restart; exit 1;;\n\
            '-q -s 4 '*) exit 2;;\n\
            *) echo 'error broken'; exit 1;;\nesac",
        );
        let (News::Slots(slots, None), _) = bench.work(Job::Slots(None)) else { panic!() };
        assert_eq!(
            slots.iter().map(|slot| (slot.number, slot.state, slot.next)).collect::<Vec<_>>(),
            [(1, SlotState::Running, true), (2, SlotState::Empty, false)]
        );
        let write = |slot, boot, is_loaded| {
            let path = bench.0.join("a b.zip");
            std::fs::write(&path, "").unwrap();
            let (news, steps) = bench.work(Job::Write { zip: Zip { path: path.clone(), is_loaded }, slot, boot });
            let News::Written(_, written) = news else { panic!() };
            (written, steps, path.exists())
        };
        let steps = [(Step::Prepare, 0), (Step::Prepare, 5), (Step::System, 50)].map(|(step, at)| News::Step(step, at));
        assert_eq!(write(2, false, true), (Written::Done, steps.to_vec(), false));
        assert_eq!((write(2, false, false).2, write(3, true, true).0), (true, Written::Restart));
        assert_eq!((write(4, false, true).0, write(4, false, true).2), (Written::NoRoom, true));
        assert_eq!(write(5, false, false).0, Written::Failed("broken".into()));
        assert_eq!(bench.work(Job::Start(1)).0, News::Started(1, Err("broken".into())));
    }

    #[test]
    fn a_program_can_be_stopped() {
        let bench = Bench::new("stop", "echo 'progress 1 unzip'; sleep 60 & wait");
        let running = Running::default();
        let (sender, told) = mpsc::channel();
        let (own, program) = (running.clone(), bench.program());
        let work = std::thread::spawn(move || {
            own.run(Command::new(program), false, |line| sender.send(line.to_owned()).unwrap())
        });
        told.recv_timeout(Duration::from_secs(10)).unwrap();
        running.stop();
        assert_eq!(work.join().unwrap().unwrap(), None);
        assert!(running.run(Command::new("true"), false, |_| {}).is_err());
    }

    #[test]
    fn not_into_memory() {
        assert!(is_in_memory("/dev/shm".as_ref()) && !is_in_memory("/nowhere".as_ref()));
    }
}
