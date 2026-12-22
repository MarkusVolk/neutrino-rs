use super::*;
use nn_dvb::psi::Audio;
use nn_ui::{Fonts, Icons, Theme};
use std::path::Path;

const SERVICES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<zapit api="4">
  <sat name="East" position="192" diseqc="-1" uncommited="-1">
    <TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
      <S i="0001" n="One" t="1"/>
      <S i="0002" n="Two" t="1"/>
      <S i="0003" n="Three" t="1"/>
    </TS>
  </sat>
</zapit>"#;

/// None where the font of the old program is not at hand.
fn state(name: &str) -> Option<State> {
    let font = Path::new(&std::env::var_os("HOME")?).join("git/neutrino/data/fonts/neutrino.ttf");
    let fonts = Fonts::load(font, &[]).ok()?;
    let dir = std::env::temp_dir().join(format!("nn-state-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("services.xml"), SERVICES).unwrap();
    let lists = nn_dvb::lists::load(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let skin = Skin { theme: Theme::parse(""), fonts, icons: Icons::default() };
    let profile = Profile::parse(Profile::DPAD).unwrap();
    Some(State::new(Arc::new(lists), None, Rc::new(skin), Rc::new(profile), (1280, 720)))
}

fn zapped(effects: &[Effect]) -> Option<ChannelId> {
    effects.iter().find_map(|e| if let Effect::Zap(id) = e { Some(*id) } else { None })
}

#[test]
fn starts_with_a_channel() {
    let Some(s) = state("start") else { return };
    assert_eq!(s.channels.len(), 3);
    assert_eq!(zapped(&s.start()), s.current());
}

#[test]
fn up_and_down_zap_around_the_ends() {
    let Some(mut s) = state("step") else { return };
    let first = s.current();
    assert_ne!(zapped(&s.act(Action::Down)), first);
    assert_eq!(s.current, 2);
    assert_eq!(zapped(&s.act(Action::Up)), first);
}

#[test]
fn list_opens_and_zaps() {
    let Some(mut s) = state("list") else { return };
    assert_eq!(s.act(Action::Confirm), [Effect::Draw]);
    // moving in the list is not zapping
    assert_eq!(s.act(Action::Down), [Effect::Draw]);
    assert_eq!(s.current, 0);
    let effects = s.act(Action::Confirm);
    assert_eq!(effects, [Effect::Clear, Effect::Zap(s.channels[1])]);
    assert!(s.list().rows()[1].marked && !s.list().rows()[0].marked);
}

#[test]
fn choosing_the_running_channel_only_closes() {
    let Some(mut s) = state("same") else { return };
    s.act(Action::Confirm);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear]);
}

#[test]
fn back_closes_without_zapping() {
    let Some(mut s) = state("back") else { return };
    s.act(Action::Confirm);
    s.act(Action::Down);
    assert_eq!(s.act(Action::Back), [Effect::Clear]);
    // it opens at the running channel again
    s.act(Action::Confirm);
    assert_eq!(s.list().selected(), 0);
}

#[test]
fn volume_stays_in_range_and_ends_mute() {
    let Some(mut s) = state("volume") else { return };
    assert_eq!(s.act(Action::Mute), [Effect::Mute(true)]);
    assert_eq!(s.act(Action::VolumeUp), [Effect::Mute(false), Effect::Volume(65)]);
    for _ in 0..30 {
        s.act(Action::VolumeUp);
    }
    assert_eq!(s.act(Action::VolumeUp), [Effect::Volume(100)]);
}

#[test]
fn plays_the_main_sound_with_the_clock_of_the_video() {
    let Some(s) = state("play") else { return };
    let audio =
        |pid, codec, description| Audio { pid, codec, language: "deu".into(), description, receiver_mix: false };
    let pids = Pids {
        pcr: 0x1fff,
        video: Some((0x100, VideoCodec::Hevc)),
        audio: vec![audio(0x101, AudioCodec::Mpeg, true), audio(0x102, AudioCodec::Ac3, false)],
        pmt: 0x20,
        scrambled: false,
    };
    let live = nn_hal::Live {
        frontend: 0,
        pcr: 0x100,
        video: Some((0x100, nn_hal::VideoCodec::Hevc)),
        audio: Some((0x102, nn_hal::AudioCodec::Ac3)),
    };
    assert_eq!(s.found(0, &pids), [Effect::Play(live)]);
}
