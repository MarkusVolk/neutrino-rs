//! Channel lists, tuning and PSI tables: all that lies between a channel's name and its PIDs.
#![deny(unsafe_code)]

pub mod ait;
pub mod allocate;
mod cancel;
pub mod diseqc;
pub mod edit;
mod error;
pub mod frontend;
mod id;
pub mod lists;
pub mod memory;
pub mod options;
pub mod psi;
pub mod si;
pub mod sources;
mod sys;
pub mod text;
pub mod time;
pub mod tracks;
pub mod ts;
pub mod tuners;
pub mod watch;
pub mod webchannels;
pub mod zap;

pub use cancel::Cancel;
pub use error::{Error, Result};
pub use frontend::{Frontend, FrontendConfig};
pub use id::{ChannelId, TransponderId};
pub use lists::Lists;
pub use options::Options;
pub use tuners::{TunerId, Tuners};
