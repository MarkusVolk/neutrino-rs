//! HTTP/1.1 as far as a box needs it: a thread for each connection, limits on everything a caller chooses.

mod connection;
mod files;
mod message;
mod params;
mod server;
#[cfg(test)]
mod tests;

pub use files::Files;
pub(crate) use files::plain;
pub use message::{Body, Headers, Request, Response, reason};
pub use params::{Params, Url, form_fields};
pub use server::{Handler, Limits, Server, listen};

/// What the server calls itself; programs look for it to find boxes.
pub const SERVER: &str = "nhttpd/3.6.5 (yhttpd_core/1.3.2)";
