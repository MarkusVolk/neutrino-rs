use super::scan_tests::{choose, value};
use super::series::Wants;
use super::setup::{Form, Place as At, Takes};
use super::tests::{with_programmes, with_timers, zapped};
use super::timer_page::{Page, Place};
use super::*;
use nn_config::table;
use nn_timer::{Recorded, Repeat, Target, Timer};

const NOW: i64 = 1_798_836_450;

fn put(s: &mut State, place: Place, number: i64) {
    s.put(At::Timer(place), number);
}

fn number(s: &State, place: Place) -> i64 {
    s.number_at(At::Timer(place))
}

fn only(s: &mut State) -> Timer {
    let timers = s.timers();
    assert_eq!(timers.len(), 1, "{timers:?}");
    timers.into_iter().next().unwrap()
}

fn shows(s: &State, page: Page) -> bool {
    matches!(s.top(), Some(Content::Form { form: Form::Timer(shown), .. }) if *shown == page)
}

fn answer(s: &mut State, yes: bool) -> Vec<Effect> {
    s.choose(usize::from(!yes))
}

/// The second channel has broadcasts of these titles, one every hour from the next one on.
fn with_guide(name: &str, titles: &[&str]) -> Option<State> {
    let mut s = with_timers(name)?;
    let programmes: Vec<_> =
        titles.iter().enumerate().map(|(at, title)| (NOW + 3600 * (at as i64 + 1), 1800, *title)).collect();
    with_programmes(&mut s, 1, &programmes);
    s.tick(Moment { now: NOW, right: true });
    Some(s)
}

fn entry(s: &State, at: usize) -> nn_epg::Entry {
    s.programmes.list(s.channels[1]).remove(at)
}

#[test]
fn a_time_of_day() {
    let clock = Takes::Clock;
    for (text, minutes) in [("20:15", Some(1215)), ("2015", Some(1215)), ("7.05", Some(425)), ("905", Some(545))] {
        assert_eq!(clock.find(text).ok(), minutes, "{text}");
    }
    for text in ["", "24:00", "12:60", "12", "12:345", "ab:cd"] {
        assert!(clock.find(text).is_err(), "{text}");
    }
    assert_eq!(clock.text(425), "07:05");
}

#[test]
fn a_new_timer() {
    let Some(mut s) = with_timers("new-timer") else { return };
    s.show_timers();
    choose(&mut s, "timerlist.new");
    assert!(shows(&s, Page::One));
    assert_eq!(value(&s, "timerlist.channel"), "One");
    let day = number(&s, Place::Day);
    put(&mut s, Place::Day, day + 1);
    put(&mut s, Place::Start, 23 * 60);
    // the end is after the start, if need be on the next day
    put(&mut s, Place::End, 30);
    put(&mut s, Place::Repeat, 2);
    put(&mut s, Place::Count, 3);
    s.save_timer();
    assert!(shows(&s, Page::List));
    let timer = only(&mut s);
    assert_eq!((timer.stop - timer.alarm, timer.alarm - timer.announce), (5400, 180));
    assert_eq!((timer.repeat, timer.count), (Repeat::Weekly, 3));
    let target = timer.recording().unwrap();
    assert_eq!((target.channel, target.margins, target.dir.as_str()), (s.channels[0], false, ""));
}

#[test]
fn a_timer_needs_what_it_is_for() {
    let Some(mut s) = with_timers("new-remind") else { return };
    s.show_timers();
    choose(&mut s, "timerlist.new");
    put(&mut s, Place::Kind, 4);
    s.save_timer();
    assert!(matches!(s.top(), Some(Content::Told(_))) && s.timers().is_empty());
    s.act(Action::Back);
    s.set_reminder(" Look ");
    put(&mut s, Place::Day, 0);
    s.save_timer();
    assert!(matches!(s.top(), Some(Content::Told(_))) && s.timers().is_empty());
    s.act(Action::Back);
    // one that repeats comes again
    put(&mut s, Place::Repeat, 6);
    assert_ne!((0..7).map(|day| number(&s, Place::Weekday(day))).sum::<i64>(), 0);
    s.save_timer();
    assert_eq!(only(&mut s).action, nn_timer::Action::Remind("Look".into()));
}

