use super::remote::Zapped;
use super::*;
use nn_dvb::TunerId;
use nn_dvb::psi::{Audio, AudioCodec, Pmt, Subtitle, VideoCodec};
use nn_epg::read::Notice;
use nn_script::{Hint, Input, Item, ItemKind, Menu, MessageBox};
use nn_ui::{CellFont, Fonts, Icons, InfoData, Theme};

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

/// Only the texts the old program does not have.
pub(crate) fn texts(language: &str) -> Arc<Texts> {
    let dir = std::env::temp_dir().join(format!("nn-texts-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["english", language] {
        std::fs::write(dir.join(format!("{name}.locale")), "").unwrap();
    }
    let texts = Texts::load(std::slice::from_ref(&dir), language).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    Arc::new(texts)
}

pub(crate) fn state(name: &str) -> Option<State> {
    let font = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/usr/share/tuxbox/fonts/neutrino.ttf");
    let fonts = Fonts::load(font, &[]).unwrap();
    let dir = std::env::temp_dir().join(format!("nn-state-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("services.xml"), SERVICES).unwrap();
    let lists = nn_dvb::lists::load(&dir).unwrap();
    let mut settings = Settings::load(dir.join("none")).unwrap();
    settings.set(table::CURRENT_VOLUME, 60);
    // nothing happens by itself
    settings.set(table::SHUTDOWN_MIN, 0);
    let voices = Voices::load(&settings, &dir, &dir);
    std::fs::remove_dir_all(&dir).unwrap();
    let skin = Skin {
        theme: Theme::parse("").into(),
        fonts,
        icons: Icons::default(),
        pictures: Default::default(),
        style: Default::default(),
        colon_off: Default::default(),
    };
    let profile = Profile::parse(Profile::DPAD).unwrap();
    let teletext = Teletext::load(None, Rc::new(CellFont::load(&[font.into()]).ok()?), true);
    let look = Look { skin: Rc::new(skin), profile: Rc::new(profile), size: (1280, 720), texts: texts("english") };
    let mut state = State::new(Arc::new(lists), None, look, settings, voices, teletext);
    state.viewing = Viewing::default();
    state.large = false;
    Some(state)
}

/// The channel lists with some lines of theirs changed.
fn changed_lists(name: &str, change: impl Fn(String) -> String) -> Arc<Lists> {
    let dir = std::env::temp_dir().join(format!("nn-lists-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("services.xml"), change(SERVICES.into())).unwrap();
    let lists = nn_dvb::lists::load(&dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    Arc::new(lists)
}

#[test]
fn other_lists_keep_the_channel() {
    let Some(mut s) = state("other-lists") else { return };
    s.start();
    s.step(1);
    let three = s.current().unwrap();
    s.act(Action::Command("epg".into()));
    let renew = |s: &mut State, lists: Arc<Lists>| {
        let reach = Reach::new(nn_dvb::Tuners::default(), lists.clone());
        s.set_lists(lists, reach)
    };
    let line = "<S i=\"0003\" n=\"Three\" t=\"1\"/>";
    // another name and one channel less before it
    let effects = renew(
        &mut s,
        changed_lists("less", |text| {
            text.replace("<S i=\"0001\" n=\"One\" t=\"1\"/>", "").replace("n=\"Three\"", "n=\"Third\"")
        }),
    );
    assert_eq!((zapped(&effects), s.current(), s.channels.len()), (None, Some(three), 2));
    let row = &s.list.rows()[s.current];
    assert_eq!((row.marked, row.name.as_str()), (true, "Third"));
    let Some(Content::Events(events)) = s.top() else { panic!("closed") };
    assert_eq!(events.name(&s), "Third");
    // it is on another frequency now
    let effects = renew(&mut s, changed_lists("moved", |text| text.replace("11000000", "12000000")));
    let moved = zapped(&effects).unwrap();
    assert!(moved != three && moved.without_place() == three.without_place());
    // and now it is gone
    let effects = renew(&mut s, changed_lists("gone", |text| text.replace(line, "")));
    assert_eq!(zapped(&effects), s.current());
    assert!(s.top().is_none() && s.current == 0);
    renew(&mut s, Arc::new(Lists::default()));
    assert_eq!((s.current(), s.channels.len()), (None, 0));
    assert!(s.step(1).is_empty());
}

#[test]
fn what_is_known_about_the_box() {
    use crate::sysinfo::{BoxInfo, Disk, ImageInfo, Share};
    let Some(mut s) = state("box") else { return };
    s.act(Action::MainMenu);
    let share = Share { total: 4 << 30, used: 1 << 30 };
    let info = BoxInfo {
        model: "A box".into(),
        loads: vec![100, 200],
        load: Some(123),
        memory: share.clone(),
        disks: vec![Disk { point: "/media".into(), space: share, is_for_recordings: true }],
        ..BoxInfo::default()
    };
    s.box_known(&info);
    let depth = s.layers.len();
    let Some(Content::Facts(told)) = s.top() else { panic!("not shown") };
    assert!(told.screen.text().contains("A box") && told.screen.text().contains("25 %"));
    // the numbers are asked for again and take the place of the old ones
    let at = s.deadline().unwrap();
    assert!(s.timeout(at - Duration::from_secs(1)).is_empty());
    assert_eq!(s.timeout(at), [Effect::Inquire(about::Kind::Box)]);
    s.box_known(&BoxInfo { model: "Another".into(), ..info });
    let Some(Content::Facts(told)) = s.top() else { panic!("gone") };
    assert!(told.screen.text().contains("Another") && s.layers.len() == depth);
    s.act(Action::Back);
    assert_eq!(s.layers.len(), depth - 1);
    s.image_known(&ImageInfo { license: "Free".into(), ..ImageInfo::default() });
    assert!(s.ask_again_at().is_none() && matches!(s.top(), Some(Content::Facts(_))));
}

pub(super) fn zapped(effects: &[Effect]) -> Option<ChannelId> {
    effects.iter().find_map(|e| if let Effect::Zap(id) = e { Some(*id) } else { None })
}

#[test]
fn starts_with_a_channel() {
    let Some(mut s) = state("start") else { return };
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
    assert!(s.list.rows()[1].marked && !s.list.rows()[0].marked);
}

#[test]
fn choosing_the_running_channel_shows_the_infobar() {
    let Some(mut s) = state("same") else { return };
    s.act(Action::Confirm);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear]);
    s.viewing.stays = Some(Duration::from_secs(6));
    s.act(Action::Confirm);
    let effects = s.act(Action::Confirm);
    assert!(s.info_shown() && !effects.iter().any(|effect| matches!(effect, Effect::Zap { .. })), "{effects:?}");
}

#[test]
fn back_closes_without_zapping() {
    let Some(mut s) = state("back") else { return };
    s.act(Action::Confirm);
    s.act(Action::Down);
    assert_eq!(s.act(Action::Back), [Effect::Clear]);
    // it opens at the running channel again
    s.act(Action::Confirm);
    assert_eq!(s.list.selected(), 0);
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

pub(crate) fn pmt(audio: &[(u16, AudioCodec, bool)]) -> Pmt {
    let track =
        |&(pid, codec, description)| Audio { pid, codec, language: "deu".into(), description, receiver_mix: false };
    let audio = audio.iter().map(track).collect();
    Pmt { pcr: 0x1fff, video: Some((0x100, VideoCodec::Hevc)), audio, ..Pmt::default() }
}

pub(crate) const TUNER: TunerId = TunerId { adapter: 0, number: 1 };

fn live(pid: u16, codec: nn_hal::AudioCodec) -> Effect {
    let video = Some((0x100, nn_hal::VideoCodec::Hevc));
    Effect::Play(nn_hal::Live { frontend: 1, pcr: 0x100, video, audio: Some((pid, codec)) })
}

#[test]
fn plays_a_known_sound_with_the_clock_of_the_video() {
    let Some(mut s) = state("play") else { return };
    let tracks = pmt(&[(0x101, AudioCodec::Lpcm, false), (0x102, AudioCodec::Mpeg, false)]);
    let channel = s.current().unwrap();
    assert_eq!(s.found(channel, TUNER, tracks), [live(0x102, nn_hal::AudioCodec::Mpeg)]);
}

#[test]
fn starts_again_only_when_a_track_is_gone() {
    let Some(mut s) = state("tables") else { return };
    let channel = s.current().unwrap();
    let mpeg = (0x102, AudioCodec::Mpeg, false);
    assert_eq!(s.tables_changed(pmt(&[mpeg])), []);
    s.found(channel, TUNER, pmt(&[mpeg]));
    assert_eq!(s.tables_changed(pmt(&[mpeg, (0x103, AudioCodec::Ac3, false)])), []);
    let other = pmt(&[(0x103, AudioCodec::Ac3, false)]);
    assert_eq!(s.tables_changed(other), [live(0x103, nn_hal::AudioCodec::Ac3)]);
}

/// 2027-01-01 20:47:30 UTC.
const NOW: Moment = Moment { now: 1_798_836_450, right: true };

/// With an infobar that comes by itself, and a programme on the second channel.
pub(super) fn with_bar(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.viewing = Viewing { stays: Some(Duration::from_secs(6)), ..Viewing::default() };
    with_programmes(&mut s, 1, &[(NOW.now - 1830, 3600, "Now"), (NOW.now + 1770, 2700, "Later")]);
    s.tick(NOW);
    Some(s)
}

/// The channel has these programmes: start, seconds and title.
pub(super) fn with_programmes(s: &mut State, channel: usize, programmes: &[(i64, u32, &str)]) {
    let mut store = nn_epg::Store::default();
    let event = |id, start, duration, title: &str| nn_epg::Event {
        id,
        start,
        duration,
        table: 0x50,
        texts: vec![nn_epg::Text {
            language: nn_epg::Code::new(*b"deu"),
            title: title.into(),
            text: "".into(),
            extended: "".into(),
        }],
        ..nn_epg::Event::default()
    };
    let channel = ChannelId(s.channels[channel].without_place());
    for (at, (start, duration, title)) in programmes.iter().enumerate() {
        assert!(store.add_event(channel, &event(at as u16 + 1, *start, *duration, title), NOW.now));
    }
    let languages = nn_epg::Languages::default();
    s.set_programmes(Programmes::new(nn_epg::shared(store), languages, std::collections::HashMap::new()));
}

fn data(s: &State) -> InfoData {
    match s.top() {
        Some(Content::Info(bar)) => bar.data().clone(),
        _ => panic!("no infobar"),
    }
}

#[test]
fn a_zap_shows_what_is_on() {
    let Some(mut s) = with_bar("info") else { return };
    let effects = s.act(Action::Up);
    assert_eq!(effects, [Effect::Zap(s.channels[1]), Effect::Draw]);
    let shown = data(&s);
    let (current, next) = (shown.current.unwrap(), shown.next.unwrap());
    assert_eq!((shown.name.as_str(), shown.source.as_str()), ("Three", ""));
    assert_eq!((current.title.as_str(), next.title.as_str()), ("Now", "Later"));
    assert!(current.time.starts_with("31 / 29 "), "{}", current.time);
    assert!(next.time.starts_with("45 "), "{}", next.time);
    assert_eq!(shown.progress, Some(508));
    // it stays for the next one, which has no guide
    assert_eq!(s.act(Action::Up), [Effect::Zap(s.channels[2]), Effect::Draw]);
    assert_eq!((data(&s).name.as_str(), data(&s).current), ("Two", None));
    assert_eq!(s.layers.len(), 1);
}

#[test]
fn the_infobar_goes_by_itself() {
    let Some(mut s) = with_bar("info-time") else { return };
    s.act(Action::Up);
    let end = s.deadline().unwrap();
    assert_eq!(s.timeout(end - Duration::from_millis(1)), []);
    assert_eq!(s.timeout(end), [Effect::Clear]);
    assert_eq!(s.deadline(), None);
    // without a time it comes only when asked, and stays
    s.viewing.stays = None;
    assert_eq!(s.act(Action::Up), [Effect::Zap(s.channels[2])]);
    assert_eq!(s.act(Action::Info), [Effect::Draw]);
    assert_eq!(s.deadline(), None);
}

#[test]
fn keys_on_the_infobar() {
    let Some(mut s) = with_bar("info-keys") else { return };
    for key in [Action::Confirm, Action::Back] {
        s.act(Action::Info);
        assert_eq!(s.act(key), [Effect::Clear]);
    }
    s.act(Action::Info);
    assert_eq!(s.act(Action::VolumeUp), [Effect::Volume(65)]);
    assert!(s.info_shown());
    assert_eq!(s.act(Action::Context), [Effect::Clear, Effect::Draw]);
    assert!(matches!(s.top(), Some(Content::Choice { .. })));
}

#[test]
fn a_plugin_takes_the_place_of_the_infobar() {
    let Some(mut s) = with_bar("info-plugin") else { return };
    s.plugin_started();
    s.act(Action::Info);
    s.show_menu(menu(1, "Main"));
    assert_eq!(s.layers.len(), 1);
    // nor does a zap from elsewhere put it on top
    assert_eq!(s.zap_to(1), [Effect::Zap(s.channels[1])]);
}

#[test]
fn the_list_shows_what_is_on() {
    let Some(mut s) = with_bar("on-air") else { return };
    s.act(Action::Confirm);
    let row = &s.list.rows()[1];
    assert_eq!((row.event.as_str(), row.progress), ("Now", Some(508)));
    // only a new minute shows
    assert_eq!(s.tick(Moment { now: NOW.now + 20, ..NOW }), []);
    assert_eq!(s.tick(Moment { now: NOW.now + 60, ..NOW }), [Effect::Draw]);
    assert_eq!(s.list.rows()[1].progress, Some(525));
}

#[test]
fn says_why_there_is_nothing() {
    let Some(mut s) = with_bar("info-none") else { return };
    s.act(Action::Info);
    let waiting = data(&s).message;
    let channel = s.current().unwrap();
    // of another channel
    assert_eq!(s.guide_changed(Some(Notice::NoGuide(s.channels[2]))), []);
    assert_eq!(s.guide_changed(Some(Notice::NoGuide(channel))), [Effect::Draw]);
    assert_ne!(data(&s).message, waiting);
    assert_eq!(s.not_found(), [Effect::Draw]);
    let gone = data(&s).message;
    s.tick(Moment { now: 0, right: false });
    s.act(Action::Up);
    assert_ne!(data(&s).message, gone);
    assert_eq!(data(&s).clock, "");
}

#[test]
fn zero_goes_back() {
    let Some(mut s) = state("previous") else { return };
    s.start();
    s.history.keep();
    assert_eq!(s.act(Action::Digit(0)), []);
    s.act(Action::Up);
    s.history.keep();
    assert_eq!(s.act(Action::Digit(0)), [Effect::Zap(s.channels[0])]);
}

const SIZE: (usize, usize) = (1280, 720);

fn draw(s: &mut State, px: &mut [u32]) {
    s.draw(&mut Canvas::new(px, SIZE.0, SIZE.1, SIZE.0));
}

/// What was drawn bit by bit is what drawing everything gives.
fn assert_fresh(s: &mut State, px: &mut [u32]) {
    draw(s, px);
    let mut fresh = vec![0; px.len()];
    s.rearranged = true;
    draw(s, &mut fresh);
    assert!(px == fresh, "differs from a full drawing");
}

fn item(kind: ItemKind, name: &str) -> Item {
    Item { kind, name: name.into(), value: String::new(), hint: String::new(), key: None, enabled: true }
}

fn menu(id: u32, title: &str) -> Menu {
    let items = vec![item(ItemKind::Back, ""), item(ItemKind::Forwarder, "One"), item(ItemKind::Keyboard, "Two")];
    Menu { id, title: title.into(), icon: String::new(), items, selected: None, keys: Vec::new(), footer: Vec::new() }
}

fn message(text: &str) -> MessageBox {
    let buttons = vec![Button::No, Button::Yes];
    MessageBox { title: "Title".into(), text: text.into(), buttons, default: Some(Button::Yes), time: None }
}

/// With a plugin that has nothing on the screen yet.
fn with_plugin(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.plugin_started();
    Some(s)
}

fn answer(a: Answer) -> Effect {
    Effect::Answer(a)
}

/// As if its files were in the folder of the plugins.
pub(crate) fn plugin(stem: &str, cfg: &str) -> Found {
    let about = nn_script::Description::parse(&format!("name={stem}\n{cfg}"), "english");
    Found { stem: stem.into(), script: format!("/{stem}.lua").into(), about }
}

#[test]
fn context_lists_the_plugins() {
    let Some(mut s) = state("context") else { return };
    s.settings.set_raw("usermenu_tv_blue", "15");
    s.set_plugins(vec![plugin("a", "type=4"), plugin("b", "type=4")]);
    let open = |s: &mut State| s.act(Action::Command("blue".into()));
    assert_eq!(open(&mut s), [Effect::Draw]);
    assert_eq!(s.act(Action::Down), [Effect::Draw]);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear, Effect::StartPlugin(Box::new(plugin("b", "type=4")))]);
    s.kept.clear();
    // the way back is an entry, too
    open(&mut s);
    s.act(Action::Up);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear]);
    open(&mut s);
    assert_eq!(s.act(Action::Back), [Effect::Clear]);
    s.set_plugins(Vec::new());
    assert_eq!(open(&mut s), []);
}

/// Opens the entry of the quick menu that has this order.
fn quick(s: &mut State, order: Order) -> Vec<Effect> {
    s.act(Action::Context);
    let Some(Content::Choice { orders, .. }) = s.top() else { panic!("no menu") };
    let at = orders.iter().position(|o| o.as_ref() == Some(&order)).unwrap();
    s.choose(at)
}

#[test]
fn the_sound_is_chosen_and_kept() {
    let Some(mut s) = state("sound") else { return };
    let channel = s.current().unwrap();
    s.found(channel, TUNER, pmt(&[(0x102, AudioCodec::Mpeg, false), (0x103, AudioCodec::Aac, true)]));
    assert_eq!(quick(&mut s, Order::Sounds), [Effect::Draw]);
    assert_eq!(s.sounds().iter().map(|(pid, _)| *pid).collect::<Vec<_>>(), [0x102, 0x103]);
    assert_eq!(s.sounds()[1].1, format!("deu ({}) (AAC)", s.text("audiomenu.ad")));
    // back leads to the quick menu, a choice to the picture
    assert_eq!(s.act(Action::Back), [Effect::Draw]);
    s.act(Action::Back);
    quick(&mut s, Order::Sounds);
    s.act(Action::Down);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear, live(0x103, nn_hal::AudioCodec::Aac)]);
    assert_eq!(s.choose_sound(0x103), []);
    s.zap(channel);
    s.found(channel, TUNER, pmt(&[(0x102, AudioCodec::Mpeg, false), (0x103, AudioCodec::Aac, true)]));
    assert_eq!(s.sound(), Some(0x103));
}

