//! The disks and partitions of the box as lsblk tells them, and the tools that mount, format and check them.

mod files;
mod tools;
mod watch;

pub use files::{FILE_SYSTEMS, FileSystem};
pub use tools::{Progress, can_partition, check, eject, format, mount, own_noise, rest_after, unmount};
pub use watch::watch;

use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Below it lies what comes and goes. Whatever is mounted elsewhere belongs to the system.
const MEDIA: &str = "/media";
/// The drive for the recordings always gets this place, whatever the kernel calls it.
pub const RECORD: &str = "/media/record";

const COLUMNS: &str = "KNAME,PKNAME,PATH,MAJ:MIN,TYPE,FSTYPE,LABEL,UUID,SIZE,VENDOR,MODEL,TRAN,MOUNTPOINTS";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Disk,
    Part,
    Rom,
}

/// A disk, or a partition with what is known of the disk it lies on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// As the kernel calls it.
    pub name: String,
    pub path: PathBuf,
    /// The name of the disk, its own one for a disk.
    pub disk: String,
    pub kind: Kind,
    pub fs: String,
    pub label: String,
    pub uuid: String,
    pub model: String,
    /// How the disk is connected; empty with kernels that do not say it.
    pub transport: String,
    pub size: u64,
    /// The rules of the box say that the disk is built in, even if it is connected by USB.
    pub internal: bool,
    /// A disk with partitions.
    pub has_parts: bool,
    pub points: Vec<PathBuf>,
}

/// What differs between the boxes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// The disks inside may belong to another system, so they are only used when somebody chose them.
    pub foreign_disks: bool,
    /// The memory card slots are the flash the box runs from.
    pub own_flash: bool,
    /// Also files that act as a disk, for tests.
    pub loops: bool,
}

/// Which drive holds the recordings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// Of its file system, empty for none yet.
    pub uuid: String,
    /// Nobody has chosen it.
    pub auto: bool,
}

impl Device {
    /// Mounted where only the system mounts something.
    pub fn is_of_system(&self) -> bool {
        self.points.iter().any(|point| !point.starts_with(MEDIA))
    }

    pub fn is_mounted(&self) -> bool {
        !self.points.is_empty()
    }

    pub fn is_disk(&self) -> bool {
        self.kind != Kind::Part
    }

    /// Model and size.
    pub fn title(&self) -> String {
        let name = if self.model.is_empty() { &self.name } else { &self.model };
        match self.size / 1_000_000 {
            mega @ ..10_000 => format!("{name} {mega} MB"),
            mega => format!("{name} {} GB", mega / 1000),
        }
    }

    /// Name, label and file system.
    pub fn describe(&self) -> String {
        let label = if self.label.is_empty() { String::new() } else { format!(" {}", self.label) };
        format!("{}{label} ({})", self.name, self.fs)
    }

    /// Something to mount: not a disk whose partitions carry the files, nothing that is part of something else.
    pub fn has_files(&self) -> bool {
        !self.fs.is_empty() && !files::is_foreign(&self.fs) && !(self.is_disk() && self.has_parts)
    }

    pub fn can_mount(&self) -> bool {
        self.has_files() && files::is_supported(&self.fs)
    }

    /// Whether what lies there is on this device.
    pub fn holds(&self, path: &Path) -> bool {
        self.points.iter().any(|point| path.starts_with(point))
    }

    fn is_inside(&self) -> bool {
        self.internal || matches!(self.transport.as_str(), "sata" | "ata" | "")
    }

    fn is_taken(&self, rules: Rules, record: &Record) -> bool {
        !rules.foreign_disks
            || self.internal
            || self.transport == "usb"
            || (!record.auto && !self.uuid.is_empty() && self.uuid == record.uuid)
    }
}

/// All of them, each disk before its partitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drives(pub Vec<Device>);

