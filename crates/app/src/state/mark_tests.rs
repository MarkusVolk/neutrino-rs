use super::tests::{TUNER, pmt, with_timers};
use super::*;
use nn_dvb::psi::AudioCodec;

pub(super) fn canvas_of(s: &mut State) -> Vec<u32> {
    let (w, h) = (s.size.0 as usize, s.size.1 as usize);
    let mut pixels = vec![0; w * h];
    s.draw(&mut Canvas::new(&mut pixels, w, h, w));
    pixels
}

pub(super) fn live(name: &str) -> Option<State> {
    let mut s = with_timers(name)?;
    let channel = s.current().unwrap();
    s.found(channel, TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false), (0x102, AudioCodec::Ac3, false)]));
    s.layers.clear();
    canvas_of(&mut s);
    Some(s)
}

/// GUI-AUDIO-07, GUI-AUDIO-08, GUI-AUDIO-11
#[test]
fn the_volume_stands_until_a_key() {
    let Some(mut s) = live("volume-mark") else { return };
    assert!(!s.has_new_marks());
    s.act(Action::VolumeUp);
    assert!(s.has_new_marks());
    assert!(canvas_of(&mut s).iter().any(|pixel| *pixel != 0) && !s.has_new_marks());
    // Back takes only the volume away
    assert_eq!(s.act(Action::Back), []);
    assert!(s.has_new_marks() && canvas_of(&mut s).iter().all(|pixel| *pixel == 0));
    // any other key does its own work, too
    s.act(Action::VolumeDown);
    s.act(Action::Confirm);
    assert!(s.standing.volume_until.is_none() && matches!(s.top(), Some(Content::Channels)));
    s.act(Action::VolumeDown);
    let until = s.marks_until().unwrap();
    assert!(s.deadline().unwrap() <= until);
    s.timeout(until);
    assert!(s.standing.volume_until.is_none());
}

#[test]
fn the_arrows_change_the_volume_for_a_while() {
    let Some(mut s) = live("volume-arrows") else { return };
    s.show_quick();
    super::scan_tests::choose(&mut s, "keybindingmenu.volume");
    assert!(s.layers.is_empty() && s.has_new_marks());
    let volume = s.volume;
    s.act(Action::Up);
    assert!(s.volume > volume);
    s.act(Action::Left);
    assert_eq!(s.volume, volume);
    assert_eq!(s.act(Action::Confirm), [Effect::Mute(true)]);
    s.act(Action::Back);
    assert!(s.layers.is_empty());
    s.act(Action::Confirm);
    assert!(matches!(s.top(), Some(Content::Channels)));
}

/// GUI-AUDIO-12, GUI-AUDIO-17
#[test]
fn the_tv_set_may_have_the_volume() {
    let Some(mut s) = live("volume-tv") else { return };
    s.settings.set(table::HDMI_CEC_VOLUME, 2);
    s.settings.set(table::HDMI_CEC_MODE, 0);
    assert!(matches!(s.act(Action::VolumeUp)[..], [Effect::Volume(_)]));
    s.act(Action::Back);
    s.settings.set(table::HDMI_CEC_MODE, 1);
    assert_eq!(s.act(Action::VolumeUp), [Effect::TvVolume(1)]);
    assert_eq!(s.act(Action::VolumeDown), [Effect::TvVolume(-1)]);
    assert_eq!(s.act(Action::Mute), [Effect::TvVolume(0)]);
    assert!(!s.is_muted() && s.standing.volume_until.is_none());
}

#[test]
fn the_clock_is_only_on_the_bare_picture() {
    let Some(mut s) = live("clock-mark") else { return };
    s.settings.set(table::MODE_CLOCK, true);
    s.moment = Moment { now: 1_700_000_000, right: false };
    assert!(!s.has_new_marks());
    s.moment.right = true;
    assert!(s.has_new_marks() && s.marks_until().is_none());
    let first = canvas_of(&mut s);
    assert!(first.iter().any(|pixel| *pixel != 0));
    s.settings.set(table::INFO_CLOCK_SECONDS, true);
    assert!(s.marks_until().unwrap() <= Instant::now() + Duration::from_secs(1));
    canvas_of(&mut s);
    s.moment.now += 1;
    assert!(s.has_new_marks());
    s.act(Action::Confirm);
    canvas_of(&mut s);
    assert!(s.marks_until().is_none() && !s.is_marked());
}

/// GUI-AUDIO-05
#[test]
fn a_track_has_its_own_loudness() {
    let Some(mut s) = live("loudness") else { return };
    s.volume = 60;
    s.settings.set(table::AUDIO_VOLUME_PERCENT_PCM, 50);
    s.settings.set(table::AUDIO_VOLUME_PERCENT_AC3, 80);
    s.choose_sound(0x101);
    assert_eq!(s.loudness(), 30);
    s.choose_sound(0x102);
    assert_eq!(s.loudness(), 48);
    s.show_sounds();
    s.show_loudness();
    assert_eq!(s.make_loud(100)[0], Effect::Draw);
    assert_eq!((s.loudness(), s.volume()), (60, 60));
    // the list of the tracks is there again
    assert!(matches!(s.top(), Some(Content::Choice { .. })) && s.layers.len() == 1);
    s.choose_sound(0x101);
    assert_eq!(s.loudness(), 30);
    s.choose_sound(0x102);
    assert!(s.forget_loudness().contains(&Effect::Volume(60)));
    assert_eq!(s.loudness(), 48);
}

/// GUI-VIDEO-04
#[test]
fn a_video_mode_is_tried_first() {
    let Some(mut s) = live("video-mode") else { return };
    let old = s.settings.get(table::VIDEO_MODE);
    let shown = |effects: &[Effect]| {
        effects.iter().find_map(|e| if let Effect::VideoMode(mode) = e { Some(*mode) } else { None })
    };
    s.show_page(&super::pages::PICTURE);
    assert_eq!(shown(&s.try_video_mode(old)), None);
    s.show_page(&super::pages::PICTURE);
    s.show_page(&super::pages::PICTURE);
    assert_eq!(shown(&s.try_video_mode(13)), Some(13));
    // No is marked
    assert_eq!(shown(&s.act(Action::Confirm)), Some(old));
    s.show_page(&super::pages::PICTURE);
    s.try_video_mode(13);
    assert_eq!(shown(&s.timeout(Instant::now() + Duration::from_secs(3600))), Some(old));
    assert_eq!(s.settings.get(table::VIDEO_MODE), old);
    s.show_page(&super::pages::PICTURE);
    s.try_video_mode(13);
    s.act(Action::Left);
    assert_eq!(shown(&s.act(Action::Confirm)), None);
    assert_eq!(s.settings.get(table::VIDEO_MODE), 13);
}

#[test]
fn without_a_track_nothing_is_adjusted() {
    let Some(mut s) = with_timers("no-loudness") else { return };
    assert!(s.loudness_entry().is_none() && s.show_loudness().is_empty());
    assert_eq!(s.loudness(), s.volume());
}