#[test]
fn what_was_changed_is_asked_for() {
    let Some(mut s) = with_timers("edit-timer") else { return };
    let programme = nn_timer::Programme { start: 1_010_040, stop: 1_013_640, title: "A".into(), ..Default::default() };
    let (id, _) = s.put_timer(nn_timer::NewTimer::zap(s.channels[0], &programme, 0), true).unwrap();
    let edit = |s: &mut State| {
        s.show_timers();
        s.show_timer(id);
        s.edit_timer(id);
    };
    edit(&mut s);
    s.act(Action::Back);
    assert!(shows(&s, Page::List));

    edit(&mut s);
    let start = number(&s, Place::Start);
    put(&mut s, Place::Start, start + 1);
    s.act(Action::Back);
    answer(&mut s, false);
    assert!(shows(&s, Page::List));
    assert_eq!(only(&mut s).alarm, 1_010_040);

    edit(&mut s);
    put(&mut s, Place::Start, start + 1);
    s.act(Action::Back);
    answer(&mut s, true);
    let timer = only(&mut s);
    assert_eq!((timer.alarm, timer.announce, timer.stop), (1_010_100, 1_010_040, 0));
}

#[test]
fn the_margins() {
    let Some(mut s) = with_timers("margins") else { return };
    assert_eq!(s.margins(), (300, 300));
    put(&mut s, Place::Before, 2);
    put(&mut s, Place::After, 7);
    assert_eq!(s.margins(), (120, 420));
}

#[test]
fn every_episode() {
    let Some(mut s) = with_guide("series", &["A series (1)", "Other", "A series (2)", "A series (3)"]) else { return };
    s.settings.set(table::TIMER_FOLLOWSCREENINGS, 0);
    let (channel, first) = (s.channels[1], entry(&s, 0));
    s.toggle_timer(channel, &first, true);
    if matches!(s.top(), Some(Content::Ask { .. })) {
        answer(&mut s, true);
    }
    let id = only(&mut s).id;
    s.show_timers();
    s.show_timer(id);
    s.edit_timer(id);
    put(&mut s, Place::Repeat, 7);
    s.save_timer();
    assert_eq!((only(&mut s).id, s.series_rules()[0].title.as_str()), (id, "A series"));
    // the next look needs the recordings
    let effects = s.tick(Moment { now: NOW, right: true });
    assert!(effects.contains(&Effect::FindRecorded(Wants::Series)), "{effects:?}");
    let recorded = Recorded { title: "A series (2)".into(), ..Default::default() };
    s.recorded_found(Wants::Series, &[recorded]);
    let starts: Vec<_> = s.timers().iter().map(|timer| timer.target().unwrap().epg_start).collect();
    assert_eq!(starts, [first.start, entry(&s, 3).start]);

    // its timers go with the rule, but not the one that is edited
    s.edit_timer(id);
    s.show_timers();
    s.show_timer(id);
    s.edit_timer(id);
    assert_eq!(number(&s, Place::Repeat), 7);
    put(&mut s, Place::Repeat, 0);
    s.save_timer();
    assert!(s.series_rules().is_empty());
    assert_eq!(only(&mut s).id, id);
}

#[test]
fn a_series_brings_what_is_over() {
    use crate::loads::News;
    use crate::online::{Found, Hit};
    let Some(mut s) = super::tests::with_timers("series-over") else { return };
    super::tests::with_programmes(&mut s, 0, &[(997_000, 1000, "A series (1)"), (998_100, 1000, "A series (2)")]);
    let channel = s.channels[0];
    s.show_events(0);
    let options = |s: &mut State| {
        s.show_options();
        s.screen_text()
    };
    assert!(options(&mut s).contains("web.series.record_all"));
    s.act(Action::Back);
    s.command("series");
    assert_eq!(s.series_rules()[0].title, "A series");
    assert!(options(&mut s).contains("web.series.delete"));
    s.act(Action::Back);
    s.look_for_episodes(Some(&[]));
    let looked = |effects: &[Effect]| {
        effects.iter().find_map(|e| if let Effect::LookBeside(_, entry, _) = e { Some(entry.clone()) } else { None })
    };
    let loading = |effects: &[Effect]| {
        effects.iter().find_map(|e| if let Effect::Load(id, job) = e { Some((*id, job.only_whole)) } else { None })
    };
    let first = looked(&s.tick(Moment { now: 1_000_061, right: true })).unwrap();
    let second = looked(&s.tick(Moment { now: 1_000_075, right: true })).unwrap();
    assert_eq!((first.start, second.start), (997_000, 998_100));
    assert_eq!(looked(&s.tick(Moment { now: 1_000_090, right: true })), None);
    let found =
        |entry| News::Found(channel, entry, Found { is_certain: true, sure: Some(Hit::default()), all: vec![] });
    // nobody is told if it fails, and it is still wanted
    let (id, only_whole) = loading(&s.loaded(found(first.clone()))).unwrap();
    let layers = s.layers.len();
    s.loaded(News::Done(id, Err("no".into())));
    assert!(only_whole && s.layers.len() == layers && s.is_missed(channel, first.start));
    let (id, _) = loading(&s.loaded(found(first.clone()))).unwrap();
    s.loaded(News::Done(id, Ok(nn_record::fetch::Fetched { path: "/f.ts".into(), is_whole: true })));
    assert!(!s.is_missed(channel, first.start) && s.is_missed(channel, second.start));
    assert_eq!(loading(&s.loaded(found(first))), None);
    // stopped by the viewer
    s.loaded(found(second.clone()));
    s.toggle_load(channel, *second.clone());
    assert!(!s.is_missed(channel, second.start));
}

