use super::*;
use crate::testworld::{FakeWorld, programme};

const DAY: i64 = 86_400;
const CHANNEL: ChannelId = ChannelId(7);

fn broadcast(day: i64, title: &str, info1: &str, info2: &str) -> Programme {
    let start = day * DAY;
    Programme { info1: info1.into(), info2: info2.into(), ..programme(day as u64, start, start + 3600, title) }
}

struct Box {
    world: FakeWorld,
    timers: Timers,
    rules: SeriesRules,
    recorded: Vec<Recorded>,
    /// How often the recordings were read.
    read: usize,
}

impl Box {
    fn new(guide: Vec<Programme>) -> Self {
        let world = FakeWorld { guide, ..FakeWorld::default() };
        let mut timers = Timers::new(None);
        timers.tick(Some(1), &world);
        let mut rules = SeriesRules::default();
        rules.add("A series", CHANNEL, 1).unwrap();
        Self { world, timers, rules, recorded: Vec::new(), read: 0 }
    }

    fn look(&mut self) -> usize {
        let mut looked = self.rules.look(2, &mut self.timers, &self.world, None);
        assert_eq!(looked.added, 0);
        if looked.asks {
            self.read += 1;
            looked = self.rules.look(2, &mut self.timers, &self.world, Some(&self.recorded));
        }
        looked.added
    }

    fn days(&self) -> Vec<i64> {
        self.timers.list().iter().map(|t| t.target().unwrap().epg_start / DAY).collect()
    }
}

/// SER-01
#[test]
fn names() {
    for (title, name, number) in [
        (" A series (199) ", "A series", "199"),
        ("A series (3/6)", "A series", "3/6"),
        ("A series - Folge 12", "A series", "12"),
        ("A series \u{2013} folge 12 (3)", "A series", "123"),
        ("A series: Folge 1", "A series", "1"),
        ("A series 2", "A series 2", ""),
        ("A series (new)", "A series (new)", ""),
        ("A series ()", "A series ()", ""),
        ("(12)", "(12)", ""),
        ("Folge 12", "Folge 12", ""),
        ("2012", "2012", ""),
        ("\u{e4}\u{f6}\u{fc} 1", "\u{e4}\u{f6}\u{fc} 1", ""),
        ("Show (S04/E03)", "Show", "04/03"),
        ("Show (SE)", "Show (SE)", ""),
        ("", "", ""),
    ] {
        assert_eq!((series_name(title), number_in(title).as_str()), (name, number), "{title:?}");
    }
}

/// SER-01
#[test]
fn rules() {
    let mut rules = SeriesRules::default();
    let id = rules.add("A series (3)", CHANNEL, 0x10).unwrap();
    assert_eq!((id.as_str(), rules.list()[0].title.as_str()), ("1000", "A series"));
    assert_eq!(rules.add("a SERIES (4)", CHANNEL, 0x10), Err(NoRule::Exists(id.clone())));
    assert_eq!(rules.add("A series", ChannelId(8), 0x10), Ok("1001".into()));
    assert_eq!(rules.add("  ", CHANNEL, 1), Err(NoRule::Nothing));
    assert_eq!(rules.add("x", ChannelId(0), 1), Err(NoRule::Nothing));
    for n in 0..198 {
        rules.add(&format!("x{n}y"), CHANNEL, 1).unwrap();
    }
    assert_eq!(rules.add("one more", CHANNEL, 1), Err(NoRule::TooMany));
}

/// What is expected stands in tests/data/files/expected.md
#[test]
fn a_file_of_the_old_program() {
    let sample = include_bytes!("../../../../tests/data/files/series-timers.json");
    let rules = SeriesRules::parse(sample);
    let list: Vec<_> = rules.list().iter().map(|r| (r.id.as_str(), r.title.as_str(), r.created)).collect();
    assert_eq!(list, [("a1", "Example \u{c4}", 1_700_000_000), ("a4", "Minimal", 0)]);
    let first = &rules.list()[0];
    assert_eq!(
        (first.channel.0, &first.set, &first.fillers),
        (0xc004_0001_0001_0aaa, &vec![2_000_000_000], &vec!["Folge".into()])
    );

    // what cannot be used stays in the file
    let bytes = rules.to_bytes();
    let file: Value = serde_json::from_slice(&bytes).unwrap();
    let entries = file["rules"].as_array().unwrap();
    assert_eq!((entries.len(), &entries[1]["future"], &entries[4]), (5, &json!(true), &json!("text")));
    assert_eq!(entries[0]["channel_id"], json!("c004000100010aaa"));
    assert!(bytes.starts_with(b"{\n\t\"rules\": [\n\t\t{") && bytes.ends_with(b"}\n"));
    assert_eq!(SeriesRules::parse(&bytes).rules, SeriesRules::parse(&SeriesRules::parse(&bytes).to_bytes()).rules);
}

