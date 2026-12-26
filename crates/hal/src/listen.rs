//! What the sound output plays, to draw it.

use std::ffi::c_void;
use std::ptr::NonNull;

unsafe extern "C" {
    fn nn_listen_start(rate: u32) -> *mut c_void;
    fn nn_listen_stop(listener: *mut c_void);
    fn nn_listen_latest(listener: *mut c_void, to: *mut f32, n: u32) -> u64;
}

/// Samples a second, of all channels together.
pub const RATE: u32 = 48_000;

/// Listens as long as it lives.
pub struct Listener(NonNull<c_void>);

impl Listener {
    /// None without `PipeWire`.
    pub fn new() -> Option<Self> {
        NonNull::new(unsafe { nn_listen_start(RATE) }).map(Self)
    }

    /// Fills this with the last samples; false as long as there are not so many.
    pub fn latest(&self, to: &mut [f32]) -> bool {
        let count = unsafe { nn_listen_latest(self.0.as_ptr(), to.as_mut_ptr(), to.len() as u32) };
        count >= to.len() as u64
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe { nn_listen_stop(self.0.as_ptr()) }
    }
}
