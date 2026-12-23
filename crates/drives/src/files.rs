//! File systems: which the kernel knows, and the tools for them.

use crate::tools::find;
use std::path::PathBuf;

/// The tools that make and check a file system.
#[derive(Debug, PartialEq, Eq)]
pub struct FileSystem {
    pub name: &'static str,
    make: &'static [&'static str],
    pub(crate) make_options: &'static [&'static str],
    pub(crate) label: &'static str,
    /// Longer ones are cut.
    pub longest_label: usize,
    check: &'static str,
    pub(crate) check_options: &'static [&'static str],
    /// The partition table for it. Every television and every car radio reads the old one.
    pub(crate) table: &'static str,
}

const GPT: &str = "label: gpt\n,,L\n";

const fn ext(name: &'static str, make: &'static [&'static str], check: &'static str) -> FileSystem {
    let (make_options, check_options): (&[&str], &[&str]) = (&["-m", "0"], &["-C", "1", "-f", "-y"]);
    FileSystem { name, make, make_options, label: "-L", longest_label: 16, check, check_options, table: GPT }
}

pub static FILE_SYSTEMS: [FileSystem; 7] = [
    ext("ext4", &["mkfs.ext4"], "fsck.ext4"),
    ext("ext3", &["mkfs.ext3"], "fsck.ext3"),
    ext("ext2", &["mkfs.ext2"], "fsck.ext2"),
    FileSystem {
        name: "f2fs",
        make: &["mkfs.f2fs"],
        make_options: &["-f"],
        label: "-l",
        longest_label: 32,
        check: "fsck.f2fs",
        check_options: &["-a"],
        table: GPT,
    },
    FileSystem {
        name: "vfat",
        make: &["mkfs.fat", "mkfs.vfat"],
        make_options: &[],
        label: "-n",
        longest_label: 11,
        check: "fsck.vfat",
        check_options: &["-a"],
        table: "label: dos\n,,c\n",
    },
    FileSystem {
        name: "exfat",
        make: &["mkfs.exfat"],
        make_options: &[],
        label: "-L",
        longest_label: 15,
        check: "fsck.exfat",
        check_options: &["-y"],
        table: "label: dos\n,,7\n",
    },
    FileSystem {
        name: "xfs",
        make: &["mkfs.xfs"],
        make_options: &["-f"],
        label: "-L",
        longest_label: 12,
        check: "xfs_repair",
        check_options: &[],
        table: GPT,
    },
];

impl FileSystem {
    pub fn of(name: &str) -> Option<&'static Self> {
        FILE_SYSTEMS.iter().find(|fs| fs.name == name)
    }

    pub(crate) fn maker(&self) -> Option<PathBuf> {
        self.make.iter().find_map(|tool| find(tool))
    }

    pub(crate) fn checker(&self) -> Option<PathBuf> {
        find(self.check)
    }

    pub fn can_be_made(&self) -> bool {
        is_supported(self.name) && self.maker().is_some()
    }

    pub fn can_be_checked(&self) -> bool {
        self.checker().is_some()
    }
}

/// Belongs to something else and is never mounted by itself.
pub(crate) fn is_foreign(name: &str) -> bool {
    const OTHERS: [&str; 7] =
        ["swap", "crypto_LUKS", "LVM2_member", "linux_raid_member", "zfs_member", "bcache", "BitLocker"];
    OTHERS.contains(&name)
}

/// The running kernel has it, or has a module for it.
pub(crate) fn is_supported(name: &str) -> bool {
    let loaded = std::fs::read_to_string("/proc/filesystems").unwrap_or_default();
    if loaded.lines().any(|line| line.split('\t').nth(1) == Some(name)) {
        return true;
    }
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let modules = std::fs::read_to_string(format!("/lib/modules/{}/modules.alias", release.trim()));
    let alias = format!("fs-{name}");
    modules.unwrap_or_default().lines().any(|line| line.split(' ').nth(1) == Some(&alias))
}