#[test]
fn channels_seen_last() {
    let Some(mut s) = state("history") else { return };
    s.start();
    quick(&mut s, Order::History);
    // nothing yet
    assert_eq!(s.act(Action::Confirm), [Effect::Draw]);
    s.act(Action::Back);
    s.history.keep();
    s.act(Action::Up);
    quick(&mut s, Order::History);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear, Effect::Zap(s.channels[0])]);
}

fn events(s: &State) -> &nn_ui::EventsScreen {
    match s.top() {
        Some(Content::Events(events)) => &events.screen,
        _ => panic!("no list of programmes"),
    }
}

fn about(s: &State) -> &nn_ui::Details {
    match s.top() {
        Some(Content::About(about)) => about.screen.details(),
        _ => panic!("no programme"),
    }
}

#[test]
fn programmes_from_the_channel_list() {
    let Some(mut s) = with_bar("events") else { return };
    let mut px = vec![0; SIZE.0 * SIZE.1];
    s.act(Action::Confirm);
    s.act(Action::Down);
    assert_eq!(s.act(Action::Command("epg".into())), [Effect::Draw]);
    assert_eq!(events(&s).rows().len(), 2);
    assert_eq!((events(&s).selected(), events(&s).rows()[0].marked), (0, true));
    assert!(events(&s).rows()[1].soon.contains("29"));
    assert_fresh(&mut s, &mut px);
    s.act(Action::Down);
    assert_fresh(&mut s, &mut px);
    s.act(Action::Confirm);
    assert_eq!((about(&s).title.as_str(), about(&s).around.ways), ("Later", (true, false)));
    assert_fresh(&mut s, &mut px);
    s.act(Action::Left);
    assert_eq!((about(&s).title.as_str(), about(&s).around.progress), ("Now", Some(508)));
    assert_fresh(&mut s, &mut px);
    // it was on, so the next one takes its place when it begins
    s.tick(Moment { now: NOW.now + 1800, ..NOW });
    assert_eq!(about(&s).title, "Later");
    s.act(Action::Back);
    assert_eq!(events(&s).selected(), 1);
    // the next channel has none
    s.act(Action::Right);
    assert_eq!(events(&s).rows().len(), 1);
    assert_eq!(s.act(Action::Confirm), []);
    assert_fresh(&mut s, &mut px);
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Channels)));
}

