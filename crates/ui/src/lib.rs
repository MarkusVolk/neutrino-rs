//! Drawing, themes, input actions and screens. Knows neither the HAL nor DVB.

pub mod action;
mod bar;
pub mod canvas;
mod cursor;
pub mod details;
pub mod dialog;
pub mod events;
mod frame;
pub mod image;
pub mod infobar;
pub mod input;
pub mod keys;
pub mod list;
pub mod menu;
mod outline;
pub mod panel;
pub mod playerbar;
pub mod profile;
pub mod rect;
pub mod screen;
#[cfg(test)]
mod testing;
pub mod text;
pub mod theme;
mod window;

pub use action::{Action, Colour};
pub use canvas::{Canvas, Corners, Ink, Mask, Paint};
pub use details::{Details, DetailsScreen};
pub use dialog::{Answer, DialogScreen};
pub use events::{EventRow, EventsScreen};
pub use frame::Around;
pub use image::{Icons, Image};
pub use infobar::{BarPlace, InfoBar, InfoData, Programme};
pub use input::InputScreen;
pub use list::{ListScreen, Row};
pub use menu::{MenuData, MenuItem, MenuItemKind, MenuScreen, Shortcut};
pub use panel::{PanelScreen, Part, ProgressScreen};
pub use playerbar::{PlayerBar, PlayerData};
pub use profile::Profile;
pub use rect::Rect;
pub use screen::{Command, Reply, Screen, Skin};
pub use text::{CellFont, Face, Fonts};
pub use theme::Theme;
