//! The web server of the box: pages, the interfaces for programs and the server for assistants.
//! Contracts: docs/contracts/web.md, docs/contracts/mcp.md, docs/contracts/files.md sections 1.2, 1.7 and 1.13.
#![deny(unsafe_code)]

pub mod cert;
pub mod config;
mod date;
mod der;
pub mod http;
mod random;
mod text;
pub mod tls;

#[cfg(test)]
mod testdir;
