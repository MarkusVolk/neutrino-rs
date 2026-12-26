//! The programme guide of the running program: who reads it, and the clock it needs.

use crate::state::{Programmes, channels_of};
use crate::webchannels::{KEPT, curl};
use nn_config::lists::Sources;
use nn_config::{Settings, table};
use nn_dvb::psi::{Demux, SectionReader};
use nn_dvb::text::Encodings;
use nn_dvb::time::{self, CLOCK_PID};
use nn_dvb::{Cancel, ChannelId, Lists};
use nn_epg::map::Maps;
use nn_epg::read::{Clock, DemuxSections, Notice, Reader, Task};
use nn_epg::xmltv::{self, Cache, Names};
use nn_epg::{Filter, Languages, Limits, PERIOD, Shared, Store, TimeFilter, Upkeep, saved, shared};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The clock of the box, and whether to trust it.
pub struct BoxClock {
    right: AtomicBool,
    begun: Instant,
}

impl BoxClock {
    fn is_right(&self) -> bool {
        // a server may have set it meanwhile
        self.right.load(Ordering::Relaxed)
            || nn_hal::clock_is_synchronized() && {
                self.right.store(true, Ordering::Relaxed);
                true
            }
    }
}

impl Clock for BoxClock {
    fn now(&self) -> Option<i64> {
        self.is_right().then(nn_hal::now)
    }

    fn passed(&self) -> Duration {
        self.begun.elapsed()
    }

    fn sleep(&self, time: Duration, cancel: &Cancel) -> bool {
        cancel.sleep(time)
    }
}

/// It is not saved for standby again before this.
const SAVE_AGAIN: Duration = Duration::from_secs(900);

/// What the guide tells the main loop.
#[derive(Clone, Copy, Debug)]
pub enum News {
    Guide(Notice),
    /// The guide beside live TV was read; the number is the one that was given.
    Scanned(u64),
    /// The saved guide was read, or the clock is right now.
    Changed,
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

pub struct Guide {
    store: Shared,
    encodings: Arc<Encodings>,
    trust: Arc<TimeFilter>,
    clock: Arc<BoxClock>,
    tell: Tell,
    /// Where it is saved, if the settings want that.
    save: Option<PathBuf>,
    options: Options,
    upkeep: Upkeep,
    asked: Duration,
    /// The guides in the XMLTV format, and whose they are.
    guides: Vec<String>,
    names: Arc<Names>,
    /// The downloads kept from before that were read.
    kept: Arc<Mutex<HashSet<String>>>,
    // --- threads ---
    watched: Vec<Task>,
    loading: Option<Task>,
    saving: Option<Task>,
    importing: Option<Task>,
    /// When that began.
    saved: Option<Duration>,
}

fn limits(settings: &Settings) -> Limits {
    let number = |setting: nn_config::Int| settings.get(setting).max(0) as u32;
    Limits::new(
        number(table::EPG_CACHE_TIME),
        number(table::EPG_EXTENDEDCACHE_TIME),
        number(table::EPG_OLD_EVENTS),
        number(table::EPG_MAX_EVENTS),
    )
}

/// What of the guide is wanted besides the limits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Options {
    /// It is saved every hour, not only at the end.
    saves_often: bool,
    /// So often the saved one is read again, which another box may write.
    reads_often: Option<PathBuf>,
    /// Only the guide of the favourites is kept.
    favourites: bool,
}

impl Options {
    fn new(settings: &Settings) -> Self {
        let reads = settings.get(table::EPG_READ) && settings.get(table::EPG_READ_FREQUENTLY);
        Self {
            saves_often: settings.get(table::EPG_SAVE_FREQUENTLY),
            reads_often: reads.then(|| settings.get(table::EPG_DIR).into()),
            favourites: settings.get(table::EPG_SAVE_MODE),
        }
    }
}

fn save_dir(settings: &Settings) -> Option<PathBuf> {
    settings.get(table::EPG_SAVE).then(|| settings.get(table::EPG_DIR).into())
}

/// Of the user and of the lists of web channels.
fn maps(config: &Path) -> Maps {
    let [own, system] = crate::webchannels::folders(false);
    Maps::load(&[&config.join("zapit"), &system, &own])
}

impl Guide {
    pub fn settings_changed(&mut self, settings: &Settings) {
        self.save = save_dir(settings);
        self.options = Options::new(settings);
        self.store.write().set_limits(limits(settings));
    }

