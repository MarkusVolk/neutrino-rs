//! What the web server asks of the program it belongs to. Every method may be called from any thread.

use crate::pairing::Viewer;

/// All of it. Whatever has the parts is one.
pub trait Tv: Viewer + Look + 'static {}

impl<T: Viewer + Look + 'static> Tv for T {}

/// How the box looks and speaks.
pub trait Look: Send + Sync {
    /// That of the OSD, as ISO 639-1.
    fn language(&self) -> String;
}
