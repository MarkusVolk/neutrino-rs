//! Runs the Lua plugins of the old Neutrino on LuaJIT.
//!
//! A plugin has its own thread and state. What it wants shown reaches the main loop as plain data
//! through [`Plugin::pump`], which hands it to the app's [`Host`]; the app answers when the viewer
//! has, and only the plugin waits for that.

mod abort;
mod api;
mod command;
mod description;
mod files;
mod host;
mod media;
mod menu;
mod plugin;
mod programs;
mod screen;

pub use abort::Abort;
pub use command::{Commands, Output, Shell};
pub use description::{After, Description, Integration, Kind};
pub use host::{
    Button, Chosen, Hint, Host, Input, Item, ItemKind, Key, Menu, MessageBox, Page, Panel, Part, Place, Played,
    Progress, Reply, Video, View,
};
pub use plugin::{Outcome, Plugin};

/// As one word of the shell, whatever is in it.
pub fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}