    /// Begins with the saved guide. `config` is the CONFIGDIR.
    pub fn start(settings: &Settings, config: &Path, tell: impl Fn(News) + Send + Sync + 'static) -> io::Result<Self> {
        let zapit = config.join("zapit");
        let store = shared(Store::new(limits(settings), Filter::load(&zapit.join("epgfilter.xml"))));
        let encodings = std::fs::read(config.join("encoding.conf")).unwrap_or_default();
        let clock = Arc::new(BoxClock { right: AtomicBool::new(false), begun: Instant::now() });
        let dir = PathBuf::from(settings.get(table::EPG_DIR));
        let mut guide = Self {
            store,
            encodings: Arc::new(Encodings::parse(&encodings)),
            trust: Arc::new(TimeFilter::load(&zapit.join("dvbtimefilter.xml"))),
            tell: Arc::new(tell),
            save: save_dir(settings),
            options: Options::new(settings),
            upkeep: Upkeep::new(Duration::ZERO),
            asked: Duration::ZERO,
            clock,
            watched: Vec::new(),
            loading: None,
            saving: None,
            importing: None,
            guides: Vec::new(),
            names: Arc::default(),
            kept: Arc::default(),
            saved: None,
        };
        if settings.get(table::EPG_READ) {
            guide.load(dir)?;
        }
        Ok(guide)
    }

    fn load(&mut self, dir: PathBuf) -> io::Result<()> {
        let (store, clock, tell) = (self.store.clone(), self.clock.clone(), self.tell.clone());
        self.loading = Some(Task::start("epg-load", move |cancel| {
            // what is over is told by the clock
            while !clock.is_right() {
                if !cancel.sleep(Duration::from_secs(1)) {
                    return;
                }
            }
            let begun = Instant::now();
            let count = saved::load(&dir, &store, nn_hal::now(), &cancel);
            println!("[guide] {count} programmes from {} in {} ms", dir.display(), begun.elapsed().as_millis());
            nn_hal::trim_memory("guide read");
            tell(News::Changed);
        })?);
        Ok(())
    }

    /// For the questions of the screens. Reads the guides of the settings and of the lists if there are others now.
    pub fn programmes(&mut self, config: &Path, lists: &Lists, settings: &Settings) -> Programmes {
        self.keep_favourites(config, lists);
        let mut maps = maps(config);
        for (channel, web) in &lists.web {
            if let Some(guide) = web.guide {
                maps.channels.entry(*channel).or_insert(guide);
            }
        }
        let names = names(lists, &maps);
        // they show the guide of the first one with their name
        maps.channels.extend(&names.same);
        let mut guides = settings.sources(Sources::Guides);
        guides.extend(lists.web_guides.iter().cloned());
        let mut seen = HashSet::new();
        guides.retain(|guide| seen.insert(guide.clone()));
        if (&guides, &names) != (&self.guides, &*self.names) {
            (self.guides, self.names) = (guides, Arc::new(names));
            self.read_all_guides();
        }
        let languages = Languages::load(&config.join("epglanguages.conf"));
        Programmes::new(self.store.clone(), languages, maps.channels)
    }

    /// Which channels have a guide; to be called when the setting or the favourites change.
    pub fn keep_favourites(&self, config: &Path, lists: &Lists) {
        let mut filter = Filter::load(&config.join("zapit/epgfilter.xml"));
        if self.options.favourites {
            let favourites = lists.tv.iter().chain(&lists.radio).filter(|bouquet| bouquet.is_favourites());
            filter = filter.with_favourites(favourites.flat_map(|bouquet| bouquet.channels.iter().copied()));
        }
        self.store.write().set_filter(filter);
    }

    /// Reads the guides in the XMLTV format, in place of a reading that still goes on.
    pub fn read_guides(&mut self) {
        self.upkeep.xmltv_read(self.clock.passed());
        self.importing = None;
        if self.guides.is_empty() {
            return;
        }
        let import = Import {
            guides: self.guides.clone(),
            names: self.names.clone(),
            store: self.store.clone(),
            clock: self.clock.clone(),
            kept: self.kept.clone(),
            tell: self.tell.clone(),
        };
        let task = Task::start("epg-xmltv", move |cancel| {
            import.run(&cancel);
            nn_hal::trim_memory("guides read");
        });
        self.importing = task.inspect_err(|e| eprintln!("[guide] {e}")).ok();
    }

    /// Also what was read before.
    pub fn read_all_guides(&mut self) {
        self.importing = None;
        lock(&self.kept).clear();
        self.read_guides();
    }

    /// Seconds since 1970, once the clock is right.
    pub fn now(&self) -> Option<i64> {
        self.clock.now()
    }

