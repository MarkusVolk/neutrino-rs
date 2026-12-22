//! Drawing, themes, input actions and screens. Knows neither the HAL nor DVB.

pub mod action;
mod bar;
pub mod canvas;
pub mod dialog;
pub mod image;
pub mod infobar;
pub mod input;
pub mod keys;
pub mod list;
pub mod menu;
mod outline;
pub mod profile;
pub mod rect;
pub mod screen;
#[cfg(test)]
mod testing;
pub mod text;
pub mod theme;
mod window;

pub use action::{Action, Colour};
pub use canvas::{Canvas, Corners, Paint};
pub use dialog::{Answer, DialogScreen};
pub use image::{Icons, Image};
pub use infobar::{BarPlace, InfoBar, InfoData, Programme};
pub use input::InputScreen;
pub use list::{ListScreen, Row};
pub use menu::{MenuItem, MenuItemKind, MenuScreen, Shortcut};
pub use profile::Profile;
pub use rect::Rect;
pub use screen::{Command, Reply, Screen, Skin};
pub use text::{Face, Fonts};
pub use theme::Theme;
