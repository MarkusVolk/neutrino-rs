//! Films of media libraries on their way to the recordings, one after the other, and stations that are recorded.

use crate::media::{Track, expand};
use crate::online::{self, Found, Wanted};
use nn_dvb::ChannelId;
use nn_epg::Entry;
use nn_record::fetch::{Fetch, Fetched, fetch};
use nn_record::{Drives, Options, radio};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Debug)]
pub enum News {
    /// How it went, with its number.
    Done(u32, Result<Fetched, String>),
    /// The recording of a station is over, with the number of files.
    Heard(u32, Result<usize, String>),
    /// What there is of a programme that the tuner records.
    Found(ChannelId, Box<Entry>, Found),
}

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
                        tell(News::Done(id, done.map_err(|e| e.to_string())));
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

    /// Goes beside the others. There is news in any case.
    pub fn record(&self, id: u32, job: radio::Job, tell: impl FnOnce(News) + Send + 'static) -> io::Result<()> {
        let stop = Arc::new(AtomicBool::new(false));
        self.stops.lock().unwrap_or_else(PoisonError::into_inner).insert(id, stop.clone());
        let stops = self.stops.clone();
        let record = move || {
            let now = crate::recorder::local(nn_hal::now());
            // the address may be that of a playlist
            let track = Track { address: job.address.clone(), ..Track::default() };
            let done = match expand(track).pop() {
                Some(Track { address, .. }) => {
                    radio::record(&radio::Job { address, ..job.clone() }, &Drives::default(), &now, &stop)
                }
                None => Err(io::Error::other("cannot be loaded")),
            };
            println!("[radio] {}: {done:?}", job.address);
            stops.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            tell(News::Heard(id, done.map_err(|e| e.to_string())));
        };
        std::thread::Builder::new().name("radio".into()).spawn(record).map(drop)
    }

    /// Without a hit there is no news.
    pub fn look(
        channel: ChannelId,
        entry: Box<Entry>,
        wanted: Wanted,
        tell: impl FnOnce(News) + Send + 'static,
    ) -> io::Result<()> {
        let look = move || match online::look(&wanted) {
            Ok(found) if found.is_certain => tell(News::Found(channel, entry, found)),
            Ok(_) => {}
            Err(e) => eprintln!("[load] {}: {e}", wanted.title),
        };
        std::thread::Builder::new().name("library".into()).spawn(look).map(drop)
    }

    /// Nothing is left of a film, and there is no news about it.
    pub fn stop(&self, id: u32) {
        if let Some(stop) = self.stops.lock().unwrap_or_else(PoisonError::into_inner).get(&id) {
            stop.store(true, Relaxed);
        }
    }
}
