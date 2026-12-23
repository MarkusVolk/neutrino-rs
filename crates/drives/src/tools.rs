//! What is done with the drives, by the tools of the system.

use crate::{Drives, FileSystem, MEDIA, Rules};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// How far a tool is, as far as it says so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Of all, in percent.
    pub whole: Option<u8>,
    /// Of what it does now.
    pub step: Option<u8>,
    pub says: String,
}

impl Progress {
    fn at(whole: u8, step: u8, says: &str) -> Self {
        Self { whole: Some(whole.min(100)), step: Some(step.min(100)), says: says.to_owned() }
    }
}

pub(crate) fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    // the tools for drives are not in the path of everybody
    let dirs = std::env::split_paths(&path).chain(["/usr/sbin", "/sbin"].map(PathBuf::from));
    dirs.map(|dir| dir.join(name)).find(|file| file.is_file())
}

fn run(program: impl AsRef<OsStr>, args: &[&OsStr]) -> io::Result<()> {
    let program = program.as_ref();
    let status = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("{}: {status}", program.display()))) }
}

fn os(text: &str) -> &OsStr {
    text.as_ref()
}

/// Then it mounts, where all programs of the box see it.
fn has_systemd() -> bool {
    Path::new("/run/systemd/system").exists() && find("systemd-mount").is_some()
}

/// Mounts the device there. The directory is made and goes again if that fails.
pub fn mount(device: &Path, place: &Path) -> io::Result<()> {
    fs::create_dir_all(place)?;
    let options = [os("-o"), os("noatime"), device.as_ref(), place.as_ref()];
    let done = if has_systemd() {
        // lazily, so that a drive that is pulled out while it is used goes, too
        let args = [os("--quiet"), os("--collect"), os("--bind-device"), os("-p"), os("LazyUnmount=yes")];
        // a unit of a drive that went while something on it was in use can be left, and nothing can take its place
        run("systemd-mount", &[&args[..], &options].concat()).or_else(|_| {
            let args = [os("--quiet"), os("--wait"), os("--collect"), os("mount")];
            run("systemd-run", &[&args[..], &options].concat())
        })
    } else {
        run("mount", &options)
    };
    if done.is_err() {
        let _ = fs::remove_dir(place);
    }
    done
}

/// Where the device is mounted, the last one first; also for one that is gone.
fn places(name: &str, table: &str) -> Vec<PathBuf> {
    let device = format!("/dev/{name}");
    let place = |line: &str| {
        let (mount, source) = line.split_once(" - ")?;
        let source = source.split(' ').nth(1)?;
        let place = mount.split(' ').nth(4)?;
        (source == device).then(|| PathBuf::from(plain(place)))
    };
    table.lines().filter_map(place).rev().collect()
}

