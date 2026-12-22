use super::*;
use crate::eit::tests::header;
use crate::{Mode, Rating, Text};

const NOW: i64 = 2_000_000_000;
const HOUR: i64 = 3600;
const ONE: ChannelId = ChannelId(0xb458_0002_0001_0001);
const TWO: ChannelId = ChannelId(0x0002_0001_0002);

/// Starts `at` minutes from now and takes `minutes`.
fn event(id: u16, table: u8, at: i64, minutes: u32) -> Event {
    Event {
        id,
        table,
        start: NOW + at * 60,
        duration: minutes * 60,
        texts: vec![text("deu", "t", "")],
        ..Event::default()
    }
}

fn text(language: &str, title: &str, extended: &str) -> Text {
    Text { language: language.into(), title: title.into(), text: String::new(), extended: extended.into() }
}

fn put(store: &mut Store, channel: ChannelId, events: &[Event]) -> Added {
    let table = events[0].table;
    let version = events[0].version;
    let header = Header { version, ..header(table, channel.service_id()) };
    store.add(&Eit { header, events: events.to_vec() }, NOW)
}

fn store() -> Store {
    Store::default()
}

/// Id and table of what is stored.
fn ids(store: &Store) -> Vec<(u16, u8)> {
    store.events(ONE).map(|event| (event.id, event.table)).collect()
}

#[test]
fn limits_of_the_settings() {
    let limits = Limits { ahead: 7 * 86400, extended: Some(168 * HOUR), old: HOUR, events: Some(60000) };
    assert_eq!(Limits::default(), limits);
    assert_eq!(Limits::new(1, 0, 0, 0), Limits { ahead: 86400, extended: None, old: 0, events: None });
}

#[test]
fn only_the_time_wanted_is_kept() {
    let mut store = Store::new(Limits::new(1, 2, 1, 0), Filter::default());
    let day = 24 * 60;
    let mut blink = event(5, 0x50, 30, 0);
    blink.duration = 1;
    let events =
        [event(1, 0x50, -120, 60), event(2, 0x50, -119, 60), event(3, 0x50, day - 1, 9), event(4, 0x50, day, 9), blink];
    assert_eq!(put(&mut store, ONE, &events).events, 2);
    assert_eq!(ids(&store), [(2, 0x50), (3, 0x50)]);
    // from a file it may be later
    assert!(store.add_event(ONE, &event(6, 0xd0, 2 * day, 9), NOW));
}

#[test]
fn long_texts_only_for_the_near_future() {
    let mut store = Store::new(Limits::new(7, 2, 1, 0), Filter::default());
    let long = |id, at| Event { texts: vec![text("deu", "t", "long")], ..event(id, 0x50, at, 60) };
    put(&mut store, ONE, &[long(1, 120), long(2, 181)]);
    let texts: Vec<_> = store.events(ONE).map(|e| (e.texts[0].title.clone(), e.texts[0].extended.clone())).collect();
    assert_eq!(texts, [("t".into(), "long".into()), ("t".into(), String::new())]);
    store.set_limits(Limits::new(7, 0, 1, 0));
    put(&mut store, ONE, &[long(2, 181)]);
    assert_eq!(store.events(ONE).nth(1).unwrap().texts[0].extended, "long");
}

#[test]
fn the_same_event_again() {
    let mut store = store();
    put(&mut store, ONE, &[event(1, 0x50, 60, 60)]);
    // a higher table is ignored, the same and a lower one replace
    assert_eq!(put(&mut store, ONE, &[event(1, 0x60, 60, 60)]).events, 0);
    let rated = Event { ratings: vec![Rating { country: "DEU".into(), rating: 9 }], ..event(1, 0x50, 60, 60) };
    put(&mut store, ONE, &[rated]);
    assert_eq!(store.event(EventId::new(ONE, 1)).unwrap().age(), 12);
    put(&mut store, ONE, &[event(1, 0x4e, 60, 60)]);
    assert_eq!(ids(&store), [(1, 0x4e)]);
    // moved to another time
    assert_eq!(put(&mut store, ONE, &[event(1, 0x60, 300, 60)]).events, 0);
    put(&mut store, ONE, &[event(1, 0x4e, 300, 60)]);
    assert_eq!((ids(&store), store.len()), (vec![(1, 0x4e)], 1));
    assert_eq!(store.events(ONE).next().unwrap().start, NOW + 300 * 60);
}