#[test]
fn programmes_by_title() {
    let Some(mut s) = with_bar("sort") else { return };
    s.show_events(1);
    // by the options, as on a remote without colours
    s.act(Action::Context);
    s.act(Action::Down);
    s.act(Action::Down);
    assert_eq!(s.act(Action::Confirm), [Effect::Draw, Effect::Draw]);
    let titles: Vec<_> = events(&s).rows().iter().map(|r| r.title.as_str()).collect();
    assert_eq!((titles, events(&s).selected()), (vec!["Later", "Now"], 1));
}

#[test]
fn info_twice_is_for_more() {
    let Some(mut s) = with_bar("more") else { return };
    s.act(Action::Info);
    s.act(Action::Info);
    // nothing known
    assert!(matches!(s.top(), Some(Content::Told(_))));
    assert_eq!(s.act(Action::Confirm), [Effect::Clear]);
    s.act(Action::Up);
    s.act(Action::Info);
    assert_eq!(about(&s).title, "Now");
    let effects = s.act(Action::Context);
    assert_eq!(effects, [Effect::Draw]);
    s.act(Action::Down);
    s.act(Action::Down);
    s.act(Action::Down);
    assert_eq!(s.act(Action::Confirm).last(), Some(&Effect::LargeText(true)));
    assert_eq!(s.act(Action::Confirm), [Effect::Clear]);
}

#[test]
fn a_number_is_typed() {
    let Some(mut s) = with_bar("number") else { return };
    s.viewing.number_time = Duration::from_secs(3);
    let number = |s: &State| s.lists.channel(s.channels[2]).unwrap().number;
    let digit = Action::Digit(number(&s) as u8);
    assert_eq!(s.act(digit.clone()), [Effect::Draw]);
    assert_eq!((data(&s).number.as_str(), data(&s).other), (number(&s).to_string().as_str(), true));
    let end = s.deadline().unwrap();
    assert!(end < Instant::now() + Duration::from_secs(4));
    let effects = s.timeout(end);
    assert_eq!(effects[..2], [Effect::Clear, Effect::Zap(s.channels[2])]);
    // the infobar of the channel itself has no number that waits
    assert!(!data(&s).other);
    assert!(s.deadline().unwrap() > Instant::now() + Duration::from_secs(4));
    // nobody has this one
    s.act(Action::Digit(9));
    assert_eq!((data(&s).number.as_str(), data(&s).name.as_str()), ("9", ""));
    assert_eq!(s.act(Action::Confirm), [Effect::Clear]);
    s.act(digit);
    assert_eq!(s.act(Action::Back), [Effect::Clear]);
}

