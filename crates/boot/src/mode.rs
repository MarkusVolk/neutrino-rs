//! The video mode. When it is the one Neutrino sends, too, the TV set keeps its picture from the first one on.

use crate::{partition, place, table, unknown};
use std::fs::{File, OpenOptions};
use std::io::{Read, Result};
use std::os::unix::fs::FileExt;

const PARTITION: &str = "baseparam";
/// Far more than the tables take.
const MOST: u64 = 0x1_0000;
/// The display of the HDMI output.
const DISPLAY: &str = "BASE_TABLE_DISP1";
const FORMAT: &str = "BASE_KEY_FMT";
const COLOURS: &str = "BASE_KER_HDMI_VIDEOMODE";
/// YCbCr 4:4:4, which is what the driver of the kernel sends.
const YCBCR444: u32 = 2;

/// The number the boot loader has for a `table::VIDEO_MODE`.
fn format_of(mode: i64) -> Option<u32> {
    Some(match mode {
        5 => 7,
        7 => 8,
        9 => 2,
        10 => 4,
        11 => 3,
        13 => 1,
        14 => 0,
        17 => 64,
        18 => 65,
        19 => 66,
        20 => 67,
        21 => 68,
        _ => return None,
    })
}

/// The places to change and what goes there; none if the tables are not as expected.
fn changes(data: &[u8], format: u32) -> Option<Vec<(usize, u32)>> {
    let display = table(data, DISPLAY)?;
    let mut changes = Vec::new();
    for (name, value) in [(FORMAT, format), (COLOURS, YCBCR444)] {
        let at = place(data, display.clone(), name)?;
        if crate::number(data, at)? != value {
            changes.push((at, value));
        }
    }
    Some(changes)
}

/// Tells the boot loader the mode for the next start. There is nothing to do where it has no such partition or no
/// number for the mode.
fn write(mode: i64) -> Result<bool> {
    let (Some(format), Some(path)) = (format_of(mode), partition(PARTITION)) else { return Ok(false) };
    let mut data = Vec::new();
    File::open(&path)?.take(MOST).read_to_end(&mut data)?;
    let changes = changes(&data, format).ok_or_else(unknown)?;
    if changes.is_empty() {
        return Ok(false);
    }
    let file = OpenOptions::new().write(true).open(&path)?;
    for (at, value) in changes {
        file.write_all_at(&value.to_le_bytes(), at as u64)?;
    }
    file.sync_all()?;
    Ok(true)
}

pub fn keep(mode: i64) {
    crate::in_background("bootmode", move || match write(mode) {
        Ok(true) => println!("[start] the boot loader sends video mode {mode} from now on"),
        Ok(false) => {}
        Err(e) => eprintln!("[start] the boot loader keeps its video mode: {e}"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{entry, partition};
    use crate::{HEAD, NAME};

    fn display(name: &str, format: u32, colours: u32) -> Vec<u8> {
        let mut entries = entry("BASE_KEY_SOURCE_DISP", &1u32.to_le_bytes());
        entries.extend(entry(FORMAT, &format.to_le_bytes()));
        entries.extend(entry("BASE_KEY_ASPECT", &[0; 12]));
        entries.extend(entry(COLOURS, &colours.to_le_bytes()));
        entry(name, &entries)
    }

    #[test]
    fn only_the_hdmi_display_changes() {
        let mut data = partition(&[display("BASE_TABLE_DISP0", 8, 0), display(DISPLAY, 8, 0)]);
        let found = changes(&data, 67).unwrap();
        assert_eq!(found.iter().map(|(_, value)| *value).collect::<Vec<_>>(), [67, YCBCR444]);
        for (at, value) in found {
            data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(data, partition(&[display("BASE_TABLE_DISP0", 8, 0), display(DISPLAY, 67, YCBCR444)]));
        assert_eq!(changes(&data, 67), Some(Vec::new()));
    }

    #[test]
    fn unknown_tables_stay() {
        let good = partition(&[display(DISPLAY, 8, 0)]);
        assert!(changes(&good, 1).is_some());
        let mut other = good.clone();
        other[0] = 0;
        assert_eq!(changes(&other, 1), None);
        assert_eq!(changes(&partition(&[display("BASE_TABLE_DISP0", 8, 0)]), 1), None);
        assert_eq!(changes(&partition(&[entry(DISPLAY, &entry(FORMAT, &[0; 8]))]), 1), None);
        // a length that leads out of the table
        let mut long = good.clone();
        long[HEAD + NAME + 4 + NAME] = 0xff;
        long[HEAD + NAME + 4 + NAME + 1] = 0xff;
        assert_eq!(changes(&long, 1), None);
        for end in 0..good.len() - 100 {
            assert_eq!(changes(&good[..end], 1), None, "{end}");
        }
        assert_eq!(changes(&vec![0xff; 4096], 1), None);
    }

    #[test]
    fn modes_without_a_number() {
        assert_eq!([13, 20, 7].map(format_of), [Some(1), Some(67), Some(8)]);
        assert_eq!([0, 6, 12, 15, 16, 99].map(format_of), [None; 6]);
    }
}
