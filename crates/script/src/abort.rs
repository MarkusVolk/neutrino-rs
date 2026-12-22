use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

type Wake = Box<dyn FnOnce() + Send>;

/// Ends a plugin from another thread, also while it waits for an answer or a program.
#[derive(Default)]
pub struct Abort {
    set: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

impl Abort {
    pub fn is_set(&self) -> bool {
        self.set.load(Ordering::Acquire)
    }

    /// `wake` ends the wait that follows, until the guard is dropped. None when aborted already.
    pub fn during(&self, wake: impl FnOnce() + Send + 'static) -> Option<Waiting<'_>> {
        let mut slot = self.lock();
        if self.is_set() {
            return None;
        }
        *slot = Some(Box::new(wake));
        Some(Waiting(self))
    }

    pub(crate) fn fire(&self) {
        // under the lock, so that `during` either sees the flag or has its wake called
        let mut slot = self.lock();
        self.set.store(true, Ordering::Release);
        if let Some(wake) = slot.take() {
            wake();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Wake>> {
        self.wake.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Waiting<'a>(&'a Abort);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        *self.0.lock() = None;
    }
}