#[test]
fn looks_at_other_channels() {
    let Some(mut s) = with_bar("look") else { return };
    // the first press only shows the infobar
    s.act(Action::Right);
    assert!(!data(&s).other);
    s.act(Action::Right);
    assert_eq!((data(&s).other, data(&s).current.unwrap().title.as_str()), (true, "Now"));
    s.act(Action::Up);
    assert_eq!(data(&s).current.unwrap().title, "Later");
    s.act(Action::Up);
    s.act(Action::Down);
    assert_eq!(data(&s).current.unwrap().title, "Now");
    assert_eq!(s.act(Action::Confirm)[..2], [Effect::Clear, Effect::Zap(s.channels[1])]);
}

#[test]
fn screens_go_by_themselves() {
    let Some(mut s) = with_bar("leave") else { return };
    s.viewing.guide_time = Some(Duration::from_secs(5));
    s.act(Action::Confirm);
    assert_eq!(s.deadline(), None);
    s.act(Action::Command("epg".into()));
    let end = s.deadline().unwrap();
    assert_eq!(s.timeout(end), [Effect::Draw]);
    // the list below has no time
    assert_eq!(s.deadline(), None);
    assert!(matches!(s.top(), Some(Content::Channels)));
}

#[test]
fn answers_of_a_menu() {
    let Some(mut s) = with_plugin("menu") else { return };
    s.show_menu(menu(1, "Main"));
    assert_eq!(s.refresh(), [Effect::Draw]);
    // the way back is not what is selected at first
    assert_eq!(s.act(Action::Confirm), [Effect::Draw, answer(Answer::Item(1))]);
    // the action of the item runs: the menu stays, but nobody asks
    assert_eq!(s.act(Action::Confirm), []);
    assert_eq!(s.act(Action::VolumeUp), [Effect::Volume(65)]);
    // takes only the volume away
    assert_eq!(s.act(Action::Back), []);
    s.show_menu(menu(1, "Main"));
    assert_eq!(s.layers.len(), 1);
    assert_eq!(s.act(Action::Back), [Effect::Draw, answer(Answer::Cancel)]);
    s.close_menu(1);
    assert_eq!(s.refresh(), [Effect::Clear]);
    assert_eq!(s.refresh(), []);
}

#[test]
fn answers_of_the_dialogs() {
    let Some(mut s) = with_plugin("dialogs") else { return };
    s.show_menu(menu(1, "Main"));
    s.show_message(message("Sure?"));
    assert_eq!(s.act(Action::Confirm), [Effect::Draw, answer(Answer::Button(Button::Yes))]);
    s.show_message(message("Sure?"));
    assert_eq!(s.act(Action::Back), [Effect::Draw, answer(Answer::Button(Button::No))]);

    let input = || Input { title: "Two".into(), text: "ab".into() };
    s.show_input(input());
    assert_eq!(s.act(Action::Back), [Effect::Draw, answer(Answer::Cancel)]);
    s.show_input(input());
    s.act(Action::Text('c'));
    assert_eq!(s.act(Action::Confirm), [Effect::Draw, answer(Answer::Text("abc".into()))]);

    // a changed text is not lost by accident
    s.show_input(input());
    s.act(Action::Text('c'));
    assert_eq!(s.act(Action::Back), [Effect::Draw]);
    assert_eq!(s.act(Action::Back), [Effect::Draw]);
    s.act(Action::Text('d'));
    s.act(Action::Back);
    assert_eq!(s.act(Action::Confirm), [Effect::Draw, answer(Answer::Cancel)]);
    assert_eq!(s.layers.len(), 1);
}

#[test]
fn back_ends_a_plugin_that_works() {
    let Some(mut s) = with_plugin("busy") else { return };
    // nothing to see: live TV goes on, but nothing opens in the way of the plugin
    assert!(zapped(&s.act(Action::ChannelUp)).is_some());
    assert_eq!(s.act(Action::Confirm), []);
    assert_eq!(s.act(Action::Context), []);
    s.show_hint(Hint { id: 1, title: String::new(), text: "Looking ...".into() });
    assert_eq!(s.refresh(), [Effect::Draw]);
    assert_eq!(s.act(Action::Mute), [Effect::Mute(true)]);
    assert_eq!(s.act(Action::Back), [Effect::Clear, Effect::AbortPlugin]);
    assert_eq!(s.act(Action::Confirm), [Effect::Draw]);
}

/// The menu comes back however often it is left.
#[test]
fn back_ends_a_plugin_that_does_not_let_go() {
    let Some(mut s) = with_plugin("stubborn") else { return };
    s.show_menu(menu(1, "Main"));
    assert_eq!(s.act(Action::Back), [Effect::Draw, answer(Answer::Cancel)]);
    s.close_menu(1);
    s.show_menu(menu(2, "Main"));
    assert_eq!(s.act(Action::Back), [Effect::Clear, Effect::AbortPlugin]);

    // but one that goes from menu to menu is left in its own way
    s.plugin_started();
    for title in ["Find", "Main"] {
        s.show_menu(menu(1, title));
        assert_eq!(s.act(Action::Back).last(), Some(&answer(Answer::Cancel)));
    }
    // so is one whose menus lie on top of each other
    s.show_menu(menu(1, "Main"));
    s.act(Action::Confirm);
    for id in [2, 3] {
        s.show_menu(menu(id, "Sub"));
        assert_eq!(s.act(Action::Back).last(), Some(&answer(Answer::Cancel)));
        s.close_menu(id);
    }
}

#[test]
fn a_plugin_takes_only_its_own_screens_along() {
    let Some(mut s) = with_plugin("nested") else { return };
    s.show_menu(menu(1, "Outer"));
    s.act(Action::Confirm);
    s.plugin_started();
    s.show_menu(menu(1, "Inner"));
    assert_eq!(s.layers.len(), 2);
    s.plugin_ended();
    assert_eq!(s.refresh(), [Effect::Draw]);
    assert_eq!((s.layers.len(), s.depth), (1, 1));
    s.show_notice("Plugin", "It failed.");
    assert_eq!(s.act(Action::Back), [Effect::Draw, answer(Answer::Cancel)]);
    s.plugin_ended();
    assert_eq!(s.refresh(), [Effect::Clear]);
}

#[test]
fn layers_drawn_bit_by_bit() {
    let Some(mut s) = with_plugin("layers") else { return };
    let mut px = vec![0; SIZE.0 * SIZE.1];
    s.show_menu(menu(1, "Main"));
    assert_fresh(&mut s, &mut px);
    s.act(Action::Down);
    assert_fresh(&mut s, &mut px);
    s.act(Action::Confirm);
    s.show_message(message("Sure?"));
    assert_fresh(&mut s, &mut px);
    s.act(Action::Left);
    assert_fresh(&mut s, &mut px);
    s.act(Action::Confirm);
    assert_fresh(&mut s, &mut px);
    s.show_input(Input { title: "Two".into(), text: "ab".into() });
    s.act(Action::Down);
    assert_fresh(&mut s, &mut px);
    s.act(Action::Confirm);
    s.act(Action::Back);
    assert_fresh(&mut s, &mut px);
    s.act(Action::Confirm);
    s.show_hint(Hint { id: 1, title: "Hint".into(), text: "Text".into() });
    assert_fresh(&mut s, &mut px);
    s.show_menu(menu(2, "Another"));
    assert_fresh(&mut s, &mut px);
    s.close_menu(2);
    assert_fresh(&mut s, &mut px);
}

#[test]
fn the_clock_draws_only_the_list() {
    let Some(mut s) = state("clock") else { return };
    assert_eq!(s.tick(NOW), []);
    s.act(Action::Confirm);
    assert_eq!(s.tick(Moment { now: NOW.now + 60, ..NOW }), [Effect::Draw]);
}

