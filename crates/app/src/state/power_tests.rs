use super::tests::{TUNER, pmt, reach, state};
use super::*;
use nn_dvb::psi::AudioCodec;
use nn_timer::{Action as Do, NewTimer, Target};
use std::time::Duration;

const NOW: i64 = 1_800_000_000;

fn bench(name: &str, settings: &str) -> Option<State> {
    let mut s = state(name)?;
    let dir = std::env::temp_dir().join(format!("nn-power-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("neutrino.conf"), settings).unwrap();
    let settings = Settings::load(dir.join("neutrino.conf")).unwrap();
    s.set_schedule(Schedule::new(&settings, &dir, reach(&s)).unwrap());
    s.set_can_shutdown(true);
    s.settings = settings;
    s.take_power_options();
    std::fs::remove_dir_all(dir).unwrap();
    s.tick(Moment { now: NOW, right: true });
    s.start();
    let channel = s.current().unwrap();
    s.found(channel, TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false)]));
    Some(s)
}

fn at(s: &mut State, seconds: i64) -> Vec<Effect> {
    s.tick(Moment { now: NOW + seconds, right: true })
}

fn standby(on: bool) -> Effect {
    Effect::Standby { on, cec: true }
}

fn zaps(effects: &[Effect]) -> Option<ChannelId> {
    effects.iter().find_map(|e| if let Effect::Zap(id) = e { Some(*id) } else { None })
}

/// PWR-24, PWR-29, PWR-32
#[test]
fn the_power_key_goes_there_and_back() {
    let Some(mut s) = bench("key", "") else { return };
    let channel = s.current();
    s.act(Action::Confirm);
    assert_eq!(s.act(Action::Standby), [standby(true)]);
    assert!(s.is_in_standby() && s.layers.is_empty());
    // other keys do nothing, and nothing comes up
    assert_eq!(s.act(Action::VolumeUp), []);
    assert_eq!(s.show_info(), []);
    let effects = s.act(Action::Standby);
    assert_eq!((&effects[0], zaps(&effects)), (&standby(false), channel));
    assert!(!s.is_in_standby());
}

/// TMSG-07, TMSG-09
#[test]
fn a_zap_timer_wakes() {
    let Some(mut s) = bench("zap", "") else { return };
    let target = Target { channel: s.channels[1], ..Target::default() };
    s.with_timers(|timers, world| timers.add(NewTimer::once(NOW + 60, NOW + 120, Do::Zap(target)), true, world))
        .unwrap()
        .unwrap();
    s.go_to_standby(true);
    assert!(at(&mut s, 30).iter().all(|effect| *effect == Effect::SaveTimers));
    let first = s.current();
    assert_eq!(zaps(&at(&mut s, 61)), first);
    assert_eq!(zaps(&at(&mut s, 121)), Some(s.channels[1]));
}

/// TMSG-12, TMSG-13
#[test]
fn the_sleep_timer_can_be_skipped() {
    let Some(mut s) = bench("sleep", "") else { return };
    s.set_sleep(Some(15));
    at(&mut s, 1);
    at(&mut s, 14 * 60);
    assert_eq!(s.over.last().map(over::Over::answers), Some("yes no"));
    s.act(Action::Command("green".into()));
    at(&mut s, 15 * 60);
    assert!(!s.is_in_standby() && s.over.is_empty());
    // without an answer it goes on
    s.set_sleep(Some(15));
    at(&mut s, 15 * 60 + 1);
    at(&mut s, 29 * 60);
    s.timeout(Instant::now() + Duration::from_secs(31));
    assert!(s.over.is_empty() && !s.is_in_standby());
    assert!(at(&mut s, 30 * 60 + 1).contains(&standby(true)));
}

/// TMSG-14
#[test]
fn without_an_answer_it_sleeps() {
    let Some(mut s) = bench("idle", "") else { return };
    let ask = nn_timer::Step::Idle { ask: true };
    assert_eq!(s.take_step(ask)[0], Effect::Script("inactivity.on"));
    s.act(Action::Confirm);
    assert!(s.over.is_empty());
    assert_eq!(s.timeout(Instant::now() + Duration::from_secs(61)), []);
    s.take_step(ask);
    assert!(s.timeout(Instant::now() + Duration::from_secs(61)).contains(&standby(true)));
}

/// PWR-12, PWR-14
#[test]
fn a_recording_is_in_the_way() {
    let Some(mut s) = bench("busy", "shutdown_block_while_recording=true\n") else { return };
    assert_eq!(s.shut_down(), [Effect::Exit(Exit::PowerOff)]);
    s.record_channel(false);
    assert_eq!(s.shut_down(), [standby(true)]);
    s.wake(true);
    s.exit(Exit::Restart, false);
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    assert_eq!(s.act(Action::Command("green".into())).last(), Some(&Effect::Exit(Exit::Restart)));
}

#[test]
fn the_menu_and_the_held_key() {
    let Some(mut s) = bench("menu", "") else { return };
    s.act(Action::PowerMenu);
    assert!(s.select("mainmenu.standby").unwrap().contains(&standby(true)));
    let Some(mut s) = bench("held", "shutdown_real_rcdelay=true\n") else { return };
    assert_eq!(s.act(Action::PowerMenu), [Effect::Exit(Exit::PowerOff)]);
}

/// What came meanwhile is seen after waking.
#[test]
fn a_message_waits() {
    let Some(mut s) = bench("wait", "") else { return };
    s.go_to_standby(true);
    s.tell("something");
    assert!(s.wake(true).contains(&Effect::Draw));
    assert!(matches!(s.top(), Some(Content::Told(_))));
}

#[test]
fn a_locked_remote() {
    let Some(mut s) = state("power-lock") else { return };
    s.start();
    s.obey(Order::Lock(false), 0);
    s.act(Action::Confirm);
    assert!(s.is_locked());
    s.over.clear();
    s.act_by_remote(Action::MainMenu);
    assert!(s.layers.is_empty() && !s.over.is_empty(), "the note only");
    // another key between the two
    s.act_by_remote(Action::Up);
    s.act_by_remote(Action::Confirm);
    assert!(s.is_locked());
    s.act_by_remote(Action::MainMenu);
    s.act_by_remote(Action::Confirm);
    assert!(!s.is_locked() && s.layers.is_empty());
    s.over.clear();
    s.act_by_remote(Action::MainMenu);
    assert!(!s.layers.is_empty());
}
