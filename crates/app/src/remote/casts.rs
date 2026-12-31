//! What phones hand over; `state/cast.rs` plays it.

use super::Remote;
use crate::state::State;
use nn_web::tv::{Cast, Casting, Casts};
use std::time::Duration;

impl Casts for Remote {
    fn takes_casts(&self) -> bool {
        self.kept().takes_casts
    }

    fn cast(&self, cast: &Cast) -> bool {
        let cast = cast.clone();
        self.act(move |state| state.cast(cast)).unwrap_or(false)
    }

    fn casting(&self) -> Casting {
        self.ask(|host| host.state().casting()).unwrap_or_default()
    }

    fn hold_cast(&self, on: bool) -> bool {
        self.act(move |state| state.hold_cast(on)).unwrap_or(false)
    }

    fn seek_cast(&self, to: Duration) -> bool {
        self.act(move |state| state.seek_cast(to)).unwrap_or(false)
    }

    fn stop_cast(&self) {
        self.act(|state: &mut State| ((), state.stop_cast()));
    }
}