#[test]
fn the_colon_blinks_where_a_clock_is() {
    let Some(mut s) = state("colon") else { return };
    let after = |seconds| Moment { now: NOW.now + seconds, ..NOW };
    s.tick(NOW);
    assert_eq!(s.tick(after(1)), []);
    s.act(Action::Confirm);
    let mut px = vec![0; SIZE.0 * SIZE.1];
    let mut shot = |s: &mut State| {
        assert_fresh(s, &mut px);
        px.clone()
    };
    s.tick(after(2));
    let lit = shot(&mut s);
    assert_eq!(s.tick(after(3)), [Effect::Draw]);
    assert_eq!(s.tick(after(3)), []);
    let off = shot(&mut s);
    assert_ne!(lit, off);
    assert_eq!(s.tick(after(4)), [Effect::Draw]);
    assert!(lit == shot(&mut s));
    // under a menu it stays
    s.tick(after(5));
    s.show_menu(menu(1, "Menu"));
    shot(&mut s);
    assert!(!s.skin.colon_off.get());
    assert_eq!(s.tick(after(7)), []);
}

fn with_texts(name: &str) -> Option<State> {
    let mut s = state(name)?;
    let german = Subtitle::Dvb { pid: 0x110, language: "deu".into(), kind: 0x10, composition: 1, ancillary: 1 };
    let teletext = Subtitle::Teletext { pid: 0x120, language: "deu".into(), page: 0x150, hearing_impaired: true };
    let pmt = Pmt {
        subtitles: vec![german, teletext],
        teletext: Some(0x120),
        teletext_language: "deu".into(),
        ..pmt(&[(0x102, AudioCodec::Mpeg, false)])
    };
    let effects = s.found(s.current().unwrap(), TUNER, pmt);
    assert_eq!(effects[1..], [Effect::Teletext(Some((TUNER, 0x120)))]);
    Some(s)
}

#[test]
fn subtitles_are_chosen() {
    let Some(mut s) = with_texts("subtitles") else { return };
    let list = s.playing.as_ref().unwrap().pmt.subtitles.clone();
    s.act(Action::Command("subtitles".into()));
    s.act(Action::Down);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear, Effect::Subtitles(Some((TUNER, list[0].clone())))]);
    // the tracks change, but not this one
    let same = s.playing.as_ref().unwrap().pmt.clone();
    assert_eq!(s.tables_changed(Pmt { version: 2, ..same.clone() }), []);
    assert_eq!(s.tables_changed(Pmt { subtitles: Vec::new(), ..same.clone() }), [Effect::Subtitles(None)]);
    // back again they stay away, as the viewer has not asked for them since
    assert_eq!(s.tables_changed(same.clone()), []);
    // the next time the channel is on they come by themselves
    let channel = s.current().unwrap();
    s.zap(channel);
    let effects = s.found(channel, TUNER, same);
    assert_eq!(effects[1], Effect::Subtitles(Some((TUNER, list[0].clone()))));
    s.act(Action::Command("subtitles".into()));
    s.act(Action::Up);
    assert_eq!(s.act(Action::Confirm), [Effect::Clear, Effect::Subtitles(None)]);
}

#[test]
fn teletext_opens_and_closes() {
    let Some(mut s) = with_texts("teletext") else { return };
    let mut px = vec![0; SIZE.0 * SIZE.1];
    assert_eq!(quick(&mut s, Order::Teletext), [Effect::Clear, Effect::Draw]);
    assert_fresh(&mut s, &mut px);
    for digit in [2, 3, 4] {
        s.act(Action::Digit(digit));
    }
    assert_fresh(&mut s, &mut px);
    assert_eq!(s.window(), None);
    // the picture of the TV beside the text, which stays behind the menu
    s.act(Action::Context);
    let Some(Content::Choice { orders, .. }) = s.top() else { panic!("no menu") };
    let split = orders.iter().position(|o| *o == Some(Order::Page(nn_text::teletext::Action::Split))).unwrap();
    s.choose(split);
    assert_fresh(&mut s, &mut px);
    assert!(s.window().is_some_and(|r| r.x > 640));
    // the volume goes on, the channel does not change
    assert_eq!(s.act(Action::VolumeUp), [Effect::Volume(65)]);
    assert_eq!(zapped(&s.act(Action::ChannelUp)), None);
    assert_eq!(s.act(Action::Back), [Effect::Clear, Effect::SaveTeletext]);
    assert_eq!(s.window(), None);
    // it opens where it was left
    s.show_teletext();
    let Some(Content::Teletext(_)) = s.top() else { panic!("no teletext") };
    // another channel takes it away
    let effects = s.zap(s.channels[1]);
    assert!(s.layers.is_empty() && effects.contains(&Effect::Clear));
    s.act(Action::Command("teletext".into()));
    assert!(matches!(s.top(), Some(Content::Told(_))));
}

