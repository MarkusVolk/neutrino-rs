use super::*;
use crate::testworld::{FakeWorld, at, programme};
use nn_dvb::ChannelId;

const CHANNEL: ChannelId = ChannelId(7);

fn target() -> Target {
    Target { channel: CHANNEL, margins: false, ..Target::default() }
}

fn record(alarm: i64, stop: i64) -> NewTimer {
    NewTimer { stop, ..NewTimer::once(alarm - 100, alarm, Action::Record(target())) }
}

/// Ready, at 1.
fn timers(world: &FakeWorld) -> Timers {
    let mut timers = Timers::new(None);
    timers.tick(Some(1), world);
    timers
}

fn from_file(text: &str) -> Timers {
    Timers::new(Some(KeyValues::parse(text.as_bytes())))
}

fn names(events: &[Event]) -> Vec<&'static str> {
    let name = |event: &Event| match event {
        Event::ShutdownAnnounced => "shutdown announced",
        Event::Shutdown => "shutdown",
        Event::SleepAnnounced => "sleep announced",
        Event::Sleep => "sleep",
        Event::Standby(true) => "standby",
        Event::Standby(false) => "wake",
        Event::ZapAnnounced { .. } => "zap announced",
        Event::Zap { .. } => "zap",
        Event::RecordingAnnounced { .. } => "announced",
        Event::RecordingStart { .. } => "start",
        Event::RecordingStop { .. } => "stop",
        Event::Remind(_) => "remind",
        Event::Plugin(_) => "plugin",
    };
    events.iter().map(name).collect()
}

fn pass(timers: &mut Timers, now: i64, world: &FakeWorld) -> Vec<&'static str> {
    names(&timers.tick(Some(now), world).events)
}

/// TIM-08, TIM-12, TIM-13, TIM-14, TIM-29
#[test]
fn the_life_of_a_recording() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    assert_eq!(timers.tick(Some(1), &world).next, None);
    assert_eq!(timers.add(record(1000, 1010), true, &world), Ok(1));
    // looked at now and then, as the clock may be set
    assert_eq!(timers.tick(Some(2), &world).next, Some(62));
    assert_eq!(timers.tick(Some(890), &world).next, Some(900));
    assert_eq!(pass(&mut timers, 899, &world), [] as [&str; 0]);
    let answer = timers.tick(Some(900), &world);
    assert_eq!(answer.events, [Event::RecordingAnnounced { id: 1, target: target() }]);
    assert_eq!(answer.next, Some(960));
    assert_eq!(pass(&mut timers, 950, &world), [] as [&str; 0]);
    assert_eq!(timers.tick(Some(1000), &world).events, [Event::RecordingStart { id: 1, stop: 1010, target: target() }]);
    let timer = timers.get(1).unwrap();
    assert_eq!((timer.state, timer.previous), (State::Running, State::Announced));
    let end = Answer { events: vec![Event::RecordingStop { id: 1, channel: CHANNEL }], next: None };
    assert_eq!(timers.tick(Some(1010), &world), end);
    assert!(timers.list().is_empty());
}

/// TIM-12, TMSG-16
#[test]
fn each_kind() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    let zap = Action::Zap(target());
    let kinds = [Action::Shutdown, Action::Sleep, Action::Standby(true), Action::Standby(false), zap];
    let others = [Action::Remind("a/b".into()), Action::Plugin("p".into())];
    for action in kinds.into_iter().chain(others) {
        timers.add(NewTimer::once(100, 200, action.clone()), true, &world).unwrap();
        timers.add(NewTimer::once(0, 300, action), true, &world).unwrap();
    }
    assert_eq!(pass(&mut timers, 199, &world), ["shutdown announced", "sleep announced", "zap announced"]);
    let all = ["shutdown", "sleep", "standby", "wake", "zap", "remind", "plugin"];
    assert_eq!(pass(&mut timers, 200, &world), all);
    let answer = timers.tick(Some(300), &world);
    assert_eq!(names(&answer.events), all);
    assert_eq!(answer.events[5..], [Event::Remind("a\nb".into()), Event::Plugin("p".into())]);
    assert!(timers.list().is_empty());
}

/// TIM-09: what is late comes at once, in order
#[test]
fn late() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    timers.add(record(105, 200), true, &world).unwrap();
    timers.add(NewTimer::once(50, 120, Action::Zap(target())), true, &world).unwrap();
    timers.add(record(110, 300), true, &world).unwrap();
    let expected = ["announced", "start", "stop", "zap announced", "zap", "announced", "start"];
    assert_eq!(pass(&mut timers, 250, &world), expected);
}