    /// Nothing is read any more.
    pub fn leave(&mut self) {
        self.watched.clear();
    }

    /// How texts from the air are to be read.
    pub fn encodings(&self) -> Arc<Encodings> {
        self.encodings.clone()
    }

    /// Reads the guide of a transponder nobody watches, once. It ends with what it gives.
    pub fn read_beside(&self, serial: u64, channel: ChannelId, demux: Demux) -> io::Result<Task> {
        let (store, encodings, clock) = (self.store.clone(), self.encodings.clone(), self.clock.clone());
        let tell = self.tell.clone();
        Task::start("epg-scan", move |cancel| {
            let reader = Reader { sections: DemuxSections::new(demux), store, encodings, clock, cancel };
            if reader.once(channel) {
                tell(News::Scanned(serial));
            }
        })
    }

    /// Reads what the transponder of a channel sends, which is on now.
    pub fn follow(&mut self, channel: ChannelId, demux: Demux) -> io::Result<()> {
        self.leave();
        let (store, encodings, clock) = (self.store.clone(), self.encodings.clone(), self.clock.clone());
        let reader = move |cancel| Reader { sections: DemuxSections::new(demux), store, encodings, clock, cancel };
        let (present, tell) = (reader.clone(), self.tell.clone());
        let now_next = Task::start("epg-now", move |cancel| {
            present(cancel).present(channel, |notice| tell(News::Guide(notice)));
        })?;
        let (schedules, tell) = (reader, self.tell.clone());
        let schedules = Task::start("epg-list", move |cancel| {
            schedules(cancel).schedules(channel, |notice| tell(News::Guide(notice)));
        })?;
        self.watched.extend([now_next, schedules]);
        if !self.clock.is_right() && self.trust.trusts(Some(channel)) {
            let (clock, tell) = (self.clock.clone(), self.tell.clone());
            self.watched.push(Task::start("clock", move |cancel| match read_clock(demux, &cancel) {
                Ok(now) => {
                    if (now - nn_hal::now()).abs() > 1
                        && let Err(e) = nn_hal::set_clock(now)
                    {
                        eprintln!("[clock] {e}");
                        return;
                    }
                    clock.right.store(true, Ordering::Relaxed);
                    tell(News::Changed);
                }
                Err(nn_dvb::Error::Cancelled) => {}
                Err(e) => eprintln!("[clock] {e}"),
            })?);
        }
        Ok(())
    }

    /// Does what is due; to be called now and then.
    pub fn keep(&mut self, standby: bool) {
        let passed = self.clock.passed();
        if passed.saturating_sub(self.asked) < PERIOD {
            return;
        }
        self.asked = passed;
        let due = self.upkeep.due(passed, standby);
        if let (true, Some(now)) = (due.expire, self.clock.now()) {
            self.store.write().expire(now);
        }
        if due.forget {
            self.store.write().forget_sections();
        }
        if due.save {
            if self.options.saves_often {
                self.save_aside();
            }
            if let Some(dir) = self.options.reads_often.clone()
                && let Err(e) = self.load(dir)
            {
                eprintln!("[guide] {e}");
            }
        }
        if due.xmltv {
            self.read_guides();
        }
    }

    /// The work to do for it, also for another thread.
    pub fn last_save(&mut self) -> impl FnOnce() + Send + 'static {
        let (before, dir, store) = (self.saving.take(), self.save.clone(), self.store.clone());
        move || {
            drop(before);
            if let Some(dir) = dir {
                write(&dir, &store);
            }
        }
    }

    /// The same beside everything else, unless it was done a short while ago.
    pub fn save_aside(&mut self) {
        let now = self.clock.passed();
        let Some(dir) = self.save.clone().filter(|_| self.saved.is_none_or(|at| now - at >= SAVE_AGAIN)) else {
            return;
        };
        self.saved = Some(now);
        let store = self.store.clone();
        let task = Task::start("epg-save", move |_| {
            write(&dir, &store);
            nn_hal::trim_memory("guide saved");
        });
        self.saving = task.inspect_err(|e| eprintln!("[guide] {e}")).ok();
    }
}

/// The names of the channels in the guides, in the order of the lists.
fn names(lists: &Lists, maps: &Maps) -> Names {
    let channels = [false, true].into_iter().flat_map(|radio| channels_of(lists, radio));
    Names::new(channels.filter_map(|id| {
        let of_web = lists.web.get(&id).map(|web| &web.guide_name).filter(|name| !name.is_empty());
        let name = maps.names.get(&id).or(of_web)?;
        Some((name.clone(), maps.channels.get(&id).copied().unwrap_or(id)))
    }))
}