#[test]
fn a_broken_file_is_kept() {
    let dir = std::env::temp_dir().join(format!("nn-timer-series-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("series-timers.json");
    assert!(SeriesRules::load(&path).unwrap().list().is_empty());
    std::fs::write(&path, "{\"rules\": [").unwrap();
    let mut rules = SeriesRules::load(&path).unwrap();
    rules.save(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"{\"rules\": [");
    rules.add("x", CHANNEL, 1).unwrap();
    rules.save(&path).unwrap();
    assert_eq!(std::fs::read(dir.join("series-timers.json.broken")).unwrap(), b"{\"rules\": [");
    assert_eq!(SeriesRules::load(&path).unwrap().list().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// SER-02, SER-03
#[test]
fn when_to_look() {
    let mut b = Box::new(vec![broadcast(1, "A series", "one", "")]);
    assert_eq!(b.rules.next(), Some(1));
    b.look();
    assert_eq!(b.rules.next(), Some(3602));
    b.rules.kick(100, 120);
    b.rules.kick(150, 120);
    assert_eq!(b.rules.next(), Some(220));
    // the clock is not valid
    b.timers = Timers::new(None);
    assert_eq!((b.look(), b.timers.list().len()), (0, 0));
}

/// SER-04
#[test]
fn sets_timers_once() {
    let guide = vec![
        broadcast(3, "a series (3)", "", ""),
        broadcast(1, "A series (1)", "", ""),
        broadcast(2, "A series and more", "", ""),
        broadcast(0, "A series (0)", "", ""),
    ];
    let mut b = Box::new(guide);
    assert_eq!((b.look(), b.days(), b.rules.list()[0].timers), (2, vec![1, 3], 2));
    assert_eq!((b.look(), b.rules.list()[0].timers), (0, 2));
    // the user does not want this one
    b.timers.remove(1);
    assert_eq!((b.look(), b.days(), b.rules.list()[0].timers), (0, vec![3], 1));

    // one set by hand that covers more than half of it
    let mut b = Box::new(vec![broadcast(1, "A series (1)", "", "")]);
    let target = Target { channel: CHANNEL, margins: false, ..Target::default() };
    let new = NewTimer { stop: DAY + 1900, ..NewTimer::once(0, DAY, crate::Action::Record(target)) };
    b.timers.add(new, true, &b.world).unwrap();
    assert_eq!((b.look(), b.timers.list().len()), (0, 1));
    b.timers.set_stop(1, DAY + 1800);
    b.timers.look_up(&b.world);
    b.rules = SeriesRules::default();
    b.rules.add("A series", CHANNEL, 1).unwrap();
    // it knows its programme, so this one counts as well
    assert_eq!(b.look(), 0);
}

#[test]
fn what_is_over() {
    let guide = vec![
        broadcast(1, "A series (1)", "", ""),
        broadcast(2, "A series (2)", "", ""),
        broadcast(3, "A series (3)", "", ""),
        broadcast(4, "A series (4)", "", ""),
        broadcast(8, "A series (4)", "", ""),
        broadcast(9, "A series (5)", "", ""),
    ];
    let mut b = Box::new(guide);
    let now = 6 * DAY;
    b.timers.tick(Some(now), &b.world);
    b.rules = SeriesRules::default();
    b.rules.add("A series", CHANNEL, now).unwrap();
    let look = |b: &mut Box, now| {
        let recorded = [Recorded { title: "A series (3)".into(), ..Recorded::default() }];
        b.rules.look(now, &mut b.timers, &b.world, Some(&recorded));
        b.rules.missed().map(|(_, start)| start / DAY).collect::<Vec<_>>()
    };
    // but for the one that is there and the one that comes again
    assert_eq!((look(&mut b, now), b.days()), (vec![1, 2], vec![8, 9]));
    // the recordings are not read again for it
    assert!(!b.rules.look(now, &mut b.timers, &b.world, None).asks);
    b.rules.is_settled(CHANNEL, 2 * DAY);
    b.rules = SeriesRules::parse(&b.rules.to_bytes());
    assert_eq!(look(&mut b, now), vec![1]);
    b.rules.is_settled(CHANNEL, DAY);
    // the viewer has deleted this timer, and that is still so when its time is over
    b.timers.remove(b.timers.list().iter().find(|t| t.target().unwrap().epg_start == 9 * DAY).unwrap().id);
    assert!(look(&mut b, 10 * DAY).is_empty());
}

/// SER-05, SER-06, SER-10
#[test]
fn no_episode_twice() {
    let recorded =
        |title: &str, info1: &str| Recorded { title: title.into(), info1: info1.into(), ..Recorded::default() };
    let guide = vec![
        broadcast(1, "A series", "one", "x"),
        broadcast(2, "A series", "two", "x"),
        broadcast(3, "A series", " one", "y"),
        broadcast(4, "A series", "three", "x"),
    ];
    let mut b = Box::new(guide);
    b.recorded = vec![recorded("A series", "two"), recorded("Another", "three")];
    assert_eq!((b.look(), b.days(), b.read), (2, vec![1, 4], 1));
    // nothing new but the one that is recorded, so the files are read for it; without it they are not
    b.world.guide.remove(1);
    assert_eq!((b.look(), b.read), (0, 1));
}

/// SER-06
#[test]
fn what_is_a_repeat() {
    let repeats = |a: [&str; 3], b: [&str; 3], distinct| {
        Episode::new(a[0], a[1], a[2]).repeats(&Episode::new(b[0], b[1], b[2]), distinct, &[])
    };
    assert!(repeats(["S (1)", "a", "b"], ["S (1)", "c", "d"], true));
    assert!(!repeats(["S (1)", "a", "b"], ["S (2)", "a", "b"], true));
    assert!(repeats(["S", "a", "b"], ["S (2)", "a", "c"], true));
    assert!(!repeats(["S", "a", "b"], ["S", "a", "c"], false));
    assert!(repeats(["S", "a", "b"], ["S", "a", "b"], false));
    assert!(repeats(["S", "", "b"], ["S", "", "b"], true));
    assert!(!repeats(["S", "a", ""], ["S", "a", ""], false));
    assert!(!repeats(["S", "", ""], ["S", "", ""], true));
}

/// SER-07
#[test]
fn fillers() {
    let same = |day| broadcast(day, "A series", "every time", "nothing to say");
    // two of them are one episode, and three are not
    let mut b = Box::new(vec![same(1), same(2)]);
    assert_eq!((b.look(), b.rules.list()[0].fillers.len()), (1, 0));
    b.world.guide.push(same(3));
    assert_eq!((b.look(), b.days()), (2, vec![1, 2, 3]));
    let hash = Episode::new("", "every time", "nothing to say").mark();
    assert_eq!((hash.len(), &b.rules.list()[0].fillers), (16, &vec![hash]));
    // remembered when only two are left
    b.world.guide = vec![same(4), same(5)];
    assert_eq!(b.look(), 2);
    let mut rule = b.rules.rules.remove(0);
    for n in 0..60 {
        let episodes: Vec<_> = (0..3).map(|_| Episode::new("", "", &format!("{n}"))).collect();
        rule.learn_fillers(&episodes);
    }
    assert_eq!(rule.fillers.len(), 50);
    // the hash of the old program for the empty text, FNV-1a of a line break
    assert_eq!(Episode::new("", "", "").mark(), "af63c74c8601c8dd");
}

/// SER-08
#[test]
fn no_tuner_free() {
    let mut b = Box::new(vec![broadcast(1, "A series", "", "")]);
    let other = Target { channel: ChannelId(9), ..Target::default() };
    let new = NewTimer { stop: DAY + 3000, ..NewTimer::once(0, DAY + 100, crate::Action::Record(other)) };
    let id = b.timers.add(new, true, &b.world).unwrap();
    assert_eq!((b.look(), b.rules.list()[0].conflicts), (0, 1));
    b.timers.remove(id);
    assert_eq!((b.look(), b.rules.list()[0].conflicts), (1, 0));
}

/// SER-09
#[test]
fn removing_a_rule() {
    let guide: Vec<_> = (1..=4).map(|day| broadcast(day, &format!("A series ({day})"), "", "")).collect();
    let mut b = Box::new(guide);
    let by_hand = NewTimer::recording(CHANNEL, &b.world.guide[3], 1);
    b.timers.add(by_hand, true, &b.world).unwrap();
    assert_eq!(b.look(), 3);
    let running = b.timers.tick(Some(DAY), &b.world);
    assert_eq!(running.events.len(), 2);
    let id = b.rules.list()[0].id.clone();
    assert!(b.rules.remove(&id, Some(3 * DAY), &mut b.timers) && !b.rules.remove(&id, None, &mut b.timers));
    assert_eq!(b.days(), [4, 1, 3]);
}