/// TIM-10
#[test]
fn without_a_clock() {
    let dir = std::env::temp_dir().join(format!("nn-timer-clock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("timerd.conf");
    let text = "ALARM_TIME_5=1000\nEVENT_TYPE_5=1\nIDS=5\n";
    std::fs::write(&path, text).unwrap();
    let world = FakeWorld::default();
    let mut timers = Timers::load(&path).unwrap();
    assert_eq!((timers.tick(None, &world), timers.is_ready()), (Answer::default(), false));
    // one that is added before is kept, and nothing is written over the file
    timers.set_margins(1, 2);
    let id = timers.add(NewTimer::once(0, 2000, Action::Sleep), true, &world).unwrap();
    timers.save(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), text.as_bytes());
    timers.tick(Some(1), &world);
    let list: Vec<_> = timers.list().iter().map(|t| (t.id, t.alarm)).collect();
    assert_eq!((id, list), (1, vec![(1, 2000), (2, 1000)]));
    timers.save(&path).unwrap();
    assert!(!timers.changed());
    let mut again = Timers::load(&path).unwrap();
    again.tick(Some(1), &world);
    assert_eq!((again.list(), again.margins()), (timers.list(), (1, 2)));
    // a folder that is gone: tried again
    std::fs::remove_dir_all(&dir).unwrap();
    timers.set_margins(3, 4);
    assert!(timers.save(&path).is_err() && timers.changed());
    assert!(Timers::load(&path).unwrap().changed());
}

/// TIM-14, TIM-15
#[test]
fn repeats() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    let start = at(2027, 1, 10, 20, 15);
    let daily = NewTimer { repeat: Repeat::Daily, ..record(start, start + 60) };
    for count in [0, 1, 3] {
        timers.add(NewTimer { count, ..daily.clone() }, true, &world).unwrap();
    }
    let state = |timers: &Timers| timers.list().iter().map(|t| (t.id, t.alarm, t.count)).collect::<Vec<_>>();
    let day = 86400;
    pass(&mut timers, start, &world);
    assert_eq!(pass(&mut timers, start + 60, &world), ["stop"; 3]);
    assert_eq!(state(&timers), [(1, start + day, 0), (3, start + day, 2)]);
    let first = timers.get(1).unwrap();
    assert_eq!((first.state, first.announce), (State::Scheduled, start + day - 100));
    assert_eq!(first.stop, start + day + 60);
    // several dates missed count once
    pass(&mut timers, start + 3 * day + 5000, &world);
    assert_eq!(state(&timers), [(1, start + 4 * day, 0), (3, start + 4 * day, 1)]);
    pass(&mut timers, start + 4 * day + 60, &world);
    assert_eq!(state(&timers), [(1, start + 5 * day, 0)]);
}

/// TIM-20, TIM-21, PWR-16
#[test]
fn what_is_kept_at_the_start() {
    let world = FakeWorld::default();
    let now = 1_000_000;
    let entry = |state: i64, announce: i64, alarm: i64, stop: i64, repeat: i64| {
        let mut timers = from_file(&format!(
            "IDS=4\nEVENT_TYPE_4=5\nEVENT_STATE_4={state}\nANNOUNCE_TIME_4={announce}\nALARM_TIME_4={alarm}\n\
             STOP_TIME_4={stop}\nEVENT_REPEAT_4={repeat}\n"
        ));
        let events = pass(&mut timers, now, &world);
        (events, timers.list().first().map(|t| (t.state, t.alarm)))
    };
    let day = 86400;
    let nothing: Vec<&str> = Vec::new();
    assert_eq!(entry(0, 0, now + 9, now + 99, 0), (nothing.clone(), Some((State::Scheduled, now + 9))));
    // it began while the box was off
    assert_eq!(entry(0, 0, now - 9, now + 99, 0), (vec!["start"], Some((State::Running, now - 9))));
    assert_eq!(entry(0, 0, now - 99, now - 9, 0), (nothing.clone(), None));
    assert_eq!(entry(0, 0, now - 99, now - 9, 1), (nothing.clone(), Some((State::Scheduled, now - 99 + day))));
    // it ran at the last exit
    assert_eq!(entry(2, now - 99, now - 9, now + 99, 0), (vec!["announced", "start"], Some((State::Running, now - 9))));
    assert_eq!(entry(2, 0, now - 9, now + 99, 0), (nothing.clone(), None));
    assert_eq!(entry(2, now - 99, now - 9, now - 1, 0), (nothing.clone(), None));
    assert_eq!(entry(2, now - 99, now - 9, now + 99, 1), (nothing, Some((State::Scheduled, now - 9 + day))));
}

