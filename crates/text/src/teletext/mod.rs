//! Teletext, EN 300 706: level 1.5 and most of level 2.5, with TOP and FLOF.

mod chars;
mod coding;
mod number;
mod objects;
mod render;
mod screen;
mod settings;
mod shapes;
mod store;
mod subtitles;
mod tables;
#[cfg(test)]
mod testing;
mod view;

pub use chars::Charset;
pub use number::{PageId, PageNumber};
pub use render::{Glyphs, Layout, Rect, Renderer, Split, Target, layout};
pub use screen::{Cell, Flash, Glyph, LINES, NOTICE, Options, Screen, TRANSPARENT};
pub use settings::{Favourites, Settings};
pub use store::{Received, Store};
pub use subtitles::Subtitles;
pub use view::{Action, Frame, Link, Look, MenuEntry, Outcome, OverviewLine, Shortcut, Value, View, Zoom};
