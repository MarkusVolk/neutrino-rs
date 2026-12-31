//! The web server of the box: pages, the interfaces for programs and the server for assistants.
//! Contracts: docs/contracts/web.md, docs/contracts/mcp.md, docs/contracts/files.md sections 1.2, 1.7 and 1.13.
#![deny(unsafe_code)]

pub mod access;
mod api;
pub mod cert;
pub mod config;
mod control;
mod date;
mod der;
pub mod http;
mod json;
mod keys;
pub mod mcp;
pub mod pairing;
pub mod random;
pub mod recordings;
pub mod renderer;
pub mod site;
pub mod ssdp;
pub mod start;
pub mod surroundings;
mod text;
pub mod tls;
pub mod tv;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod testdir;
