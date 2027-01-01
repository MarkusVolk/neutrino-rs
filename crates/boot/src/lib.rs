//! What the boot loader of a HiSilicon box shows and how it sends it, so that the start is one picture from the first
//! moment on.
//!
//! Its partitions hold tables of named entries: a name of 32 bytes, the length and the value. A table is an entry
//! whose value is more entries.

pub mod mode;
pub mod picture;

use std::fs;
use std::io::{Error, ErrorKind};
use std::ops::Range;
use std::path::PathBuf;

const MAGIC: u32 = 0x0023_2323;
const HEAD: usize = 8;
const NAME: usize = 32;

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Where the value of an entry is.
fn find(data: &[u8], within: Range<usize>, name: &str) -> Option<Range<usize>> {
    let mut at = within.start;
    while at < within.end {
        let value = at + NAME + 4;
        let end = value.checked_add(number(data, at + NAME)? as usize)?;
        if end > within.end {
            return None;
        }
        let known = data.get(at..at + NAME)?;
        if known.split(|byte| *byte == 0).next() == Some(name.as_bytes()) {
            return Some(value..end);
        }
        at = end;
    }
    None
}

/// Where a table of the partition is.
fn table(data: &[u8], name: &str) -> Option<Range<usize>> {
    if number(data, 0)? != MAGIC {
        return None;
    }
    find(data, HEAD..HEAD.checked_add(number(data, 4)? as usize)?.min(data.len()), name)
}

/// Where the number of an entry is.
fn place(data: &[u8], table: Range<usize>, name: &str) -> Option<usize> {
    find(data, table, name).filter(|place| place.len() == 4).map(|place| place.start)
}

fn partition(name: &str) -> Option<PathBuf> {
    let line = format!("PARTNAME={name}");
    let is_it =
        |dir: &PathBuf| fs::read_to_string(dir.join("uevent")).is_ok_and(|text| text.lines().any(|l| l == line));
    let mut parts = fs::read_dir("/sys/class/block").ok()?.filter_map(|entry| Some(entry.ok()?.path()));
    Some(PathBuf::from("/dev").join(parts.find(is_it)?.file_name()?))
}

fn unknown() -> Error {
    Error::new(ErrorKind::InvalidData, "unknown tables")
}

fn in_background(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
        eprintln!("[start] {e}");
    }
}

#[cfg(test)]
mod testing {
    use super::*;

    pub fn entry(name: &str, value: &[u8]) -> Vec<u8> {
        let mut entry = name.as_bytes().to_vec();
        entry.resize(NAME, 0);
        entry.extend((value.len() as u32).to_le_bytes());
        entry.extend(value);
        entry
    }

    pub fn partition(tables: &[Vec<u8>]) -> Vec<u8> {
        let tables = tables.concat();
        let mut data = MAGIC.to_le_bytes().to_vec();
        data.extend((tables.len() as u32).to_le_bytes());
        data.extend(tables);
        data.resize(data.len() + 100, 0);
        data
    }
}
