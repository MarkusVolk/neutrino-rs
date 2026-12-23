//! What the box and the software on it say about themselves.

use nn_dvb::TunerId;
use nn_web::tv::{Model, Mount};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What is used of something.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub total: u64,
    pub used: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disk {
    pub point: PathBuf,
    pub space: Share,
    /// Recordings are there.
    pub is_for_recordings: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoxInfo {
    pub model: String,
    pub tuners: Vec<String>,
    /// How long the box and the program run.
    pub up: Duration,
    pub running: Duration,
    /// In thousandths, and how it was each minute.
    pub load: Option<u16>,
    pub loads: Vec<u16>,
    pub memory: Share,
    pub swap: Share,
    pub disks: Vec<Disk>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageInfo {
    /// The keys of their names, and what is known.
    pub software: Vec<(&'static str, String)>,
    pub build: Vec<(&'static str, String)>,
    /// Empty if there is none.
    pub policy: String,
    pub license: String,
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

// --- the processor ---

/// How long it was busy and how long there was, as the kernel counts.
fn ticks(stat: &str) -> Option<(u64, u64)> {
    let numbers: Vec<u64> =
        stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().flat_map(str::parse).collect();
    // what guests take is in the first ones already
    let all: u64 = numbers.iter().take(8).sum();
    // it waits for a drive or for nothing
    let idle: u64 = numbers.iter().skip(3).take(2).sum();
    (numbers.len() >= 5).then_some((all - idle, all))
}

fn between(before: (u64, u64), now: (u64, u64)) -> Option<u16> {
    let all = now.1.checked_sub(before.1).filter(|all| *all > 0)?;
    // the time without work may go back a little
    Some((now.0.saturating_sub(before.0) * 1000 / all).min(1000) as u16)
}

/// How busy the processor is.
#[derive(Default)]
pub struct Load {
    minute: Option<(i64, (u64, u64))>,
    minutes: Vec<u16>,
    asked: Option<(u64, u64)>,
}

impl Load {
    /// So many minutes are kept.
    pub const KEPT: usize = 60;

    /// To be called at least once a minute.
    pub fn tick(&mut self, minute: i64) {
        if self.minute.is_none_or(|(last, _)| last != minute) {
            self.keep(minute, &read("/proc/stat"));
        }
    }

    fn keep(&mut self, minute: i64, stat: &str) {
        let Some(now) = ticks(stat) else { return };
        if let Some(load) = self.minute.and_then(|(_, before)| between(before, now)) {
            if self.minutes.len() == Self::KEPT {
                self.minutes.remove(0);
            }
            self.minutes.push(load);
        }
        self.minute = Some((minute, now));
    }

    /// Since it was asked last, or since the last minute began if that is long ago.
    fn now(&mut self, stat: &str) -> Option<u16> {
        let now = ticks(stat)?;
        let before = self.asked.replace(now).max(self.minute.map(|(_, ticks)| ticks))?;
        between(before, now)
    }
}

// --- memory and drives ---

fn memory(meminfo: &str) -> (Share, Share) {
    let bytes = |name: &str| {
        let line = meminfo.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
        line.and_then(|line| line.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024
    };
    let share = |total: u64, free: u64| Share { total, used: total.saturating_sub(free) };
    (share(bytes("MemTotal"), bytes("MemAvailable")), share(bytes("SwapTotal"), bytes("SwapFree")))
}

/// A path in the lists of the kernel: blanks and the like are octal numbers there.
fn unescape(text: &str) -> PathBuf {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        out.push_str(before);
        let code = after.get(..3).and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(code) => {
                out.push(char::from(code));
                rest = &after[3..];
            }
            None => {
                out.push('\\');
                rest = after;
            }
        }
    }
    (out + rest).into()
}

/// The lines of /proc/mounts or fstab.
pub fn mounts(text: &str) -> impl Iterator<Item = Mount> {
    text.lines().filter(|line| !line.starts_with('#')).filter_map(|line| {
        let mut words = line.split_whitespace();
        let (device, point, kind) = (words.next()?, words.next()?, words.next()?);
        let device = unescape(device).to_string_lossy().into_owned();
        Some(Mount { device, point: unescape(point), kind: kind.into(), is_known: false })
    })
}

/// Asking a server that is gone could take forever, so only what the kernel does itself counts.
fn is_local(mount: &Mount) -> bool {
    const KINDS: [&str; 19] = [
        "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "overlay", "vfat", "exfat", "ntfs3", "f2fs", "jfs", "reiserfs",
        "ubifs", "squashfs", "iso9660", "udf", "bcachefs", "tmpfs",
    ];
    // of the drives in memory only those somebody fills
    KINDS.contains(&mount.kind.as_str())
        && (mount.kind != "tmpfs" || ["/tmp", "/run"].map(Path::new).contains(&&*mount.point))
}

/// Those that can be seen: what was mounted later over the same place or above it hides the others.
fn visible(mounts: Vec<Mount>) -> Vec<Mount> {
    let is_hidden = |at: usize| mounts[at + 1..].iter().any(|later| mounts[at].point.starts_with(&later.point));
    let seen: Vec<bool> = (0..mounts.len()).map(|at| !is_hidden(at)).collect();
    mounts.into_iter().zip(seen).filter_map(|(mount, seen)| seen.then_some(mount)).collect()
}

/// How full the system and the drive with the recordings are, in percent. None for one that is not there.
pub fn used(recordings: &Path) -> [Option<u8>; 2] {
    let system = Path::new("/");
    let device = |path: &Path| std::fs::metadata(path).map(|data| std::os::unix::fs::MetadataExt::dev(&data)).ok();
    let percent = |path: &Path| {
        let space = rustix::fs::statvfs(path).ok().filter(|space| space.f_blocks > 0)?;
        Some(((space.f_blocks - space.f_bfree) * 100 / space.f_blocks) as u8)
    };
    let is_drive = device(recordings).is_some_and(|at| Some(at) != device(system));
    [percent(system), is_drive.then(|| percent(recordings)).flatten()]
}

fn disks(recordings: &Path) -> Vec<Disk> {
    let all = visible(mounts(&read("/proc/self/mounts")).collect());
    // the longest place that leads there
    let above = all.iter().filter(|mount| recordings.starts_with(&mount.point));
    let holder = above.max_by_key(|mount| mount.point.as_os_str().len()).map(|mount| mount.device.clone());
    // parts of the same drive may be in several places
    let mut found: HashMap<String, Disk> = HashMap::new();
    for mount in all.into_iter().filter(is_local) {
        let key = if mount.kind == "tmpfs" { mount.point.display().to_string() } else { mount.device.clone() };
        if found.get(&key).is_some_and(|known| known.point <= mount.point) {
            continue;
        }
        let Ok(space) = rustix::fs::statvfs(&mount.point) else { continue };
        let space =
            Share { total: space.f_blocks * space.f_frsize, used: (space.f_blocks - space.f_bfree) * space.f_frsize };
        if space.total > 0 {
            let is_for_recordings = holder.as_ref() == Some(&mount.device);
            found.insert(key, Disk { point: mount.point, space, is_for_recordings });
        }
    }
    let mut disks: Vec<_> = found.into_values().collect();
    disks.sort_by(|a, b| a.point.cmp(&b.point));
    disks
}

// --- the box ---

pub fn model() -> Model {
    let read = |path: &str| read(path).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_owned();
    let board = read("/proc/device-tree/model");
    let (vendor, name) = match board.split_once(' ') {
        Some((vendor, name)) => (vendor.to_owned(), name.to_owned()),
        None if board.is_empty() => (read("/sys/class/dmi/id/sys_vendor"), read("/sys/class/dmi/id/product_name")),
        None => (String::new(), board),
    };
    Model { vendor, name, chipset: std::env::consts::ARCH.into() }
}

pub fn of_box(load: &mut Load, started: Instant, tuners: &[TunerId], recordings: &Path) -> BoxInfo {
    let model = model();
    let name = |id: &TunerId| {
        let name = nn_dvb::frontend::name(*id).unwrap_or_default();
        format!("{}.{}: {name}", id.adapter, id.number)
    };
    let up = read("/proc/uptime").split(' ').next().and_then(|text| text.parse().ok()).unwrap_or(0.0);
    let (memory, swap) = memory(&read("/proc/meminfo"));
    BoxInfo {
        model: format!("{} {} ({})", model.vendor, model.name, model.chipset).trim_start().to_owned(),
        tuners: tuners.iter().map(name).collect(),
        up: Duration::from_secs_f64(up),
        running: started.elapsed(),
        load: load.now(&read("/proc/stat")),
        loads: load.minutes.clone(),
        memory,
        swap,
        disks: disks(recordings),
    }
}

// --- the software ---

/// Names and values of a file with lines such as os-release has.
fn values(text: &str) -> HashMap<&str, &str> {
    let lines = text.lines().filter_map(|line| line.split_once('='));
    lines.map(|(name, value)| (name.trim(), value.trim().trim_matches(['"', '\'']))).collect()
}

fn joined(parts: &[Option<&&str>]) -> String {
    let parts: Vec<_> = parts.iter().flatten().map(|part| **part).filter(|part| !part.is_empty()).collect();
    parts.join(" - ")
}

/// `data` is where the texts of the program are.
pub fn of_image(data: &Path, language: &str, hal: &str) -> ImageInfo {
    let (image, system) = (read("/etc/image-version"), read("/etc/os-release"));
    let (image, system) = (values(&image), values(&system));
    let known = |key: &str| (*image.get(key).unwrap_or(&"")).to_owned();
    let text = |dir: &str| {
        let of = |language: &str| read(data.join(format!("{dir}/{language}.{dir}")));
        let own = of(language);
        if own.is_empty() { of("english") } else { own }
    };
    let program = format!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    let filled = |lines: Vec<(&'static str, String)>| lines.into_iter().filter(|(_, text)| !text.is_empty()).collect();
    ImageInfo {
        software: filled(vec![
            ("imageinfo.image", joined(&[image.get("imageversion"), image.get("imagedescription")])),
            ("imageinfo.os", joined(&[system.get("PRETTY_NAME"), image.get("describe")])),
            ("imageinfo.kernel", read("/proc/sys/kernel/osrelease").trim().to_owned()),
            ("imageinfo.creator", known("creator")),
            ("imageinfo.gui", program),
            ("imageinfo.vcs", env!("NN_COMMIT").to_owned()),
            ("libstb-hal", hal.trim_start_matches("libstb-hal").trim().to_owned()),
            ("imageinfo.homepage", known("homepage")),
            ("imageinfo.dokumentation", known("docs")),
            ("imageinfo.forum", known("forum")),
        ]),
        build: filled(vec![
            ("buildinfo.compiled_with", env!("NN_COMPILER").to_owned()),
            ("buildinfo.compiled_for", env!("NN_TARGET").to_owned()),
        ]),
        policy: text("policy"),
        license: text("license"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_the_kernel() {
        let text = "# comment\n/dev/sda1 /media/my\\040drive ext4 rw 0 0\n//192.0.2.1/a /mnt/a cifs rw 0 0\nshort\n";
        let found: Vec<_> = mounts(text).map(|m| (m.device, m.point, m.kind)).collect();
        assert_eq!(found[0], ("/dev/sda1".into(), "/media/my drive".into(), "ext4".into()));
        assert_eq!((found.len(), found[1].2.as_str()), (2, "cifs"));
    }

    #[test]
    fn only_mounts_that_can_be_seen() {
        let text = "a /mnt/x ext4 rw\nb / ext4 rw\nc /mnt/y ext4 rw\nd /mnt/y ext4 rw\ne /tmp tmpfs rw\n\
                    f /run/x tmpfs rw\ng /mnt/z nfs rw\n";
        let seen = visible(mounts(text).collect());
        let names = |mounts: &[&Mount]| mounts.iter().map(|mount| mount.device.as_str()).collect::<String>();
        assert_eq!(names(&seen.iter().collect::<Vec<_>>()), "bdefg");
        assert_eq!(names(&seen.iter().filter(|mount| is_local(mount)).collect::<Vec<_>>()), "bde");
    }

    #[test]
    fn how_busy_the_processor_is() {
        let stat = |busy: u32, idle: u32| format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 1 2 3 4\n");
        let mut load = Load::default();
        assert_eq!(load.now(&stat(100, 100)), None);
        load.keep(1, &stat(100, 100));
        load.keep(2, &stat(110, 190));
        assert_eq!(load.minutes, [100]);
        // the time before the last minute does not count
        assert_eq!(load.now(&stat(160, 240)), Some(500));
        assert_eq!(load.now(&stat(160, 340)), Some(0));
        assert_eq!(load.now(&stat(160, 340)), None);
        for minute in 3..200 {
            load.keep(minute, &stat(160 + minute as u32, 400));
        }
        assert_eq!(load.minutes.len(), Load::KEPT);
        assert_eq!(ticks("intr 1 2 3"), None);
    }

    #[test]
    fn memory_and_names() {
        let text = "MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 600 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n";
        let (ram, swap) = memory(text);
        assert_eq!((ram, swap), (Share { total: 1_024_000, used: 409_600 }, Share::default()));
        let text = "PRETTY_NAME=\"A system 1.0\"\nID=x\nnothing\n";
        assert_eq!(joined(&[values(text).get("PRETTY_NAME"), values(text).get("none")]), "A system 1.0");
    }
}