/// With timers, one tuner for the satellite of the channels, and the clock at 1000000.
pub(super) fn with_timers(name: &str) -> Option<State> {
    let mut s = state(name)?;
    let dir = std::env::temp_dir().join(format!("nn-timers-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let schedule = Schedule::new(&Settings::load(dir.join("none")).unwrap(), &dir, reach(&s)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    s.set_schedule(schedule);
    s.tick(Moment { now: 1_000_000, right: true });
    s.start();
    Some(s)
}

pub(crate) fn lists(s: &State) -> Arc<Lists> {
    s.lists.clone()
}

pub(crate) fn reach(s: &State) -> crate::tuner::Reach {
    crate::tuner::Reach::new(nn_dvb::Tuners::default(), s.lists.clone())
}

fn asks_for_recording(effects: &[Effect]) -> Option<(u32, ChannelId)> {
    effects.iter().find_map(|e| if let Effect::Record(id, channel) = e { Some((*id, *channel)) } else { None })
}

#[test]
fn a_recording_from_key_to_end() {
    use crate::recorder::News;
    let Some(mut s) = with_timers("record") else { return };
    let channel = s.current().unwrap();
    let record = Action::Command("record".into());
    let (id, recorded) = asks_for_recording(&s.act(record.clone())).unwrap();
    assert_eq!(recorded, channel);
    let (job, _) = s.recording_job(id, pmt(&[(0x101, AudioCodec::Mpeg, false)])).unwrap();
    assert_eq!((job.channel, job.channel_name.as_str(), job.track_names.len()), (channel, "One", 1));
    assert!(!s.is_recording());
    s.recording_news(News::Started(id, PathBuf::new()));
    assert!(s.is_recording() && s.info_shown());
    // the timer is kept, so that others see it
    assert!(s.tick(Moment { now: 1_000_001, right: true }).contains(&Effect::SaveTimers));

    // again only after a question
    assert_eq!(asks_for_recording(&s.act(record)), None);
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    s.act(Action::Back);

    s.act(Action::Stop);
    assert_eq!(s.act(Action::Confirm).last(), Some(&Effect::StopRecording(id)));
    s.recording_news(News::Ended(id));
    assert!(!s.is_recording());
    s.act(Action::Stop);
    assert!(matches!(s.top(), Some(Content::Told(_))));
}

#[test]
fn a_recording_ends_with_its_time() {
    let Some(mut s) = with_timers("record-end") else { return };
    let (id, _) = asks_for_recording(&s.act(Action::Command("record".into()))).unwrap();
    s.tick(Moment { now: 1_000_001, right: true });
    // record_hours
    let end = 1_000_000 + 4 * 3600;
    assert!(!s.tick(Moment { now: end - 1, right: true }).contains(&Effect::StopRecording(id)));
    assert!(s.tick(Moment { now: end, right: true }).contains(&Effect::StopRecording(id)));
}

#[test]
fn a_recording_without_tuner_waits() {
    use crate::recorder::News;
    use crate::tuner::Failure;
    use nn_dvb::allocate::Refusal;
    let Some(mut s) = with_timers("record-wait") else { return };
    let (first, _) = asks_for_recording(&s.act(Action::Command("record".into()))).unwrap();
    s.recording_news(News::Started(first, PathBuf::new()));
    // no tuner is left for the next one
    s.act(Action::Up);
    assert!(matches!(s.top(), Some(Content::Choice { .. })));
    s.act(Action::Back);
    s.zap_to(1);
    let (second, channel) = asks_for_recording(&s.act(Action::Command("record".into()))).unwrap();
    assert!(s.recording_refused(second, &Failure::Refused(Refusal::Busy)).is_empty());
    assert_eq!(asks_for_recording(&s.recording_news(News::Ended(first))), Some((second, channel)));
    // what cannot be received at all is told
    s.recording_refused(second, &Failure::Refused(Refusal::NotReceivable));
    assert!(matches!(s.top(), Some(Content::Told(_))));
    assert_eq!(s.recording_job(second, Pmt::default()).map(|_| ()), None);
}

#[test]
fn no_recording_before_the_clock_is_right() {
    let Some(mut s) = with_timers("record-clock") else { return };
    s.tick(Moment { now: 5, right: false });
    assert_eq!(asks_for_recording(&s.act(Action::Command("record".into()))), None);
    assert!(matches!(s.top(), Some(Content::Told(_))));
    assert_eq!(s.next_timer(), None);
}

#[test]
fn timers_for_a_programme() {
    let Some(mut s) = with_bar("programme-timer") else { return };
    s.settings.set(table::RECORDING_LIBRARY, false);
    let dir = std::env::temp_dir().join(format!("nn-timers-{}-programme", std::process::id()));
    s.set_schedule(Schedule::new(&Settings::load(dir.join("none")).unwrap(), &dir, reach(&s)).unwrap());
    s.show_events(1);
    s.act(Action::Down);
    let symbols = |s: &State| events(s).rows()[1].symbols.clone();
    // no tuner can receive it, so it asks
    s.act(Action::Command("red".into()));
    if matches!(s.top(), Some(Content::Ask { .. })) {
        s.act(Action::Left);
        s.act(Action::Confirm);
    }
    assert_eq!(symbols(&s), ["marker_record"]);
    s.act(Action::Command("yellow".into()));
    assert_eq!(symbols(&s), ["marker_record", "marker_zap"]);
    assert!(s.screen_text().contains("(will be recorded)  (timer)"));
    s.act(Action::Command("red".into()));
    assert_eq!(symbols(&s), ["marker_zap"]);

    // it zaps when its time has come
    s.act(Action::Back);
    let effects = s.tick(Moment { now: NOW.now + 1770, right: true });
    assert_eq!(zapped(&effects), Some(s.channels[1]));
    assert!(!s.tick(Moment { now: NOW.now + 1771, right: true }).iter().any(|e| matches!(e, Effect::Zap(_))));
}

#[test]
fn a_timer_is_deleted_in_the_list() {
    let Some(mut s) = with_timers("timer-list") else { return };
    let (id, _) = asks_for_recording(&s.act(Action::Command("record".into()))).unwrap();
    s.act(Action::Command("timers".into()));
    s.act(Action::Confirm);
    // the one for editing is marked; it records, so there is a question with No marked
    s.act(Action::Command("red".into()));
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    s.act(Action::Left);
    assert!(s.act(Action::Confirm).contains(&Effect::StopRecording(id)));
}

pub(super) fn film(name: &str, info: nn_record::MovieInfo) -> nn_record::library::Entry {
    let dir = std::env::temp_dir().join(format!("nn-films-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.ts"));
    std::fs::write(&path, "").unwrap();
    // one that is not written any more
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    info.save(&path).unwrap();
    let mut scan = nn_record::library::Scan::start(vec![dir.clone()], true, Vec::new()).unwrap();
    let mut found = Vec::new();
    while !scan.is_done() {
        found.extend(scan.wait(Duration::from_secs(5)));
    }
    std::fs::remove_dir_all(dir).unwrap();
    found.pop().unwrap()
}

/// What the player was told.
pub(super) fn orders(effects: &[Effect]) -> Vec<FilmOrder> {
    effects.iter().filter_map(|e| if let Effect::Film(order) = e { Some(order.clone()) } else { None }).collect()
}

/// The list with this film, and the film started from its beginning or its last mark.
pub(super) fn with_film(name: &str, info: nn_record::MovieInfo) -> Option<(State, PathBuf, Vec<Effect>)> {
    use crate::films::Found;
    let mut s = state(name)?;
    s.start();
    assert!(s.show_films().contains(&Effect::FindFilms(Vec::new())));
    let entry = film(name, info);
    let path = entry.path.clone();
    s.films_found(Found::Some(vec![entry]));
    s.films_found(Found::All(Vec::new()));
    let mut effects = s.act(Action::Confirm);
    if matches!(s.top(), Some(Content::Choice { .. })) {
        effects = s.act(Action::Confirm);
    }
    Some((s, path, effects))
}

pub(super) fn at(seconds: u64) -> crate::films::News {
    crate::films::News::At(1, Duration::from_secs(seconds), Duration::from_secs(5400))
}

pub(super) fn opened() -> crate::films::News {
    crate::films::News::Opened(1, Box::default())
}

fn bar(s: &State) -> nn_ui::PlayerData {
    match s.top() {
        Some(Content::Player(bar)) => bar.data().clone(),
        _ => panic!("no bar"),
    }
}

#[test]
fn a_film_from_the_list_and_back() {
    let info = nn_record::MovieInfo { title: "A film".into(), minutes: 90, ..Default::default() };
    let Some((mut s, path, effects)) = with_film("film", info) else { return };
    s.settings.set(table::SCREENSAVER_DELAY, 0);
    let Some(FilmOrder::Open(1, film)) = orders(&effects).pop() else { panic!("{effects:?}") };
    assert_eq!((film.address, film.start, film.growing), (path.display().to_string(), Duration::ZERO, false));
    // not before it is open
    assert_eq!(orders(&s.act(Action::PlayPause)), []);
    s.film_news(opened());
    s.film_news(at(600));
    let data = bar(&s);
    assert_eq!((data.title.as_str(), data.at.as_str(), data.length.as_str()), ("A film", "0:10:00", "1:30:00"));

    assert_eq!(orders(&s.act(Action::Confirm)), [FilmOrder::Speed(0)]);
    assert_eq!((bar(&s).icon, s.deadline()), ("mp_pause", None));
    assert_eq!(orders(&s.act(Action::SeekForward)), [FilmOrder::Speed(2)]);
    assert_eq!(orders(&s.act(Action::SeekForward)), [FilmOrder::Speed(4)]);
    assert_eq!(orders(&s.act(Action::SeekBack)), [FilmOrder::Speed(-2)]);
    // a jump ends that
    let to = |seconds| FilmOrder::Seek(Duration::from_secs(seconds));
    assert_eq!(orders(&s.act(Action::Digit(6))), [to(900), FilmOrder::Speed(1)]);
    assert_eq!(orders(&s.act(Action::Digit(7))), [to(300)]);
    assert_eq!(orders(&s.act(Action::Digit(5))), [to(2700)]);

    // back closes the bar, and then the film
    s.act(Action::Back);
    let effects = s.act(Action::Back);
    let orders = orders(&effects);
    assert!(
        matches!(&orders[..], [FilmOrder::Close, FilmOrder::Note(p, crate::films::Note::Stopped(2700, _))] if *p == path)
    );
    assert_eq!(zapped(&effects), s.current());
    assert!(matches!(s.top(), Some(Content::Films(_))));
    // it can go on there
    s.act(Action::Confirm);
    let Some(FilmOrder::Open(2, film)) = self::orders(&s.act(Action::Confirm)).pop() else { panic!() };
    assert_eq!(film.start, Duration::from_secs(2700));
}

#[test]
fn both_menus_during_a_film() {
    let Some((mut s, ..)) = with_film("menus", Default::default()) else { return };
    s.film_news(opened());
    s.act(Action::Back);
    for (action, title) in [(Action::MainMenu, "quick.title"), (Action::Context, "mainmenu.head")] {
        s.act(action);
        let title = format!("Menu: {}", s.text(title));
        assert_eq!(s.screen_text().lines().next(), Some(title.as_str()));
        s.act(Action::Back);
    }
    // the film goes on behind them
    assert!(s.film.is_some());
}

#[test]
fn presses_make_one_jump() {
    let Some((mut s, ..)) = with_film("jump", Default::default()) else { return };
    s.film_news(opened());
    s.film_news(at(600));
    for _ in 0..3 {
        assert_eq!(orders(&s.act(Action::Right)), []);
    }
    assert_eq!((bar(&s).right.as_str(), bar(&s).at.as_str()), ("+1:00", "0:11:00"));
    // where it is meanwhile does not matter
    s.film_news(at(601));
    s.act(Action::Left);
    assert_eq!(bar(&s).right, "+0:30");
    let due = s.jump_at().unwrap();
    assert_eq!(orders(&s.timeout(due - Duration::from_millis(1))), []);
    assert_eq!(orders(&s.timeout(due)), [FilmOrder::Seek(Duration::from_secs(630))]);
    // not over the end
    s.film_news(at(5300));
    s.act(Action::Digit(9));
    s.film_news(at(5390));
    s.act(Action::Right);
    assert_eq!(orders(&s.act(Action::Confirm)), []);
}

#[test]
fn marks_of_a_film() {
    use nn_record::info::Bookmark;
    let bookmarks = vec![Bookmark { position: 100, jump: 300, name: String::new() }];
    let info = nn_record::MovieInfo { minutes: 90, end: 5000, bookmarks, ..Default::default() };
    let Some((mut s, ..)) = with_film("marks", info) else { return };
    s.film_news(opened());
    s.film_news(at(98));
    s.act(Action::Back);
    let seek = FilmOrder::Seek(Duration::from_secs(400));
    assert_eq!(orders(&s.film_news(at(100))), std::slice::from_ref(&seek));
    // not if the viewer wants to see it
    s.act(Action::Digit(2));
    s.film_news(at(98));
    s.act(Action::Digit(0));
    assert_eq!(orders(&s.film_news(at(101))), []);
    // nor by jumping over it
    s.act(Action::Digit(2));
    assert_eq!(orders(&s.film_news(at(200))), []);
    s.film_news(at(4999));
    assert_eq!(orders(&s.film_news(at(5000)))[0], FilmOrder::Close);
}

#[test]
fn a_film_ends_or_does_not_begin() {
    use crate::films::{News, Note};
    let Some((mut s, ..)) = with_film("ends", Default::default()) else { return };
    s.film_news(opened());
    s.film_news(at(5399));
    // news of another film
    assert_eq!(s.film_news(News::Ended(7)), []);
    let effects = s.film_news(News::Ended(1));
    assert!(matches!(orders(&effects)[..], [FilmOrder::Close, FilmOrder::Note(_, Note::Stopped(0, _))]));

    let Some((mut s, ..)) = with_film("fails", Default::default()) else { return };
    let effects = s.film_news(News::Failed(1, "why".into()));
    assert_eq!(orders(&effects), [FilmOrder::Close]);
    assert_eq!(zapped(&effects), s.current());
    assert!(matches!(s.top(), Some(Content::Told(_))));
}

#[test]
fn a_zap_ends_the_film() {
    let Some((mut s, ..)) = with_film("zap", Default::default()) else { return };
    s.film_news(opened());
    let other = s.channels[1];
    let effects = s.zap_to_channel(other);
    let close = effects.iter().position(|e| *e == Effect::Film(FilmOrder::Close)).unwrap();
    let zap = effects.iter().position(|e| *e == Effect::Zap(other)).unwrap();
    assert!(close < zap && s.film.is_none());
}

#[test]
fn films_are_deleted_after_a_question() {
    let Some(mut s) = state("delete") else { return };
    s.show_films();
    let entry = film("delete", Default::default());
    s.films_found(crate::films::Found::Some(vec![entry.clone()]));
    s.act(Action::Info);
    assert!(matches!(s.top(), Some(Content::FilmAbout(_))));
    s.act(Action::Back);
    s.act(Action::Command("red".into()));
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    s.act(Action::Left);
    assert!(s.act(Action::Confirm).contains(&Effect::DeleteFilm(entry.path)));
    assert!(s.library.is_empty() && matches!(s.top(), Some(Content::Films(_))));
}

// --- what comes from outside ---

fn note(text: &str, popup: bool) -> nn_web::tv::Message {
    nn_web::tv::Message { text: text.into(), popup, timeout: 5, ..Default::default() }
}

/// And what it was answered with.
pub(crate) fn question() -> (nn_web::pairing::Question, Arc<std::sync::Mutex<Vec<bool>>>) {
    use nn_web::pairing::{About, Question};
    let answers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let about = About::Pairing { name: "Phone".into(), client: "192.0.2.5".parse().unwrap(), digits: "1234".into() };
    let told = answers.clone();
    (Question::new(about, move |yes| told.lock().unwrap().push(yes)), answers)
}

#[test]
fn a_question_is_for_the_viewer() {
    let Some(mut s) = state("question") else { return };
    s.act(Action::Confirm);
    let (asked, answers) = question();
    assert!(s.ask_viewer(asked).0);
    // no second one at a time
    let (second, refused) = question();
    assert!(!s.ask_viewer(second).0);
    assert_eq!(*refused.lock().unwrap(), [false]);

    assert!(s.is_for_viewer());
    let text = s.screen_text();
    assert!(text.contains(remote::VIEWER_ONLY) && !text.contains("1234") && !text.contains("Phone"));
    assert_eq!(s.press(352), None);
    assert_eq!(s.select("yes"), Err(remote::VIEWER_ONLY.into()));
    assert_eq!(s.input("yes"), Err(remote::VIEWER_ONLY.into()));
    assert!(answers.lock().unwrap().is_empty());

    // no is what a hasty OK says, and the list below is still there
    s.act(Action::Confirm);
    assert_eq!(*answers.lock().unwrap(), [false]);
    assert!(!s.is_for_viewer() && s.screen_text().starts_with("List: "));

    let (asked, answers) = question();
    s.ask_viewer(asked);
    s.act(Action::Left);
    s.act(Action::Confirm);
    assert_eq!(*answers.lock().unwrap(), [true]);
}

#[test]
fn a_question_goes_by_itself() {
    let Some(mut s) = state("question-time") else { return };
    let (asked, answers) = question();
    s.ask_viewer(asked);
    let end = s.deadline().unwrap();
    s.timeout(end - Duration::from_secs(1));
    assert!(answers.lock().unwrap().is_empty());
    assert_eq!(s.timeout(end), [Effect::Clear]);
    assert_eq!(*answers.lock().unwrap(), [false]);
    assert!(s.is_bare());
}

#[test]
fn notes_lie_below_a_question_and_let_keys_pass() {
    let Some(mut s) = state("notes") else { return };
    let first = s.current();
    s.show_note(&note("Hello", false));
    assert!(s.screen_text().contains("Hello"));
    // it has no answer, so the key is for the TV
    s.act(Action::Down);
    assert_ne!(s.current(), first);
    let (asked, _answers) = question();
    s.ask_viewer(asked);
    s.show_note(&note("Later", true));
    assert!(s.is_for_viewer());
    s.act(Action::Back);
    assert_eq!(s.screen_text().lines().nth(1), Some("Later"));
    assert!(s.select("yes").is_err());
    s.select("ok").unwrap();
    s.act(Action::Back);
    assert!(s.is_bare());
    for n in 0..20 {
        s.show_note(&note(&n.to_string(), false));
    }
    assert!(s.over.len() < 10);
}

#[test]
fn deleting_a_film_is_for_the_viewer() {
    let Some(mut s) = state("delete-question") else { return };
    let screen = s.dialog("Delete?", "Film", [Button::Yes, Button::No].map(|b| choice(&s.texts, b)).to_vec(), 1);
    s.layers.push(Layer {
        content: Content::Ask { screen, order: quick::Order::DeleteFilm("/x".into()), other: None },
        depth: 0,
    });
    assert!(s.is_for_viewer() && !s.screen_text().contains("Film"));
    assert!(s.select("yes").is_err());
}

#[test]
fn the_list_in_words() {
    let Some(mut s) = state("words") else { return };
    assert!(s.screen_text().starts_with("No menu is open; live TV.\nThe OSD is empty.\n"));
    assert_eq!(s.select("1"), Err("no menu or message box is open".into()));
    assert_eq!(s.input("a"), Err("no text input is open".into()));
    s.act(Action::Confirm);
    let text = s.screen_text();
    assert!(text.starts_with("List: ") && text.contains("\n> 1. ") && text.contains(" Two"), "{text}");
    assert_eq!(s.input("a"), Err("this dialog takes no text".into()));
    assert!(s.select("9").unwrap_err().contains("3 entries"));
    assert!(s.select("nothing").unwrap_err().starts_with("no entry"));
    assert!(s.select("t").unwrap_err().starts_with("more than one"));
    assert_eq!(zapped(&s.select("two").unwrap()), Some(s.channels[2]));
    assert!(s.is_bare());
}

#[test]
fn a_menu_and_an_input_in_words() {
    let Some(mut s) = state("menu-words") else { return };
    s.plugin_started();
    let item = |name: &str, kind, value: &str, enabled| Item {
        name: name.into(),
        kind,
        value: value.into(),
        hint: String::new(),
        key: None,
        enabled,
    };
    let items = vec![
        item("Part", ItemKind::Separator, "", true),
        item("First", ItemKind::Forwarder, "a", true),
        item("Second", ItemKind::Forwarder, "", false),
    ];
    let menu = Menu {
        id: 1,
        title: "Things".into(),
        icon: String::new(),
        items,
        selected: Some(1),
        keys: Vec::new(),
        footer: Vec::new(),
    };
    s.show_menu(menu);
    assert_eq!(s.screen_text(), "Menu: Things\n--- Part ---\n> 2. First = a\n  3. Second (not selectable)\n");
    assert!(s.select("second").unwrap_err().contains("cannot be chosen"));
    assert!(s.select("1").unwrap_err().contains("cannot be chosen"));
    let effects = s.select("first").unwrap();
    assert!(effects.iter().any(|effect| matches!(effect, Effect::Answer(_))), "{effects:?}");
    // the plugin works now
    assert!(!s.is_settled());
    assert!(s.select("first").unwrap_err().starts_with("a plugin works"));
}

#[test]
fn zaps_from_outside() {
    let Some(mut s) = state("outside") else { return };
    let (two, three) = (s.channels[1], s.channels[2]);
    let (number, effects) = s.zap_from_outside(two).unwrap();
    assert_eq!((zapped(&effects), s.zapped(number)), (Some(two), Zapped::Waiting));
    s.found(two, TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false)]));
    assert_eq!(s.zapped(number), Zapped::Here);
    let streams = s.streams();
    assert_eq!((streams.video, streams.audio[0].codec, streams.audio[0].selected), ("hevc", "mp2", true));
    let (later, _) = s.zap_from_outside(three).unwrap();
    assert_eq!(s.zapped(number), Zapped::Overtaken);
    s.not_found();
    assert_eq!(s.zapped(later), Zapped::Failed);
    assert!(s.zap_from_outside(ChannelId(1)).is_none());
}

