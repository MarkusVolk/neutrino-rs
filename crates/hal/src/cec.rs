//! The TV set on the other end of the HDMI cable.

use crate::{Hal, ffi};
use std::sync::{Mutex, PoisonError};

/// What the viewer has set about it. The numbers are those of libstb-hal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cec {
    /// 0 for off.
    pub mode: i32,
    pub volume: i32,
    /// The TV set goes to standby with the box.
    pub standby: bool,
    /// It comes on with the box.
    pub view: bool,
}

/// What the TV set wants of the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CecRequest {
    /// It came on or switched to the box, or its power key was pressed; the number tells which.
    Wake(i32),
    /// It went to standby or shows something else.
    Sleep,
}

const SLEEP: i32 = 2;

type Tell = Box<dyn Fn(CecRequest) + Send>;
static TELL: Mutex<Option<Tell>> = Mutex::new(None);

extern "C" fn told(event: i32) {
    let tell = TELL.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(tell) = &*tell {
        tell(if event == SLEEP { CecRequest::Sleep } else { CecRequest::Wake(event) });
    }
}

impl Hal {
    pub fn set_cec(&mut self, cec: &Cec) {
        self.cec_follow(cec.standby, cec.view);
        unsafe { ffi::nn_cec_set(cec.mode, cec.volume) }
    }

    /// Whether the TV set goes to standby and comes on with the box from now on.
    pub fn cec_follow(&mut self, standby: bool, view: bool) {
        unsafe { ffi::nn_cec_follow(standby, view) }
    }

    /// `tell` runs on a thread of libstb-hal and only passes it on.
    pub fn cec_listen(&mut self, tell: Option<Tell>) {
        let listen = tell.as_ref().map(|_| told as extern "C" fn(i32));
        *TELL.lock().unwrap_or_else(PoisonError::into_inner) = tell;
        // SAFETY: the function is there as long as the program
        unsafe { ffi::nn_cec_listen(listen) }
    }

    /// Whether it still holds, as it may have waited.
    pub fn cec_holds(&self, request: CecRequest) -> bool {
        let event = if let CecRequest::Wake(event) = request { event } else { SLEEP };
        unsafe { ffi::nn_cec_is_current(event) }
    }
}