/// TIM-22
#[test]
fn removing_and_stopping() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    let daily = NewTimer { repeat: Repeat::Daily, ..record(1000, 2000) };
    for new in [record(1000, 2000), daily, record(5000, 6000)] {
        timers.add(new, true, &world).unwrap();
    }
    pass(&mut timers, 1000, &world);
    assert!(timers.remove(1) && timers.stop(2) && timers.remove(3) && !timers.remove(3) && !timers.stop(9));
    let answer = timers.tick(Some(1001), &world);
    let stop = |id| Event::RecordingStop { id, channel: CHANNEL };
    assert_eq!(answer.events, [stop(1), stop(2)]);
    assert_eq!(timers.list().iter().map(|t| (t.id, t.alarm)).collect::<Vec<_>>(), [(2, 1000 + 86400)]);
    // a number is not given twice
    assert_eq!(timers.add(record(5000, 6000), true, &world), Ok(4));
}

/// TIM-23, TIM-16
#[test]
fn changing() {
    let mut world = FakeWorld { guide: vec![programme(1, 1000, 2000, "one")], ..FakeWorld::default() };
    let mut timers = timers(&world);
    let id = timers.add(record(1000, 2000), true, &world).unwrap();
    assert_eq!(timers.get(id).unwrap().target().unwrap().title, "one");
    pass(&mut timers, 950, &world);
    world.guide = vec![programme(2, 3000, 4000, "two")];
    let change =
        Change { announce: 2900, alarm: 3000, stop: 4000, count: 5, dir: Some("/x".into()), ..Change::default() };
    assert!(timers.change(id, change.clone(), &world) && !timers.change(9, change.clone(), &world));
    let timer = timers.get(id).unwrap();
    assert_eq!((timer.state, timer.alarm, timer.stop, timer.count), (State::Scheduled, 3000, 4000, 5));
    let target = timer.target().unwrap();
    assert_eq!((target.epg_id, target.title.as_str(), target.dir.as_str()), (2, "two", "/x"));
    assert_eq!(pass(&mut timers, 2900, &world), ["announced"]);
    // one that runs goes on
    pass(&mut timers, 3000, &world);
    timers.change(id, Change { dir: None, ..change.clone() }, &world);
    let timer = timers.get(id).unwrap();
    assert_eq!((timer.state, timer.target().unwrap().dir.as_str()), (State::Running, "/x"));
    let zap = timers.add(NewTimer::once(0, 5000, Action::Zap(target_of(1))), true, &world).unwrap();
    timers.change(zap, change, &world);
    assert_eq!(timers.get(zap).unwrap().stop, 0);
}

fn target_of(channel: u64) -> Target {
    Target { channel: ChannelId(channel), ..Target::default() }
}

/// TIM-24, TIM-25, TIM-02
#[test]
fn small_changes() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    let id = timers.add_running(target(), 10, 1000, &world);
    let sleep = timers.set_sleep(400, 500, &world);
    // TIM-28
    assert_eq!(pass(&mut timers, 20, &world), [] as [&str; 0]);
    assert!(timers.set_stop(id, 2000) && !timers.set_stop(id, 0) && !timers.set_stop(sleep, 2000));
    assert!(timers.set_tracks(id, Tracks::ALL) && !timers.set_tracks(sleep, Tracks::ALL));
    let timer = timers.get(id).unwrap();
    assert_eq!((timer.stop, timer.target().unwrap().tracks), (2000, Tracks(255)));
    assert!(timers.shift(id, 60, 60, 60) && !timers.shift(9, 1, 1, 1));
    let timer = timers.get(id).unwrap();
    assert_eq!((timer.announce, timer.alarm, timer.stop, timer.state), (0, 70, 2060, State::Scheduled));
}