#[test]
fn timers_from_outside() {
    let Some(mut s) = with_timers("outside-timers") else { return };
    let programme = |start| nn_timer::Programme { start, stop: start + 3600, title: "A".into(), ..Default::default() };
    let new = |s: &State, start| nn_timer::NewTimer::recording(s.channels[0], &programme(start), 1_000_000);
    let timer = new(&s, 1_010_000);
    let (id, _) = s.put_timer(timer.clone(), true).unwrap();
    assert_eq!(s.timers().len(), 1);
    let change =
        nn_timer::Change { announce: 0, alarm: 1_010_000, stop: 1_020_000, repeat: timer.repeat, count: 0, dir: None };
    assert!(s.change_timer(id, change, None));
    assert_eq!(s.timers()[0].stop, 1_020_000);
    assert!(s.take_timer(id).is_some() && s.take_timer(id).is_none());
    s.tick(Moment { now: 1_000_000, right: false });
    assert_eq!(s.put_timer(timer, true).unwrap_err(), NoTimer::NoClock);
}

#[test]
fn the_list_of_films_goes_to_the_last_one() {
    use crate::films::Found;
    let info = |title: &str| nn_record::MovieInfo { title: title.into(), ..Default::default() };
    let (first, second) = (film("list-first", info("First")), film("list-second", info("Second")));
    let Some((mut s, path, _)) = with_film("list-last", info("Last")) else { return };
    let chosen = |s: &State| match s.top() {
        Some(Content::Films(list)) => s.library[list.screen.selected()].path.clone(),
        _ => panic!("no list"),
    };
    s.film_news(opened());
    s.act(Action::Stop);
    s.library.clear();
    // it comes with the others, but later
    s.films_found(Found::Some(vec![first.clone()]));
    s.films_found(Found::Some(vec![second, film("list-last", info("Last"))]));
    assert_eq!(chosen(&s).file_name(), path.file_name());
    // now the viewer has gone elsewhere
    s.act(Action::Up);
    let there = chosen(&s);
    s.films_found(Found::Some(vec![first]));
    assert_eq!(chosen(&s), there);
}

