use super::other_boxes::{Number, OtherOrder, Text};
use super::quick::Order;
use super::scan_tests::{choose, mark};
use super::setup::{Place, Words};
use super::tests::with_timers;
use super::*;
use crate::others::{Job, News, Other, Why};
use nn_timer::{Action as Task, NewTimer, Repeat, Target};

const NOW: i64 = 1_798_836_450;

fn write(s: &mut State, words: Words, text: &str) -> Vec<Effect> {
    s.write(words.clone());
    s.take_words(words, text.into())
}

fn with_a_box(name: &str) -> Option<State> {
    let mut s = with_timers(name)?;
    s.tick(Moment { now: NOW, right: true });
    s.show_timers();
    s.obey(Order::Other(OtherOrder::Boxes), 0);
    s.obey(Order::Other(OtherOrder::Box(None)), 0);
    write(&mut s, Words::Box(Text::Address), "192.0.2.7");
    write(&mut s, Words::Box(Text::Name), "upstairs");
    Some(s)
}

fn other(s: &State) -> Other {
    Other {
        slot: 0,
        id: 9,
        alarm: NOW + 3300,
        stop: NOW + 7500,
        start: NOW + 3600,
        margins: (300, 300),
        repeat: Repeat::Once,
        count: 0,
        channel: s.channels[1],
        channel_name: "x".into(),
        title: "A film".into(),
    }
}

fn job(effects: &[Effect]) -> Option<&Job> {
    effects.iter().find_map(|effect| if let Effect::Others(job) = effect { Some(job) } else { None })
}

#[test]
fn a_box_is_added_and_forgotten() {
    let Some(mut s) = with_a_box("box_added") else { return };
    assert_eq!(s.settings.remote_boxes()[0].1.port, 80);
    let Some(Job::Look(logins)) = s.ask_other_boxes().and_then(|e| job(&[e]).cloned()) else { panic!() };
    assert_eq!((logins[0].of.name.as_str(), logins[0].of.address.as_str()), ("upstairs", "192.0.2.7"));
    // what would lead elsewhere is no address
    write(&mut s, Words::Box(Text::Address), "a@b/c");
    assert_eq!(s.settings.remote_boxes()[0].1.address, "192.0.2.7");
    s.pop();
    s.put(Place::Box(Number::Enabled), 0);
    assert!(s.ask_other_boxes().is_none());
    s.obey(Order::Other(OtherOrder::Forget(false)), 0);
    let effects = s.choose(0);
    assert!(s.settings.remote_boxes().is_empty());
    assert!(effects.iter().any(|effect| matches!(effect, Effect::Secret(key, _) if key == "timer_remotebox_pass_0")));
}

#[test]
fn a_timer_is_fetched() {
    let Some(mut s) = with_a_box("timer_fetched") else { return };
    s.pop();
    s.pop();
    s.others_news(News::Has(0, Some(vec![other(&s)])));
    assert!(s.other_timer_lines()[0].1.0.value.starts_with("upstairs: "));
    s.obey(Order::Other(OtherOrder::Timer(0, 9)), 0);
    let effects = choose(&mut s, "Record on this box instead");
    assert!(matches!(job(&effects), Some(Job::Remove(_, 9))), "{effects:?}");
    let timers = s.timers();
    let target = timers[0].recording().unwrap();
    // with the margins of this box
    let (lead, lag) = s.margins();
    assert_eq!((timers[0].alarm, timers[0].stop), (NOW + 3600 - lead, NOW + 7200 + lag));
    assert_eq!((target.channel, target.epg_start), (s.channels[1], NOW + 3600));
}

#[test]
fn a_timer_is_sent() {
    let Some(mut s) = with_a_box("timer_sent") else { return };
    s.pop();
    s.pop();
    let target = Target { channel: s.channels[1], title: "Here".into(), ..Target::default() };
    let action = Task::Record(target);
    let (alarm, stop) = (NOW + 3600, NOW + 7200);
    s.add_timer(NewTimer { announce: alarm, alarm, stop, repeat: Repeat::Once, count: 0, action });
    let id = s.timers()[0].id;
    // one that does not answer cannot be chosen
    s.obey(Order::Other(OtherOrder::Send(id)), 0);
    assert!(!mark(&mut s, "upstairs"));
    s.others_news(News::Has(0, Some(Vec::new())));
    let effects = s.obey(Order::Other(OtherOrder::SendTo(id, 0)), 0);
    assert!(matches!(job(&effects), Some(Job::Send(_, timer, _)) if timer.id == id), "{effects:?}");
    s.others_news(News::Sent(id, Err(Why::NoChannel)));
    assert_eq!(s.timers().len(), 1);
    s.others_news(News::Sent(id, Ok(())));
    assert!(s.timers().is_empty());
}
