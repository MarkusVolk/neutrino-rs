//! Timers, series timers, and when the box sleeps and wakes. No clock, threads or sockets in here: every call is given
//! the time and answers with what is to be done and when to ask again.
//! Rules: docs/checklist/core.md, formats: docs/contracts/files.md, sections 1.6 and 1.12.
#![deny(unsafe_code)]

mod file;
mod overlap;
mod power;
mod repeat;
mod series;
mod timer;
mod timers;
mod world;

#[cfg(test)]
mod testworld;

pub use power::{Power, PowerRules, Status, Step, start_in_standby, woken_for_recording};
pub use repeat::Repeat;
pub use series::{Looked, NoRule, Recorded, Rule, SeriesRules, series_name};
pub use timer::{Action, Event, NewTimer, RemoteTimer, State, Target, Timer, Tracks};
pub use timers::{Answer, Change, Refused, Timers, Wake};
pub use world::{Programme, World};
