//! The OSD in the hands of another thread, for as long as the program itself has nothing to draw.

use crate::{Hal, Rect, ffi};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{Builder, JoinHandle};

/// What the other thread has of it: a picture of its own, that `blit` puts on the screen whole.
pub struct Loan {
    pixels: Vec<u32>,
    size: (usize, usize),
    wanted: Arc<AtomicBool>,
}

impl Loan {
    /// The pixels, width, height and stride, as `Hal::osd`.
    pub fn osd(&mut self) -> (&mut [u32], usize, usize, usize) {
        (&mut self.pixels, self.size.0, self.size.1, self.size.0)
    }

    pub fn blit(&mut self, r: Rect) {
        // SAFETY: the picture is as large as the OSD, which keeps its size until take_back()
        unsafe { ffi::nn_osd_blit_from(self.pixels.as_ptr(), r.x0, r.y0, r.x1, r.y1) }
    }

    /// How much there is of a picture that hides all behind it, in percent, from the next `blit` on.
    pub fn fade(&mut self, percent: u8) {
        // SAFETY: no more than a number is set
        unsafe { ffi::nn_osd_fade(percent.into()) }
    }

    /// The program needs it now.
    pub fn is_wanted(&self) -> bool {
        self.wanted.load(Ordering::Relaxed)
    }
}

pub(crate) struct Lent {
    thread: JoinHandle<()>,
    wanted: Arc<AtomicBool>,
}

impl Hal {
    /// Lets a thread draw until it is through. It is to look at `is_wanted` often: the next one who needs the OSD
    /// waits for it.
    pub fn lend(&mut self, work: impl FnOnce(&mut Loan) + Send + 'static) -> io::Result<()> {
        let (_, w, h, _) = self.osd();
        let wanted = Arc::new(AtomicBool::new(false));
        let mut loan = Loan { pixels: vec![0; w * h], size: (w, h), wanted: wanted.clone() };
        let thread = Builder::new().name("osd-loan".into()).spawn(move || work(&mut loan))?;
        self.loan = Some(Lent { thread, wanted });
        Ok(())
    }

    pub fn is_lent(&self) -> bool {
        self.loan.as_ref().is_some_and(|lent| !lent.thread.is_finished())
    }

    pub fn take_back(&mut self) {
        if let Some(lent) = self.loan.take() {
            lent.wanted.store(true, Ordering::Relaxed);
            let _ = lent.thread.join();
            // SAFETY: as in fade(); what it shows goes with the next blit
            unsafe { ffi::nn_osd_fade(100) }
        }
    }

    /// The mode of a display that has nobody else, from the start on: `<width>x<height>@<rate>`. To be said before
    /// `open`, and before there are other threads.
    pub fn begin_with(mode: &str) {
        // SAFETY: nobody reads the environment meanwhile
        unsafe { std::env::set_var("GLFB_MODE", mode) };
    }
}