#[test]
fn overlapping_events() {
    let fill = |events: &[Event]| {
        let mut store = store();
        events.iter().for_each(|event| {
            put(&mut store, ONE, std::slice::from_ref(event));
        });
        assert_eq!(store.count, store.events(ONE).count());
        ids(&store)
    };
    let schedule = [event(1, 0x50, 0, 60), event(2, 0x50, 60, 60), event(3, 0x50, 120, 60)];
    let with = |new: Event| fill(&[&schedule[..], &[new]].concat());
    // the better source and the newer one of equal sources remove all they overlap
    assert_eq!(with(event(9, 0x4e, 30, 60)), [(9, 0x4e), (3, 0x50)]);
    assert_eq!(with(event(9, 0x50, 90, 31)), [(1, 0x50), (9, 0x50)]);
    // touching is no overlap
    assert_eq!(with(event(9, 0x50, 180, 60)).len(), 4);
    // the worse one is left out within a better one, and kept beside one that starts later
    assert_eq!(with(event(9, 0x60, 30, 10)).len(), 3);
    assert_eq!(fill(&[event(2, 0x50, 60, 60), event(9, 0x60, 0, 70)]), [(9, 0x60), (2, 0x50)]);
}

#[test]
fn received_goes_before_saved() {
    let mut store = store();
    store.add_event(ONE, &event(1, 0xce, 0, 60), NOW);
    store.add_event(ONE, &event(2, 0xd0, 60, 60), NOW);
    put(&mut store, ONE, &[event(1, 0x6f, 0, 60), event(3, 0x6f, 70, 10)]);
    assert_eq!(ids(&store), [(1, 0x6f), (3, 0x6f)]);
    assert!(!store.add_event(ONE, &event(3, 0xce, 70, 10), NOW));
}

#[test]
fn present_of_another_transponder_gives_way() {
    let mut store = store();
    store.add_event(ONE, &event(1, 0xd0, 60, 60), NOW);
    let day = event(2, 0x4f, 0, 24 * 60);
    assert_eq!(put(&mut store, ONE, std::slice::from_ref(&day)).events, 0);
    let mut empty = Store::default();
    put(&mut empty, ONE, &[day]);
    put(&mut empty, ONE, &[event(3, 0x60, 60, 60)]);
    assert_eq!(ids(&empty), [(3, 0x60)]);
}

#[test]
fn inserts_with_the_same_start() {
    let mut store = store();
    put(&mut store, ONE, &[event(1, 0x4e, 0, 60), event(2, 0x4e, 0, 5)]);
    assert_eq!(ids(&store), [(1, 0x4e), (2, 0x4e)]);
    // not in the schedule
    put(&mut store, TWO, &[event(1, 0x50, 0, 60), event(2, 0x50, 0, 5)]);
    assert_eq!(store.events(TWO).count(), 1);
}

#[test]
fn number_of_events() {
    let mut store = Store::new(Limits::new(7, 0, 1, 3), Filter::default());
    store.set_live(Some(ONE));
    put(&mut store, ONE, &[event(1, 0x50, 900, 60)]);
    put(&mut store, TWO, &[event(1, 0x50, -90, 60), event(2, 0x50, 600, 60)]);
    // the oldest goes once it is over for long enough
    store.add_event(TWO, &event(3, 0x50, 0, 60), NOW + HOUR);
    let list = |store: &Store| store.events(TWO).map(|event| event.id).collect::<Vec<_>>();
    assert_eq!(list(&store), [3, 2]);
    // else the one farthest ahead, but not that of the watched channel
    put(&mut store, TWO, &[event(4, 0x50, 120, 60)]);
    assert_eq!((list(&store), store.len()), (vec![3, 4], 3));
    // one that is farther ahead than all is not taken, unless it is watched
    assert_eq!(put(&mut store, TWO, &[event(5, 0x50, 1200, 60)]).events, 0);
    assert_eq!(put(&mut store, ONE, &[event(5, 0x50, 1200, 60)]).events, 1);
    assert_eq!((list(&store), store.len()), (vec![3], 3));
    // a lower limit counts from the next one on
    store.set_limits(Limits::new(7, 0, 1, 1));
    assert_eq!(put(&mut store, ONE, &[event(6, 0x50, 0, 60)]).events, 1);
    assert!(list(&store).is_empty() && store.len() == 3);
}