/// When to load again what the network did not give.
const AGAIN: [u64; 2] = [10, 50];

/// A reading of the guides in the XMLTV format.
struct Import {
    guides: Vec<String>,
    names: Arc<Names>,
    store: Shared,
    clock: Arc<BoxClock>,
    kept: Arc<Mutex<HashSet<String>>>,
    tell: Tell,
}

impl Import {
    fn run(&self, cancel: &Cancel) {
        // what is over is told by the clock
        while !self.clock.is_right() {
            if !cancel.sleep(Duration::from_secs(1)) {
                return;
            }
        }
        let cache = Cache::open(Path::new(KEPT));
        let is_remote = |guide: &&String| guide.contains("://");
        for guide in self.guides.iter().filter(|guide| !is_remote(guide)) {
            self.read(guide, Path::new(guide), cancel);
        }
        let mut missing: Vec<&String> = self.guides.iter().filter(is_remote).collect();
        // there at once, also without a network
        for guide in &missing {
            let kept = cache.as_ref().map(|cache| cache.path(guide)).filter(|path| path.exists());
            if let Some(path) = kept.filter(|_| lock(&self.kept).insert((*guide).clone())) {
                self.read(guide, &path, cancel);
            }
        }
        for wait in AGAIN.map(Some).into_iter().chain([None]) {
            missing.retain(|guide| !cancel.is_cancelled() && !self.load(guide, cache.as_ref(), cancel));
            let Some(wait) = wait.filter(|_| !missing.is_empty()) else { return };
            if !cancel.sleep(Duration::from_secs(wait)) {
                return;
            }
        }
    }

    fn read(&self, guide: &str, path: &Path, cancel: &Cancel) {
        let begun = Instant::now();
        let read = xmltv::import(path, &self.names, &self.store, nn_hal::now(), cancel);
        match read {
            Ok(count) => println!("[guide] {count} programmes from {guide} in {} ms", begun.elapsed().as_millis()),
            Err(e) if !cancel.is_cancelled() => eprintln!("[guide] {guide}: {e}"),
            Err(_) => return,
        }
        (self.tell)(News::Changed);
    }

    /// False if it has to be tried again.
    fn load(&self, guide: &str, cache: Option<&Cache>, cancel: &Cancel) -> bool {
        let file = std::env::temp_dir().join(format!("neutrino-guide-{}", std::process::id()));
        let loaded = download(guide, &file, cancel);
        if cancel.is_cancelled() {
            // nobody wants it any more
        } else if let Err(e) = &loaded {
            eprintln!("[guide] {guide}: {e}");
        } else {
            let is_new = cache.is_none_or(|cache| {
                cache.update(guide, &file).inspect_err(|e| eprintln!("[guide] {guide}: {e}")).unwrap_or(false)
            });
            // without a kept one it was not read yet
            if lock(&self.kept).insert(guide.to_owned()) || is_new {
                self.read(guide, &file, cancel);
            }
        }
        let _ = std::fs::remove_file(&file);
        loaded.is_ok()
    }
}

fn lock(kept: &Mutex<HashSet<String>>) -> std::sync::MutexGuard<'_, HashSet<String>> {
    kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Into a file; ends early if it is cancelled.
fn download(address: &str, file: &Path, cancel: &Cancel) -> io::Result<()> {
    let mut child = curl(address, 600, "256M").arg("-o").arg(file).spawn()?;
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() { Ok(()) } else { Err(io::Error::other(status.to_string())) };
        }
        if !cancel.sleep(Duration::from_millis(200)) {
            child.kill()?;
            child.wait()?;
            return Err(io::ErrorKind::Interrupted.into());
        }
    }
}

fn write(dir: &Path, store: &Shared) {
    if let Err(e) = saved::save(dir, store) {
        eprintln!("[guide] {}: {e}", dir.display());
    }
}

/// Waits for a clock table with a time one can go by.
fn read_clock(demux: Demux, cancel: &Cancel) -> nn_dvb::Result<i64> {
    // 0x70 and 0x73
    let filter = nn_dvb::psi::Filter { mask: 0xfc, ..nn_dvb::psi::Filter::table(CLOCK_PID, 0x70) };
    let mut reader = SectionReader::with_filter(demux, &filter, None)?;
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let section = reader.next(end, cancel, "clock")?;
        if let Some(time::Clock { now, trusted: true }) = time::Clock::parse(section) {
            return Ok(now);
        }
    }
}