#[test]
fn a_jump_shows_where_it_leads() {
    let Some((mut s, path, _)) = with_film("stills", Default::default()) else { return };
    s.film_news(opened());
    s.film_news(at(600));
    let wanted = |effects: &[Effect]| {
        effects.iter().find_map(|effect| if let Effect::Still(wanted) = effect { Some(wanted.clone()) } else { None })
    };
    let image = || Some(nn_ui::Image::new(1, 1, vec![0]));
    let first = wanted(&s.act(Action::Right)).unwrap();
    assert_eq!((first.film, &first.path, first.at.as_secs()), (1, &path, 610));
    assert_eq!(s.still_found(&first, image()), [Effect::Draw]);
    let second = wanted(&s.act(Action::Right)).unwrap();
    assert_eq!(second.at.as_secs(), 630);
    // it is known already
    assert_eq!(wanted(&s.act(Action::Left)), None);
    // the one looked for is still to come
    assert_eq!(wanted(&s.act(Action::Right)), None);
    s.act(Action::Left);
    // back where it began
    assert_eq!(wanted(&s.act(Action::Left)), None);
    // that of another film
    assert!(s.still_found(&crate::stills::Wanted { film: 9, ..second }, image()).is_empty());
    // a film without pictures
    for _ in 0..3 {
        let next = wanted(&s.act(Action::Left)).unwrap();
        s.still_found(&next, None);
    }
    assert_eq!(wanted(&s.act(Action::Left)), None);
    assert!(s.jump_at().unwrap() <= std::time::Instant::now() + Duration::from_millis(750));
}

#[test]
fn a_jump_counts_from_where_the_last_one_led() {
    let info = nn_record::MovieInfo { title: "A film".into(), minutes: 90, ..Default::default() };
    let Some((mut s, ..)) = with_film("jumps", info) else { return };
    s.film_news(opened());
    s.film_news(at(600));
    s.go_to(Duration::from_secs(3000));
    // the player had not got there yet
    s.film_news(at(601));
    assert_eq!(bar(&s).at, "0:50:00");
    s.film_news(at(2998));
    assert_eq!(bar(&s).at, "0:49:58");
    s.film_news(at(3020));
    assert_eq!(bar(&s).at, "0:50:20");
}