#[test]
fn expired_events() {
    let mut store = store();
    put(&mut store, ONE, &[event(1, 0x50, -59, 30), event(2, 0x50, 0, 30)]);
    put(&mut store, TWO, &[event(1, 0x50, 0, 10)]);
    assert_eq!((store.expire(NOW + 31 * 60), store.len()), (0, 3));
    assert_eq!((store.expire(NOW + 71 * 60), store.len()), (2, 1));
    assert_eq!(store.channels(), [ChannelId(ONE.without_place())]);
}

#[test]
fn seen_sections() {
    let mut store = store();
    let head = Header { version: 3, ..header(0x50, 1) };
    assert!(!store.knows(&head));
    store.add(&Eit { header: head, events: Vec::new() }, NOW);
    assert!(store.knows(&head) && !store.knows(&Header { version: 4, ..head }));
    assert!(!store.knows(&Header { section: 1, ..head }) && !store.knows(&Header { table: 0x51, ..head }));
    // current/next is read anew after each change of the channel
    let present = header(0x4e, 1);
    store.add(&Eit { header: present, events: Vec::new() }, NOW);
    assert!(!store.knows(&present));
    store.forget_sections();
    assert!(!store.knows(&head));
}

#[test]
fn filtered_channels() {
    let mut store = Store::new(Limits::default(), Filter::default().with_favourites([ONE]));
    put(&mut store, TWO, &[event(1, 0x60, 0, 60)]);
    put(&mut store, TWO, &[event(2, 0x4f, 60, 60)]);
    put(&mut store, ONE, &[event(1, 0x60, 0, 60)]);
    assert_eq!(store.len(), 2);
}

fn titles(info: &NowNext) -> (Option<u16>, Option<u16>) {
    (info.current.as_ref().map(|e| e.id.event()), info.next.as_ref().map(|e| e.id.event()))
}

fn at(store: &Store, channel: ChannelId, minutes: i64) -> (Option<u16>, Option<u16>) {
    titles(&store.now_next(channel, NOW + minutes * 60, &Languages::default()))
}

#[test]
fn now_and_next_by_the_clock() {
    let mut store = store();
    put(&mut store, ONE, &[event(1, 0x50, 0, 60), event(2, 0x50, 60, 60), event(3, 0x50, 180, 60)]);
    // whatever the upper bits of the id are
    assert_eq!(at(&store, ChannelId(ONE.without_place()), 0), (Some(1), Some(2)));
    assert_eq!((at(&store, ONE, 59), at(&store, ONE, 60)), ((Some(1), Some(2)), (Some(2), Some(3))));
    assert_eq!((at(&store, ONE, 130), at(&store, ONE, 190)), ((None, Some(3)), (Some(3), None)));
    let late = store.now_next(ONE, NOW + 300 * 60, &Languages::default());
    assert!(late.any && titles(&late) == (None, None));
    assert_eq!(store.now_next(TWO, NOW, &Languages::default()), NowNext::default());
    assert_eq!(store.current(ONE, NOW).unwrap().id, 1);
}

fn running(id: u16, at: i64, status: u8) -> Event {
    Event { running: status, ..event(id, 0x4e, at, 60) }
}

#[test]
fn the_watched_channel_says_what_is_on() {
    let mut store = store();
    store.set_live(Some(ONE));
    put(&mut store, ONE, &[event(1, 0x50, -60, 60), event(2, 0x50, 0, 60)]);
    assert!(put(&mut store, ONE, &[running(1, -60, 4)]).live && !store.live_complete());
    assert!(put(&mut store, ONE, &[running(2, 0, 1)]).live && store.live_complete());
    // overrun: the clock would say 2
    assert_eq!(at(&store, ONE, 10), (Some(1), Some(2)));
    assert!(!put(&mut store, ONE, &[running(3, 90, 1)]).live);
    assert!(!put(&mut store, TWO, &[running(1, 0, 4)]).live);
    // the next one begins: the table is read again, until then the old stays
    store.restart_live();
    assert_eq!(at(&store, ONE, 10), (Some(1), Some(2)));
    put(&mut store, ONE, &[running(2, 0, 4)]);
    assert!(!store.live_complete());
    put(&mut store, ONE, &[running(3, 90, 1)]);
    assert_eq!(at(&store, ONE, 10), (Some(2), Some(3)));
    // a programme put in before the next one
    store.restart_live();
    put(&mut store, ONE, &[running(2, 0, 4)]);
    put(&mut store, ONE, &[running(4, 60, 1)]);
    assert_eq!(at(&store, ONE, 10), (Some(2), Some(4)));
    // while nobody reads, the clock decides
    assert_eq!(store.current(ONE, NOW + 61 * 60).unwrap().id, 2);
    store.pause_live();
    assert_ne!(store.current(ONE, NOW + 61 * 60).map(|event| event.id), Some(2));
    store.set_live(None);
    assert_eq!(at(&store, ONE, 10).0, Some(2));
}

