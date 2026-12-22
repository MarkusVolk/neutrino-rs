//! Subtitles and teletext. Everything here is fed with the packets of a PID and answers with what is to be shown;
//! where the packets, the clock, the fonts and the pixels come from is the affair of the caller.
//!
//! `pes::Assembler` makes PES packets of transport packets. `dvb::Decoder` and `teletext::Subtitles` turn them into
//! cues, which `Schedule` brings at their time. `teletext::Store` collects the pages, `teletext::View` is what the
//! viewer does with them, and `teletext::Renderer` draws what the view shows.
#![deny(unsafe_code)]

pub mod dvb;
pub mod pes;
mod schedule;
pub mod teletext;
mod tracks;

pub use pes::Pts;
pub use schedule::{Change, Cue, Schedule};
pub use tracks::{Kind, Track, choose, teletext, tracks};
