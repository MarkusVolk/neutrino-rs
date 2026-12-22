//! Runs the Lua plugins of the old Neutrino on LuaJIT.
//!
//! A plugin has its own thread and state. What it wants shown reaches the main loop as plain data
//! through [`Plugin::pump`], which hands it to the app's [`Host`]; the app answers when the viewer
//! has, and only the plugin waits for that.

mod abort;
mod api;
mod command;
mod description;
mod host;
mod plugin;

pub use abort::Abort;
pub use command::{Commands, Output, Shell};
pub use description::{Description, Kind};
pub use host::{Button, Hint, Host, Input, Item, ItemKind, Key, Menu, MessageBox, Page, Reply};
pub use plugin::{Outcome, Plugin};