/// TIM-26, TIM-27, TIM-03
#[test]
fn adding() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    timers.set_margins(60, 120);
    let margins = Target { dir: "d".repeat(2000), title: "\u{e4}".repeat(40), ..target_of(7) };
    let new = NewTimer { stop: 2000, ..NewTimer::once(900, 1000, Action::Record(margins)) };
    let id = timers.add(new.clone(), true, &world).unwrap();
    let timer = timers.get(id).unwrap();
    assert_eq!((timer.announce, timer.alarm, timer.stop), (840, 940, 2120));
    let target = timer.target().unwrap();
    assert_eq!((target.dir.len(), target.title.len(), target.title_given), (1024, 50, true));
    let silent = timers.add(NewTimer { announce: 0, ..new }, true, &world).unwrap();
    assert_eq!(timers.get(silent).unwrap().announce, 0);
    assert_eq!(timers.add(NewTimer::once(0, 5, Action::Zap(target_of(0))), true, &world), Err(Refused::NoChannel));
    let remind = timers.add(NewTimer::once(0, 5, Action::Remind(format!("x{}", "\u{e4}".repeat(20)))), true, &world);
    let Action::Remind(text) = &timers.get(remind.unwrap()).unwrap().action else { panic!() };
    // no half letters
    assert_eq!(text.len(), 29);
}

/// TIM-35, TIM-36
#[test]
fn from_the_guide() {
    let programme = programme(3, 1000, 2000, "t");
    let new = NewTimer::recording(CHANNEL, &programme, 500);
    assert_eq!((new.announce, new.alarm, new.stop), (820, 1000, 2000));
    let adjusts = |now| matches!(NewTimer::recording(CHANNEL, &programme, now).action, Action::Record(t) if t.adjust);
    assert!(adjusts(819) && !adjusts(820));
    let zap = NewTimer::zap(CHANNEL, &programme, 120);
    assert_eq!((zap.announce, zap.alarm), (820, 880));

    let world = FakeWorld { guide: vec![programme], ..FakeWorld::default() };
    let mut timers = timers(&world);
    timers.add(new, true, &world).unwrap();
    let target = timers.list()[0].target().unwrap();
    assert_eq!((target.title.as_str(), target.title_given), ("t", false));
}

/// TIM-41
#[test]
fn titles_over_a_reschedule() {
    let mut world = FakeWorld { guide: vec![programme(1, 1000, 2000, "one")], ..FakeWorld::default() };
    let mut timers = timers(&world);
    let given = Action::Record(Target { title: "given".into(), dir: "/x".into(), ..target() });
    let daily = NewTimer { repeat: Repeat::Daily, ..record(1000, 2000) };
    timers.add(daily.clone(), true, &world).unwrap();
    timers.add(NewTimer { action: given, ..daily }, true, &world).unwrap();
    let titles = |timers: &Timers| timers.list().iter().map(|t| t.target().unwrap().title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(&timers), ["one", "given"]);
    pass(&mut timers, 1000, &world);
    pass(&mut timers, 2000, &world);
    assert_eq!(titles(&timers), ["", "given"]);
    // the guide grows, and the list shows it
    world.guide = vec![programme(9, 1000 + 86400, 2000 + 86400, "next")];
    timers.look_up(&world);
    assert_eq!(titles(&timers), ["next", "given"]);
}

/// TIM-33, TIM-34
#[test]
fn sleeping() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    assert_eq!(timers.sleep_minutes(1), None);
    let id = timers.set_sleep(100, 160, &world);
    assert_eq!(pass(&mut timers, 100, &world), ["sleep announced"]);
    assert_eq!((timers.set_sleep(1000, 1060, &world), timers.list().len()), (id, 1));
    assert_eq!(
        (timers.sleep_minutes(1002), timers.sleep_minutes(1059), timers.sleep_minutes(5000)),
        (Some(1), Some(1), Some(1))
    );
    assert_eq!(timers.sleep_minutes(900), Some(3));
    assert_eq!(pass(&mut timers, 1000, &world), ["sleep announced"]);
    assert_eq!(pass(&mut timers, 1060, &world), ["sleep"]);
}

/// TIM-44
#[test]
fn following_the_guide() {
    let run = |start: i64, on: bool| {
        let mut world = FakeWorld { guide: vec![programme(1, 1000, 2000, "t")], ..FakeWorld::default() };
        let mut timers = timers(&world);
        timers.adjust_to_guide = on;
        timers.set_margins(10, 20);
        let new = NewTimer { stop: 2000, ..NewTimer::once(900, 1000, Action::Record(target_of(7))) };
        timers.add(new, true, &world).unwrap();
        world.guide = vec![programme(1, start, start + 1100, "t")];
        let events = pass(&mut timers, 890, &world);
        let timer = &timers.list()[0];
        (events, timer.announce, timer.alarm, timer.stop, timer.state, timers.changed())
    };
    let nothing: Vec<&str> = Vec::new();
    assert_eq!(run(1300, true), (nothing, 1190, 1290, 2420, State::Scheduled, true));
    assert_eq!(run(1300, false), (vec!["announced"], 890, 990, 2020, State::Announced, true));
    // it began earlier: announced and started in one pass
    assert_eq!(run(800, true), (vec!["announced", "start"], 690, 790, 1920, State::Running, true));
}

