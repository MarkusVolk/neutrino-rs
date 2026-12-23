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