impl Drives {
    pub fn read(rules: Rules) -> io::Result<Self> {
        let out = Command::new("lsblk").args(["-J", "-l", "-b", "-o", COLUMNS]).output()?;
        if !out.status.success() {
            return Err(io::Error::other(format!("lsblk: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
        Self::parse(&out.stdout, rules, is_marked_internal)
    }

    /// `is_internal` gets the number of a disk.
    fn parse(json: &[u8], rules: Rules, is_internal: impl Fn(&str) -> bool) -> io::Result<Self> {
        let root: Value = serde_json::from_slice(json)?;
        let list = root["blockdevices"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut disks: Vec<(Device, Vec<Device>)> = Vec::new();
        for entry in list {
            let mut device = device(entry);
            match text(entry, "type").as_str() {
                "part" => {
                    let parent = text(entry, "pkname");
                    let Some((disk, parts)) = disks.iter_mut().find(|(disk, _)| disk.name == parent) else { continue };
                    disk.has_parts = true;
                    device.kind = Kind::Part;
                    device.disk.clone_from(&disk.name);
                    device.model.clone_from(&disk.model);
                    device.transport.clone_from(&disk.transport);
                    device.internal = disk.internal;
                    parts.push(device);
                }
                kind @ ("disk" | "rom" | "loop") if !is_hidden(&device.name, rules) => {
                    device.kind = if kind == "rom" { Kind::Rom } else { Kind::Disk };
                    device.internal = is_internal(&text(entry, "maj:min"));
                    disks.push((device, Vec::new()));
                }
                _ => {}
            }
        }
        Ok(Self(disks.into_iter().flat_map(|(disk, parts)| std::iter::once(disk).chain(parts)).collect()))
    }

    pub fn find(&self, name: &str) -> Option<&Device> {
        self.0.iter().find(|device| device.name == name)
    }

    /// The disk or one of its partitions is used by the system.
    pub fn is_of_system(&self, disk: &str) -> bool {
        self.0.iter().any(|device| device.disk == disk && device.is_of_system())
    }

    pub fn parts_of<'a>(&'a self, disk: &'a str) -> impl Iterator<Item = &'a Device> {
        self.0.iter().filter(move |device| device.disk == disk)
    }

    /// What is mounted without anybody asking for it.
    pub fn come_by_themselves(&self, rules: Rules, record: &Record) -> Vec<&Device> {
        let comes = |device: &&Device| {
            device.kind != Kind::Rom
                && device.can_mount()
                && !self.is_of_system(&device.disk)
                && device.is_taken(rules, record)
        };
        self.0.iter().filter(comes).collect()
    }

    /// Whether the disks the box may send to sleep are among them.
    pub fn is_taken(&self, disk: &str, rules: Rules, record: &Record) -> bool {
        self.parts_of(disk).any(|device| device.is_taken(rules, record))
    }

    /// The drive that is to hold the recordings from now on, if it is another one: until somebody chooses, the first
    /// one inside, and without one the first at the USB.
    pub fn new_record(&self, rules: Rules, record: &Record) -> Option<Record> {
        let on_system = |device: &Device| {
            self.is_of_system(&device.disk) && device.points.iter().any(|point| point == Path::new(RECORD))
        };
        if self.0.iter().any(on_system) {
            return None;
        }
        let usable = || self.come_by_themselves(rules, record).into_iter().filter(|device| !device.uuid.is_empty());
        let inside = usable().find(|device| device.is_inside());
        let usb = usable().find(|device| !device.is_inside() && device.transport == "usb");
        let chosen = self.0.iter().find(|device| !record.uuid.is_empty() && device.uuid == record.uuid);
        let take = if record.uuid.is_empty() {
            inside.or(usb)
        } else if !record.auto {
            None
        } else if !chosen.is_some_and(Device::is_inside) && inside.is_some() {
            inside
        } else if chosen.is_none() {
            usb
        } else {
            None
        };
        take.map(|device| Record { uuid: device.uuid.clone(), auto: true })
    }

    /// Where a device is mounted: by its label, or else by the number of its file system.
    pub fn place(device: &Device, record: &Record, is_used: impl Fn(&Path) -> bool) -> PathBuf {
        if !device.uuid.is_empty() && device.uuid == record.uuid {
            return RECORD.into();
        }
        let name = if device.label.is_empty() { &device.uuid } else { &device.label };
        let clean = |c: char| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' };
        let mut name: String = name.chars().map(clean).collect();
        if name.is_empty() || name.starts_with('.') {
            name.clone_from(&device.name);
        }
        let names = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name}-{n}")));
        let mut places = names.map(|name| Path::new(MEDIA).join(name));
        places.find(|place| place != Path::new(RECORD) && !is_used(place)).expect("they do not end")
    }
}

/// A mount point, or a directory with something in it. An empty one is what a drive left behind.
pub fn is_used(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(own), Ok(base)) = (dir.symlink_metadata(), Path::new(MEDIA).metadata()) else { return false };
    !own.is_dir() || own.dev() != base.dev() || dir.read_dir().map_or(true, |mut entries| entries.next().is_some())
}

fn text(entry: &Value, key: &str) -> String {
    entry[key].as_str().unwrap_or_default().trim().to_owned()
}

fn device(entry: &Value) -> Device {
    let name = text(entry, "kname");
    let path = Some(text(entry, "path")).filter(|path| !path.is_empty()).unwrap_or_else(|| format!("/dev/{name}"));
    let points = entry["mountpoints"].as_array().map(Vec::as_slice).unwrap_or_default();
    let points = points.iter().filter_map(Value::as_str).filter(|point| !point.is_empty());
    Device {
        path: path.into(),
        disk: name.clone(),
        name,
        kind: Kind::Disk,
        fs: text(entry, "fstype"),
        label: text(entry, "label"),
        uuid: text(entry, "uuid"),
        model: format!("{} {}", text(entry, "vendor"), text(entry, "model")).trim().to_owned(),
        transport: text(entry, "tran"),
        // older ones write it as a text
        size: entry["size"].as_u64().or_else(|| text(entry, "size").parse().ok()).unwrap_or(0),
        internal: false,
        has_parts: false,
        points: points.map(PathBuf::from).collect(),
    }
}

/// Memory, flash and what else is no drive.
fn is_hidden(name: &str, rules: Rules) -> bool {
    let is_card = name.starts_with("mmcblk");
    ["ram", "zram", "mtdblock", "nbd"].iter().any(|start| name.starts_with(start))
        || (name.starts_with("loop") && !rules.loops)
        || (is_card && (rules.own_flash || name.contains("boot") || name.contains("rpmb")))
}

/// What the rules of udev say about the disk with this number.
fn is_marked_internal(number: &str) -> bool {
    let known = std::fs::read_to_string(format!("/run/udev/data/b{number}")).unwrap_or_default();
    known.lines().any(|line| line == "E:NEUTRINO_INTERNAL=1")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: &str = r#"{"blockdevices": [
        {"kname":"sda", "pkname":null, "path":"/dev/sda", "maj:min":"8:0", "type":"disk", "fstype":null, "label":null,
         "uuid":null, "size":512110190592, "vendor":"JMicron ", "model":"Generic  ", "tran":"usb", "mountpoints":[null]},
        {"kname":"sda1", "pkname":"sda", "path":"/dev/sda1", "maj:min":"8:1", "type":"part", "fstype":"ext4",
         "label":"records", "uuid":"in", "size":512108789760, "mountpoints":["/media/record"]},
        {"kname":"mmcblk0", "pkname":null, "path":"/dev/mmcblk0", "maj:min":"179:0", "type":"disk", "fstype":null,
         "size":7650410496, "tran":"mmc", "mountpoints":[null]},
        {"kname":"mmcblk0p16", "pkname":"mmcblk0", "path":"/dev/mmcblk0p16", "maj:min":"179:16", "type":"part",
         "fstype":"ext4", "size":7509901312, "mountpoints":["/"]},
        {"kname":"sdb", "pkname":null, "path":"/dev/sdb", "maj:min":"8:16", "type":"disk", "fstype":"vfat",
         "label":"MY STICK", "uuid":"out", "size":"4000000000", "vendor":null, "model":"Stick", "tran":"usb",
         "mountpoints":[null]},
        {"kname":"zram0", "pkname":null, "type":"disk", "fstype":"swap", "mountpoints":["[SWAP]"]},
        {"kname":"sr0", "pkname":null, "type":"rom", "fstype":"iso9660", "uuid":"cd", "mountpoints":[null]}
    ]}"#;

    fn drives(rules: Rules) -> Drives {
        Drives::parse(BOX.as_bytes(), rules, |number| number == "8:0").unwrap()
    }

    fn names<'a>(devices: impl IntoIterator<Item = &'a Device>) -> Vec<&'a str> {
        devices.into_iter().map(|device| device.name.as_str()).collect()
    }

    #[test]
    fn what_lsblk_says() {
        let all = drives(Rules { own_flash: true, ..Rules::default() });
        assert_eq!(names(&all.0), ["sda", "sda1", "sdb", "sr0"]);
        let part = all.find("sda1").unwrap();
        assert_eq!((part.disk.as_str(), part.title().as_str()), ("sda", "JMicron Generic 512 GB"));
        assert!(part.internal && part.holds(Path::new("/media/record/movies")) && !part.is_of_system());
        assert_eq!(part.describe(), "sda1 records (ext4)");
        assert!(all.find("sda").unwrap().has_parts);
        assert_eq!(all.find("sdb").unwrap().title(), "Stick 4000 MB");
        let all = drives(Rules::default());
        assert!(all.is_of_system("mmcblk0"));
        assert!(!all.is_of_system("sda"));
    }

    #[test]
    fn who_holds_the_recordings() {
        let rules = Rules { own_flash: true, ..Rules::default() };
        let none = Record { uuid: String::new(), auto: true };
        let mut all = drives(rules);
        for device in &mut all.0 {
            // the file systems of the machine the test runs on are not asked
            device.fs = if device.has_files() && device.kind != Kind::Rom { "ext4".into() } else { String::new() };
        }
        assert_eq!(all.new_record(rules, &none).unwrap().uuid, "in");
        let of = |uuid: &str, auto| Record { uuid: uuid.into(), auto };
        // one inside comes: it is taken instead, but not from somebody who has chosen
        assert_eq!(all.new_record(rules, &of("out", true)).unwrap().uuid, "in");
        assert_eq!(all.new_record(rules, &of("out", false)), None);
        assert_eq!(all.new_record(rules, &of("in", true)), None);
        all.0.retain(|device| device.disk != "sda");
        assert_eq!(all.new_record(rules, &of("in", true)).unwrap().uuid, "out");
        assert_eq!(all.new_record(rules, &of("in", false)), None);
    }

    #[test]
    fn disks_of_others() {
        let rules = Rules { foreign_disks: true, own_flash: true, ..Rules::default() };
        let mut all = drives(rules);
        for device in &mut all.0 {
            device.internal = false;
            if device.disk == "sda" {
                device.transport = "sata".into();
            }
        }
        assert!(!all.is_taken("sda", rules, &Record::default()));
        assert!(all.is_taken("sda", rules, &Record { uuid: "in".into(), auto: false }));
        assert!(all.is_taken("sdb", rules, &Record::default()));
    }

    #[test]
    fn places() {
        let all = drives(Rules::default());
        let (stick, disk) = (all.find("sdb").unwrap(), all.find("sda1").unwrap());
        let record = Record { uuid: "in".into(), auto: true };
        assert_eq!(Drives::place(disk, &record, |_| true), Path::new(RECORD));
        assert_eq!(Drives::place(stick, &record, |_| false), Path::new("/media/MY_STICK"));
        let taken = |place: &Path| place == Path::new("/media/MY_STICK");
        assert_eq!(Drives::place(stick, &record, taken), Path::new("/media/MY_STICK-2"));
        let mut odd = Device { label: "record".into(), ..stick.clone() };
        assert_eq!(Drives::place(&odd, &record, |_| false), Path::new("/media/record-2"));
        odd.label = "..".into();
        assert_eq!(Drives::place(&odd, &record, |_| false), Path::new("/media/sdb"));
    }
}