#[test]
fn a_series_without_a_timer_is_in_the_list() {
    let Some(mut s) = with_guide("series-waits", &["Other"]) else { return };
    let channel = s.channels[1];
    s.add_series("A series", channel).unwrap();
    s.look_for_episodes(Some(&[]));
    s.show_timers();
    choose(&mut s, "A series");
    answer(&mut s, true);
    assert!(s.series_rules().is_empty() && shows(&s, Page::List));
}

#[test]
fn broadcasts_to_choose_from() {
    let Some(mut s) = with_guide("screenings", &["Film", "Other", "Film"]) else { return };
    let (channel, first, last) = (s.channels[1], entry(&s, 0), entry(&s, 2));
    s.toggle_timer(channel, &first, true);
    assert!(shows(&s, Page::Screenings));
    s.act(Action::Digit(1));
    if matches!(s.top(), Some(Content::Ask { .. })) {
        answer(&mut s, true);
    }
    assert!(shows(&s, Page::Screenings));
    assert_eq!(only(&mut s).target().unwrap().epg_start, last.start);
    s.act(Action::Digit(1));
    assert!(s.timers().is_empty());
    // the last one has nothing to choose from
    s.act(Action::Back);
    s.toggle_timer(channel, &last, true);
    assert!(!shows(&s, Page::Screenings));
}

#[test]
fn what_is_recorded_already_is_asked_for() {
    let Some(mut s) = with_guide("recorded-already", &["Film"]) else { return };
    s.settings.set(table::RECORDING_ALREADY_FOUND_CHECK, true);
    let (channel, film) = (s.channels[1], entry(&s, 0));
    let effects = s.toggle_timer(channel, &film, true);
    let [Effect::FindRecorded(wants)] = &effects[..] else { panic!("{effects:?}") };
    s.recorded_found(wants.clone(), &[Recorded { title: "Film".into(), ..Default::default() }]);
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    answer(&mut s, false);
    assert!(s.timers().is_empty());
}

#[test]
fn a_zap_when_a_recording_is_announced() {
    let Some(mut s) = with_guide("zap-announced", &["Film"]) else { return };
    let film = nn_timer::Programme { start: NOW + 3600, stop: NOW + 5400, ..Default::default() };
    s.put_timer(nn_timer::NewTimer::recording(s.channels[1], &film, NOW), true).unwrap();
    s.settings.set(table::RECORDING_ZAP_ON_ANNOUNCE, true);
    let announced = Moment { now: NOW + 3600 - 180 - s.margins().0, right: true };
    assert_eq!(zapped(&s.tick(announced)), Some(s.channels[1]));
}

#[test]
fn waiting_recordings_keep_to_the_limit() {
    let Some(mut s) = with_timers("record-limit") else { return };
    let target = Target { channel: s.channels[0], ..Target::default() };
    let limit = nn_record::MAX_RECORDINGS as u32;
    let begun = |effects: Vec<Effect>| effects.iter().filter(|e| matches!(e, Effect::Record(..))).count();
    let started: usize = (1..=limit + 2).map(|id| begun(s.start_recording(id, target.clone()))).sum();
    assert_eq!(started, limit as usize);
    assert_eq!(begun(s.recording_news(crate::recorder::News::Ended(1))), 1);
    assert_eq!(begun(s.recording_news(crate::recorder::News::Ended(2))), 1);
}