/// The kernel writes spaces and what else would be in the way as octal numbers.
fn plain(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, more @ ..] = rest {
        let number = more.get(..3).filter(|_| *first == b'\\').and_then(|digits| std::str::from_utf8(digits).ok());
        if let Some(byte) = number.and_then(|digits| u8::from_str_radix(digits, 8).ok()) {
            bytes.push(byte);
            rest = &more[3..];
        } else {
            bytes.push(*first);
            rest = more;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Files and devices the box swaps to: the device itself, or something below the place.
fn swaps(device: &str, place: Option<&Path>, table: &str) -> Vec<PathBuf> {
    let files = table.lines().skip(1).filter_map(|line| line.split_whitespace().next()).map(plain).map(PathBuf::from);
    files.filter(|file| file == Path::new(device) || place.is_some_and(|place| file.starts_with(place))).collect()
}

/// Takes the device away from all places below /media. `gone`: it was pulled out, and what still uses it does not
/// matter any more.
pub fn unmount(name: &str, gone: bool) -> io::Result<()> {
    let places = places(name, &fs::read_to_string("/proc/self/mountinfo")?);
    if let Some(place) = places.iter().find(|place| !place.starts_with(MEDIA)) {
        return Err(io::Error::other(format!("{name} is used as {}", place.display())));
    }
    let device = format!("/dev/{name}");
    let table = fs::read_to_string("/proc/swaps").unwrap_or_default();
    let mut used = swaps(&device, None, &table);
    used.extend(places.iter().flat_map(|place| swaps("", Some(place), &table)));
    for file in used {
        run("swapoff", &[file.as_ref()]).or_else(|e| if gone { Ok(()) } else { Err(e) })?;
    }
    for place in places {
        let way: &[&OsStr] = if gone { &[os("-l")] } else { &[] };
        let args = [way, &[place.as_ref()]].concat();
        if has_systemd() {
            run("systemd-umount", &[os("--quiet"), place.as_ref()])
                .or_else(|e| if gone { run("umount", &args) } else { Err(e) })?;
        } else {
            run("umount", &args)?;
        }
        // it stays if something is in it
        let _ = fs::remove_dir(&place);
    }
    Ok(())
}

pub fn can_partition() -> bool {
    find("sfdisk").is_some() && find("wipefs").is_some()
}

/// Runs a tool and hands on what it says, piece by piece. The answer is its exit code.
fn listen(program: &Path, args: &[&OsStr], mut tell: impl FnMut(&str)) -> io::Result<Option<i32>> {
    let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let mut out = child.stdout.take().ok_or(ErrorKind::BrokenPipe)?;
    let (mut buffer, mut piece) = ([0u8; 512], Vec::new());
    loop {
        let length = match out.read(&mut buffer) {
            Ok(0) => break,
            Ok(length) => length,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for byte in &buffer[..length] {
            // a number is written over the last one
            if !matches!(byte, b'\n' | b'\r' | 8) {
                piece.push(*byte);
            } else if !piece.is_empty() {
                tell(String::from_utf8_lossy(&piece).trim());
                piece.clear();
            }
        }
    }
    if !piece.is_empty() {
        tell(String::from_utf8_lossy(&piece).trim());
    }
    Ok(child.wait()?.code())
}

fn percent(part: u64, of: u64) -> u8 {
    (part.min(of) * 100).checked_div(of).unwrap_or(0) as u8
}

/// What mke2fs says about its progress; the others say nothing.
fn made(piece: &str) -> Option<Progress> {
    if let Some((part, of)) = piece.split_once('/') {
        let step = percent(part.trim().parse().ok()?, of.trim().parse().ok()?);
        return Some(Progress::at(20 + (u16::from(step) * 2 / 5) as u8, step, ""));
    }
    let known = [("Writing inode tables", 20, 0), ("Creating journal", 60, 0), ("Writing superblocks", 80, 100)];
    let (_, whole, step) = known.into_iter().find(|(start, ..)| piece.starts_with(start))?;
    Some(Progress::at(whole, step, piece))
}

/// What e2fsck says: the pass, how far it is, and of how much.
fn checked(piece: &str) -> Option<Progress> {
    let numbers: Vec<u64> = piece.split_whitespace().map_while(|word| word.parse().ok()).collect();
    match numbers[..] {
        [pass, part, of, ..] if of > 0 => {
            let step = percent(part, of);
            Some(Progress::at((pass.clamp(1, 5) as u8 - 1) * 20 + step / 5, step, ""))
        }
        _ if piece.starts_with("Pass") => Some(Progress { says: piece.to_owned(), ..Progress::default() }),
        _ => None,
    }
}

/// Makes one partition of the whole disk with this file system. All that was on the disk is lost. The answer is the
/// name of the partition.
pub fn format(
    disk: &str,
    fs: &FileSystem,
    label: &str,
    rules: Rules,
    mut tell: impl FnMut(Progress),
) -> io::Result<String> {
    let drives = Drives::read(rules)?;
    let device = drives.find(disk).filter(|device| device.is_disk()).ok_or(ErrorKind::NotFound)?;
    if drives.is_of_system(disk) {
        return Err(io::Error::other(format!("the system uses {disk}")));
    }
    let maker = fs.maker().ok_or(ErrorKind::Unsupported)?;
    let parts: Vec<_> = drives.parts_of(disk).collect();
    for part in parts.iter().rev() {
        unmount(&part.name, false)?;
    }
    // what is left of old file systems would be found again
    tell(Progress::at(5, 0, &format!("wipefs {}", device.path.display())));
    for part in parts.iter().rev() {
        run("wipefs", &[os("-a"), os("-q"), part.path.as_ref()])?;
    }
    tell(Progress::at(10, 0, &format!("sfdisk {}", device.path.display())));
    let args = ["-q", "--wipe", "always", "--wipe-partitions", "always"];
    let mut child = Command::new("sfdisk").args(args).arg(&device.path).stdin(Stdio::piped()).spawn()?;
    child.stdin.take().ok_or(ErrorKind::BrokenPipe)?.write_all(fs.table.as_bytes())?;
    if !child.wait()?.success() {
        return Err(io::Error::other("sfdisk failed"));
    }
    let part = new_part(disk, rules)?;

    let label: String = label.chars().take(fs.longest_label).collect();
    let mut args: Vec<&OsStr> = fs.make_options.iter().map(|option| os(option)).collect();
    if !label.is_empty() {
        args.extend([os(fs.label), os(&label)]);
    }
    args.push(part.path.as_ref());
    let name = maker.file_name().unwrap_or_default().display().to_string();
    tell(Progress::at(20, 0, &format!("{name} {}", part.path.display())));
    let code = listen(&maker, &args, |piece| made(piece).into_iter().for_each(&mut tell))?;
    if code != Some(0) {
        return Err(io::Error::other(format!("{name} failed")));
    }
    let _ = run("udevadm", &[os("settle"), os("--timeout=10")]);
    tell(Progress::at(100, 100, ""));
    Ok(part.name)
}

/// The kernel and udev need a moment for it.
fn new_part(disk: &str, rules: Rules) -> io::Result<crate::Device> {
    for _ in 0..20 {
        let _ = run("udevadm", &[os("settle"), os("--timeout=10")]);
        let drives = Drives::read(rules)?;
        if let Some(part) = drives.parts_of(disk).find(|part| !part.is_disk() && part.path.exists()) {
            return Ok(part.clone());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(io::Error::other(format!("no partition on {disk}")))
}

/// Checks a partition that is not mounted, and repairs it. True if there were errors.
pub fn check(device: &Path, fs: &FileSystem, mut tell: impl FnMut(Progress)) -> io::Result<bool> {
    let checker = fs.checker().ok_or(ErrorKind::Unsupported)?;
    let mut args: Vec<&OsStr> = fs.check_options.iter().map(|option| os(option)).collect();
    args.push(device.as_ref());
    tell(Progress::at(0, 0, &format!("{} {}", checker.display(), device.display())));
    match listen(&checker, &args, |piece| checked(piece).into_iter().for_each(&mut tell))? {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        code => Err(io::Error::other(format!("{} ended with {code:?}", checker.display()))),
    }
}

// --- discs and the rest of a disk ---

/// Opens the tray, or closes it.
pub fn eject(device: &Path, open: bool) {
    let args: &[&OsStr] = if open { &[device.as_ref()] } else { &[os("-t"), device.as_ref()] };
    if let Err(e) = run("eject", args) {
        eprintln!("[drives] {e}");
    }
}

/// The real hdparm: the one of busybox cannot set how loud a disk may be.
pub fn own_noise() -> bool {
    let program = find("hdparm").and_then(|path| path.canonicalize().ok());
    program.is_some_and(|path| !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("busybox")))
}

/// When a disk stops without use, and how loud it may be, both in the numbers of hdparm.
pub fn rest_after(disk: &Path, sleep: i64, noise: Option<i64>) -> io::Result<()> {
    let sleep = format!("-S{sleep}");
    let noise = noise.map(|noise| format!("-M{noise}"));
    let mut args: Vec<&OsStr> = noise.iter().map(|noise| os(noise)).collect();
    args.extend([os(&sleep), disk.as_ref()]);
    run("hdparm", &args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_and_swaps() {
        let table = "30 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
                     41 30 8:17 / /media/a\\040b rw,noatime shared:5 - ext4 /dev/sdb1 rw\n\
                     42 41 8:17 /x /media/record rw - ext4 /dev/sdb1 rw\n\
                     43 30 8:18 / /media/c rw - ext4 /dev/sdb12 rw\n";
        assert_eq!(places("sdb1", table), [Path::new("/media/record"), Path::new("/media/a b")]);
        let table = "Filename Type Size Used Priority\n/dev/zram0 partition 1 0 100\n\
                     /media/record/games/swap\\040file file 1 0 -2\n/dev/sdb2 partition 1 0 -3\n";
        assert_eq!(
            swaps("/dev/sdb1", Some(Path::new("/media/record")), table),
            [Path::new("/media/record/games/swap file")]
        );
        assert_eq!(swaps("/dev/sdb2", None, table), [Path::new("/dev/sdb2")]);
    }

    #[test]
    fn progress_of_the_tools() {
        assert_eq!(made("Writing inode tables:").unwrap().whole, Some(20));
        assert_eq!(made(" 50/100"), Some(Progress::at(40, 50, "")));
        assert_eq!(made("Filesystem UUID: 5d1d/x"), None);
        assert_eq!(made("done"), None);
        assert_eq!(checked("3 10 40 /dev/sdb1"), Some(Progress::at(45, 25, "")));
        assert_eq!(checked("Pass 1: Checking inodes").unwrap().says, "Pass 1: Checking inodes");
        assert_eq!(checked("records: 11/65536 files"), None);
    }

    #[test]
    fn a_tool_says_things() {
        let mut said = Vec::new();
        let script = r"printf 'one\b\b\b2/4\rtwo\n'; exit 3";
        let code = listen(Path::new("/bin/sh"), &[os("-c"), os(script)], |piece| said.push(piece.to_owned())).unwrap();
        assert_eq!((code, said), (Some(3), vec!["one".to_owned(), "2/4".into(), "two".into()]));
    }
}
