//! Recordings: from the transport stream to the files, timeshift, and the library of what is there.
//! Formats: docs/contracts/files.md, section 3. Rules: docs/checklist/core.md, "Recording" and "Timeshift".
#![deny(unsafe_code)]

pub mod cut;
mod engine;
pub mod episodes;
pub mod fetch;
pub mod info;
pub mod library;
pub mod logo;
pub mod marks;
pub mod names;
mod options;
mod psi;
pub mod radio;
mod recording;
mod rules;
pub mod source;
pub mod streams;
pub mod timeshift;

pub use engine::{End, Status, Why};
pub use info::MovieInfo;
pub use names::{Drives, LocalTime};
pub use options::Options;
pub use psi::tables;
pub use recording::{Change, Finished, Job, KeepError, Kind, Now, Programme, Recording, StartError};
pub use rules::{MAX_RECORDINGS, Warning, Warnings, manual_end};
pub use source::Source;

#[cfg(test)]
mod testing;