/// PWR-02, PWR-03, PWR-04
#[test]
fn waking() {
    let world = FakeWorld::default();
    let wake = |new: &[NewTimer]| {
        let mut timers = timers(&world);
        for new in new {
            timers.add(new.clone(), true, &world).unwrap();
        }
        timers.wake().map(|wake| (wake.at, wake.for_recording))
    };
    let once = |announce, alarm, action| NewTimer::once(announce, alarm, action);
    let zap = once(50_000, 50_100, Action::Zap(target()));
    assert_eq!(wake(&[]), None);
    let others = [Action::Shutdown, Action::Sleep, Action::Remind("x".into()), Action::Plugin("x".into())];
    let mut all: Vec<_> = others.into_iter().map(|action| once(100, 200, action)).collect();
    // goes out of standby, not for a box that is off
    all.push(once(100, 200, Action::Standby(false)));
    assert_eq!(wake(&all), None);
    all.push(zap.clone());
    assert_eq!(wake(&all), Some((49_800, false)));
    assert_eq!(wake(&[zap.clone(), record(40_123, 50_000)]), Some((39_840, true)));
    assert_eq!(wake(&[zap.clone(), once(0, 40_000, Action::Standby(true))]), Some((39_780, true)));
    // one that runs already
    let mut timers = timers(&world);
    timers.add_running(target(), 1, 9000, &world);
    assert_eq!(timers.wake(), None);
    // the clock was never valid
    let mut timers = from_file("IDS=1\nEVENT_TYPE_1=5\nANNOUNCE_TIME_1=6000\nALARM_TIME_1=6100\nSTOP_TIME_1=7000\n");
    assert_eq!(timers.wake(), Some(Wake { at: 5820, for_recording: true }));
}

/// PWR-06, PWR-07
#[test]
fn off_again_after_the_recording() {
    let world = FakeWorld::default();
    let run = |next: Option<i64>, woken: bool| {
        let mut timers = timers(&world);
        if woken {
            timers.set_woken();
        }
        timers.add(record(1000, 2000), true, &world).unwrap();
        if let Some(start) = next {
            timers.add(record(start, start + 100), true, &world).unwrap();
        }
        pass(&mut timers, 1000, &world);
        pass(&mut timers, 2000, &world);
        timers
    };
    let mut timers = run(None, true);
    assert_eq!(pass(&mut timers, 2119, &world), [] as [&str; 0]);
    assert_eq!(pass(&mut timers, 2120, &world), ["shutdown announced"]);
    assert_eq!(pass(&mut timers, 2180, &world), ["shutdown"]);
    // announced 600 s after the end, and a second later
    assert_eq!((run(Some(2700), true).list().len(), run(Some(2701), true).list().len()), (1, 2));
    assert!(run(None, false).list().is_empty());

    let mut timers = run(None, true);
    timers.stay_on();
    assert!(timers.list().is_empty());
    // before the end, it is not even planned
    let mut early = super::Timers::new(None);
    early.tick(Some(1), &world);
    early.set_woken();
    early.stay_on();
    early.add_running(target(), 1, 100, &world);
    pass(&mut early, 100, &world);
    assert!(early.list().is_empty());
    // a second recording without an announcement still runs
    let mut two = super::Timers::new(None);
    two.tick(Some(1), &world);
    two.set_woken();
    two.add_running(target(), 1, 100, &world);
    two.add_running(target(), 1, 5000, &world);
    pass(&mut two, 100, &world);
    assert_eq!(two.list().len(), 1);
}

/// PWR-12
#[test]
fn recordings_ahead() {
    let world = FakeWorld::default();
    let mut timers = timers(&world);
    timers.add(NewTimer::once(0, 5000, Action::Zap(target())), true, &world).unwrap();
    assert!(!timers.is_recording_ahead(1));
    let id = timers.add(record(1000, 2000), true, &world).unwrap();
    assert!(timers.is_recording_ahead(1999) && !timers.is_recording_ahead(2000));
    timers.stop(id);
    assert!(!timers.is_recording_ahead(1));
}