#[test]
fn channels_without_a_running_status() {
    for order in [[1, 2], [2, 1]] {
        let mut store = store();
        store.set_live(Some(ONE));
        for id in order {
            put(&mut store, ONE, &[running(id, i64::from(id) * 60 - 60, 0)]);
        }
        assert_eq!(at(&store, ONE, 10), (Some(1), Some(2)), "{order:?}");
    }
    let mut store = store();
    store.set_live(Some(ONE));
    put(&mut store, ONE, &[running(1, 0, 0)]);
    assert_eq!(at(&store, ONE, 10), (Some(1), None));
}

#[test]
fn details_and_lists() {
    let mut store = store();
    let texts = vec![text("deu", "Titel", &"ä".repeat(100)), text("eng", "Title", "long")];
    let link = Link { kind: Link::OPTION, stream: 1, network: 1, service: 9, name: "Other".into() };
    put(&mut store, ONE, &[Event { texts, links: vec![link.clone()], ..event(1, 0x50, 0, 60) }]);
    let english = Languages { mode: Mode::FirstAll, wanted: vec!["eng".into()] };
    let german = Languages { mode: Mode::FirstAll, wanted: vec!["deu".into()] };
    let entry = store.list(ONE, &english).remove(0);
    assert_eq!((entry.title.as_str(), entry.text.as_str(), entry.channel), ("Title", "long", ONE));
    assert_eq!(store.list(ONE, &german)[0].text, "ä".repeat(60));
    assert!(store.now_next(ONE, NOW, &german).options);
    let event = store.event(entry.id).unwrap();
    assert_eq!((event.links, event.texts[1].extended.as_str()), (vec![link], "long"));
    assert_eq!(store.event(EventId::new(TWO, 1)), None);
}

#[test]
fn searches() {
    let mut store = store();
    let make = |id, at, title: &str, long: &str, content| Event {
        texts: vec![Text { text: "Kurz".into(), ..text("deu", title, long) }],
        content,
        ratings: vec![Rating { country: "DEU".into(), rating: id as u8 }],
        ..event(id, 0x50, at, 60)
    };
    put(&mut store, ONE, &[make(1, 60, "Über den Wolken", "x", 0x14), make(9, 200, "Nachrichten", "Wolken", 0x21)]);
    put(&mut store, TWO, &[make(2, 0, "Die Wolke", "x", 0), make(3, 90, "Anderes", "y", 0x10)]);
    let languages = Languages::default();
    let find = |search: &Search, channels: Option<&[ChannelId]>| {
        store.search(search, channels, &languages).iter().map(|e| e.id.event()).collect::<Vec<_>>()
    };
    assert_eq!(find(&Search::new("WOLKE", Field::Title), None), [2, 1]);
    assert_eq!(find(&Search::new("über", Field::Title), None), [1]);
    assert_eq!(find(&Search::new("wolke", Field::All), Some(&[ONE])), [1, 9]);
    assert_eq!(find(&Search::new("wolke", Field::Extended), None), [9]);
    assert_eq!(find(&Search::new("kurz", Field::Text), None).len(), 4);
    let genre = |genre| Search { genre: Some(genre), ..Search::new("", Field::Title) };
    assert_eq!((find(&genre(0x1f), None), find(&genre(0x13), None)), (vec![1, 3], vec![3]));
    assert_eq!(find(&Search { ages: 6..=11, ..Search::new("", Field::All) }, None), [3]);
}

/// Two weeks for 400 channels have to fit into a box with 1 GB.
#[test]
fn memory() {
    let mut store = Store::new(Limits::new(14, 0, 1, 0), Filter::default());
    let long = "A sentence of a description. ".repeat(12);
    for channel in 0..40 {
        for id in 0..500u16 {
            let texts = vec![Text { text: "A short text".into(), ..text("deu", "A title", &long) }];
            let event = Event { texts, ..event(id, 0x50, i64::from(id) * 40, 40) };
            store.add_event(ChannelId(channel), &event, NOW);
        }
    }
    assert_eq!(store.len(), 20_000);
    let bytes = store.memory() / store.len();
    assert!(bytes < 460, "{bytes} bytes for an event with a text of 348");
}
