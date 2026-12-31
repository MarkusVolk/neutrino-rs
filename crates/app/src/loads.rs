//! Films of media libraries on their way to the recordings, one after the other.

use nn_record::fetch::{Fetch, Fetched, fetch};
use nn_record::{Drives, Options};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};

/// How it went, with its number.
#[derive(Debug)]
pub struct News(pub u32, pub Result<Fetched, String>);

type Stops = Arc<Mutex<HashMap<u32, Arc<AtomicBool>>>>;

pub struct Loads {
    jobs: Sender<(u32, Box<(Fetch, Options)>)>,
    stops: Stops,
}

impl Loads {
    pub fn new(tell: impl Fn(News) + Send + 'static) -> io::Result<Self> {
        let (jobs, wanted) = mpsc::channel::<(u32, Box<(Fetch, Options)>)>();
        let stops = Stops::default();
        let known = stops.clone();
        std::thread::Builder::new().name("loads".into()).spawn(move || {
            for (id, job) in wanted {
                let stop = known.lock().unwrap_or_else(PoisonError::into_inner).get(&id).cloned().unwrap_or_default();
                if !stop.load(Relaxed) {
                    let now = crate::recorder::local(nn_hal::now());
                    let done = fetch(&job.0, &job.1, &Drives::default(), &now, &stop);
                    println!("[load] {}: {done:?}", job.0.address);
                    if !stop.load(Relaxed) {
                        tell(News(id, done.map_err(|e| e.to_string())));
                    }
                }
                known.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            }
        })?;
        Ok(Self { jobs, stops })
    }

    pub fn start(&self, id: u32, job: Fetch, options: Options) {
        self.stops.lock().unwrap_or_else(PoisonError::into_inner).insert(id, Arc::default());
        // the thread lives as long as the program
        let _ = self.jobs.send((id, Box::new((job, options))));
    }

    /// Nothing is left of it, and there is no news about it.
    pub fn stop(&self, id: u32) {
        if let Some(stop) = self.stops.lock().unwrap_or_else(PoisonError::into_inner).get(&id) {
            stop.store(true, Relaxed);
        }
    }
}
