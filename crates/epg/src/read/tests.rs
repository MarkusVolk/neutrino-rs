use super::*;
use crate::eit::tests::{event, header, section, title};
use crate::{Filter as Channels, Languages, Limits, Store, shared};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

const NOW: i64 = 2_000_000_000;

/// Milliseconds that pass by waiting and by receiving. The test ends at the second number.
#[derive(Clone)]
struct Fake(Arc<AtomicU64>, u64);

impl Fake {
    fn pass(&self, time: Duration) -> bool {
        self.0.fetch_add(time.as_millis() as u64, Ordering::Relaxed);
        self.at() < self.1
    }

    fn at(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Clock for Fake {
    fn now(&self) -> Option<i64> {
        // it is set after three seconds
        (self.at() >= 3000).then(|| NOW + self.at() as i64 / 1000)
    }

    fn passed(&self) -> Duration {
        Duration::from_millis(self.at())
    }

    fn sleep(&self, time: Duration, _: &Cancel) -> bool {
        self.pass(time)
    }
}

/// Sends its sections in turn, one every 10 ms; from the time beside them on, in seconds.
struct Transponder {
    clock: Fake,
    sent: Vec<(u64, Vec<Vec<u8>>)>,
    filter: Option<Filter>,
    turn: usize,
    opened: Arc<std::sync::Mutex<Vec<(u64, u16, u8)>>>,
}

impl Sections for Transponder {
    fn open(&mut self, filter: &Filter) -> Result<()> {
        self.opened.lock().unwrap().push((self.clock.at() / 1000, filter.pid, filter.table));
        self.filter = Some(*filter);
        Ok(())
    }

    fn next(&mut self, wait: Duration, _: &Cancel) -> Result<Option<&[u8]>> {
        let filter = self.filter.as_ref().unwrap();
        let fits = |s: &&Vec<u8>| {
            filter.pid == PID
                && (s[0] ^ filter.table) & filter.mask == 0
                && filter.extension.is_none_or(|id| s[3..5] == id.to_be_bytes())
                && filter.not_version.is_none_or(|version| s[5] >> 1 & 0x1f != version)
        };
        let end = self.clock.passed() + wait;
        while self.clock.passed() < end {
            if !self.clock.pass(Duration::from_millis(10)) {
                return Err(Error::Cancelled);
            }
            let at = self.clock.at() / 1000;
            let Some((_, sent)) = self.sent.iter().rev().find(|(from, _)| *from <= at) else { continue };
            let fitting = sent.iter().filter(fits).count();
            if fitting > 0 {
                self.turn += 1;
                return Ok(sent.iter().filter(fits).nth(self.turn % fitting).map(Vec::as_slice));
            }
        }
        Ok(None)
    }
}

struct Run {
    store: Shared,
    notices: Vec<(u64, Notice)>,
    opened: Vec<(u64, u16, u8)>,
}

fn run(sent: Vec<(u64, Vec<Vec<u8>>)>, seconds: u64, filter: Channels, present: bool) -> Run {
    let clock = Fake(Arc::default(), seconds * 1000);
    let store = shared(Store::new(Limits::default(), filter));
    let opened = Arc::default();
    let reader = Reader {
        sections: Transponder { clock: clock.clone(), sent, filter: None, turn: 0, opened: Arc::clone(&opened) },
        store: store.clone(),
        encodings: Arc::default(),
        clock: Arc::new(clock.clone()),
        cancel: Cancel::new().unwrap(),
    };
    let notices = RefCell::new(Vec::new());
    let notify = |notice| notices.borrow_mut().push((clock.at() / 1000, notice));
    if present {
        reader.present(channel(1), notify)
    } else {
        reader.schedules(channel(1), notify)
    }
    let opened = opened.lock().unwrap().clone();
    Run { store, notices: notices.into_inner(), opened }
}

fn channel(service: u16) -> ChannelId {
    header(0x50, service).channel()
}

/// One programme of an hour, `hour` hours from now.
fn sent(header: Header, id: u16, hour: i64, running: u8) -> Vec<u8> {
    section(header, &[event(id, NOW + hour * 3600, 3600, running, &title("t"))])
}

/// Three segments with one, two and one sections.
fn schedule(table: u8, service: u16) -> Vec<Vec<u8>> {
    [(0, 0), (8, 9), (9, 9), (16, 16)]
        .map(|(number, segment_last)| {
            let header = Header { section: number, last_section: 16, segment_last, ..header(table, service) };
            sent(header, number.into(), number.into(), 0)
        })
        .into()
}

#[test]
fn schedules_in_their_order() {
    let all = [schedule(0x50, 1), schedule(0x50, 2), schedule(0x51, 1), schedule(0x60, 9), schedule(0x61, 8)].concat();
    let run = run(vec![(0, all)], 3600, Channels::default(), false);
    let opened: Vec<_> = run.opened.iter().map(|&(_, pid, table)| (pid, table)).collect();
    assert_eq!(opened, [(0x12, 0x50), (0x12, 0x4f), (0x12, 0x60), (0x12, 0x61), (3842, 0x60)]);
    // the clock was waited for, and only the missing tables take the time of the first section
    assert!(run.opened[0].0 == 3 && run.opened[4].0 <= 6, "{:?}", run.opened);
    assert_eq!(run.notices, [(run.opened[4].0 + 2, Notice::Complete(channel(1)))]);
    assert_eq!(run.store.read().len(), 4 * 4);
}

#[test]
fn schedules_again_after_an_hour() {
    let first = schedule(0x50, 1);
    let mut second = first.clone();
    let changed = Header { section: 9, last_section: 16, segment_last: 9, version: 7, ..header(0x50, 1) };
    second[2] = sent(changed, 77, 12, 0);
    let run = run(vec![(0, first), (1000, second)], 2 * 3600, Channels::default(), false);
    assert_eq!(run.notices.len(), 2);
    let ids: Vec<_> = run.store.read().events(channel(1)).map(|event| event.id).collect();
    assert_eq!(ids, [0, 8, 9, 77, 16]);
}

#[test]
fn a_table_with_a_missing_section_ends_too() {
    // the first repeated section comes again
    let mut some = schedule(0x50, 1);
    some.remove(1);
    let run = run(vec![(0, some)], 1000, Channels::default(), false);
    assert!(run.opened[1].0 < 5 && run.store.read().len() == 3);
}

#[test]
fn completeness_of_a_table() {
    let mut progress = Progress::default();
    let mut add = |service| {
        let one = Header { section: 0, last_section: 0, segment_last: 0, ..header(0x50, service) };
        progress.add(&one, false)
    };
    // the first ten may be all there is, or not
    assert!((1..=10).all(|service| !add(service)) && add(11));
}

#[test]
fn ignored_channels_are_not_read() {
    let path = crate::saved::tests::dir("read-ignored").join("epgfilter.xml");
    let text = "<filter><filter serviceID=\"1\" blacklist=\"1\"/></filter>";
    std::fs::write(&path, text).unwrap();
    let filter = Channels::load(&path);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    let schedules = run(vec![(0, schedule(0x50, 1))], 100, filter.clone(), false);
    assert_eq!((schedules.opened.len(), schedules.notices.len()), (0, 1));
    assert!(run(vec![(0, schedule(0x4e, 1))], 100, filter, true).opened.is_empty());
}

/// Current and next of a service.
fn present(service: u16, version: u8, first: i64) -> Vec<Vec<u8>> {
    let head = Header { version, last_section: 1, segment_last: 1, ..header(0x4e, service) };
    let id = first as u16 + 1;
    vec![sent(head, id, first, 4), sent(Header { section: 1, ..head }, id + 1, first + 1, 1)]
}

#[test]
fn current_and_next_follow_the_versions() {
    let before = [present(1, 3, 0), present(2, 1, 0)].concat();
    let after = [present(1, 4, 1), present(2, 1, 0)].concat();
    let run = run(vec![(0, before), (500, after)], 1000, Channels::default(), true);
    let both = |at| [(at, Notice::NowNext(channel(1))); 2];
    let times: Vec<_> = run.notices.iter().map(|(at, notice)| (*at, *notice)).collect();
    assert_eq!(times[..2], both(3));
    assert!(times[2..].len() >= 2 && times[2..].iter().all(|n| n.0 == 500), "{times:?}");
    let store = run.store.read();
    // by the clock it would still be the first one
    let info = store.now_next(channel(1), NOW + 1000, &Languages::default());
    assert_eq!((info.current.unwrap().id.event(), info.next.unwrap().id.event()), (2, 3));
    // the other channels come along
    assert_eq!(store.events(channel(2)).count(), 2);
}

#[test]
fn channels_without_a_guide() {
    let silent = run(Vec::new(), 100, Channels::default(), true);
    assert_eq!(silent.notices, [(8, Notice::NoGuide(channel(1)))]);
    let others = run(vec![(0, present(2, 1, 0))], 100, Channels::default(), true);
    assert_eq!(others.notices, [(13, Notice::NoGuide(channel(1)))]);
    assert_eq!(others.store.read().len(), 2);
}

#[test]
fn tasks_end_with_their_owner() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let task = Task::start("test", move |cancel| sender.send(cancel.sleep(Duration::from_secs(60))).unwrap()).unwrap();
    assert!(!task.is_finished());
    drop(task);
    assert_eq!(receiver.try_recv(), Ok(false));
}
