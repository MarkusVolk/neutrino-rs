//! The settings: the `key=value` files of the old program, and what is known about each key.
//! Formats: docs/contracts/files.md, sections 0.2, 0.4 and 1.1.

mod atomic;
mod import;
mod keyvalues;
pub mod lists;
pub mod look;
mod migrate;
mod setting;
mod settings;
pub mod table;

pub use atomic::write;
pub use import::import;
pub use keyvalues::KeyValues;
pub use setting::{Bool, Choice, Int, Kind, Setting, Text, Typed};
pub use settings::Settings;

/// Width, height and rate of a `table::VIDEO_MODE`; none for those of old TV sets and for the automatic one.
pub fn display_mode(number: i64) -> Option<(u32, u32, &'static str)> {
    let Kind::Choice { values, .. } = table::VIDEO_MODE.info().kind else { return None };
    let (_, name) = values.iter().find(|(known, _)| *known == number)?;
    let (lines, rate) = name.strip_suffix(" Hz")?.split_once(' ')?;
    let lines: u32 = lines.trim_end_matches(['p', 'i']).parse().ok()?;
    Some((lines * 16 / 9, lines, rate))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_modes_of_the_display() {
        assert_eq!(super::display_mode(13), Some((1920, 1080, "50")));
        assert_eq!(super::display_mode(7), Some((1280, 720, "50")));
        assert_eq!(super::display_mode(15), Some((1920, 1080, "23.97")));
        assert_eq!(super::display_mode(20), Some((3840, 2160, "50")));
        assert_eq!([0, 4, 12, 99].map(super::display_mode), [None; 4]);
    }
}
