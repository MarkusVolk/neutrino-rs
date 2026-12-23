use super::shelves::Kind;
use super::tests::{state, zapped};
use super::*;
use nn_dvb::webchannels::WebList;

const SERVICES: &str = r#"<zapit api="4">
  <sat name="East" position="192" diseqc="-1" uncommited="-1">
    <TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
      <S i="0001" n="One HD" t="19"/><S i="0002" n="Two" t="1"/><S i="0003" n="Three" t="1"/>
      <S i="0011" n="Tune" t="2"/><S i="0012" n="Air" t="2"/>
      <S i="0004" n="Gone" t="1" f="2"/><S i="0005" n="Fresh" t="1" f="1"/>
    </TS>
  </sat>
  <sat name="West" position="130" diseqc="-1" uncommited="-1">
    <TS id="0002" on="0002" frq="12000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
      <S i="0006" n="Far" t="1"/>
    </TS>
  </sat>
</zapit>"#;
const PROVIDED: &str = r#"<zapit>
  <Bouquet name="Acme"><S i="1" t="1" on="1" s="192" frq="11000"/><S i="2" t="1" on="1" s="192" frq="11000"/></Bouquet>
  <Bouquet name="Best"><S i="3" t="1" on="1" s="192" frq="11000"/><S i="11" t="1" on="1" s="192" frq="11000"/></Bouquet>
</zapit>"#;
const OWN: &str = r#"<zapit><Bouquet name="Favorites">
  <S i="3" t="1" on="1" s="192" frq="11000"/><S i="1" t="1" on="1" s="192" frq="11000"/>
</Bouquet></zapit>"#;

fn with_bouquets(name: &str) -> Option<State> {
    with_web(name, &[])
}

pub(super) fn with_web(name: &str, web: &[WebList]) -> Option<State> {
    let mut s = state(name)?;
    let dir = std::env::temp_dir().join(format!("nn-shelves-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = [("services.xml", SERVICES), ("bouquets.xml", PROVIDED), ("ubouquets.xml", OWN)];
    files.iter().for_each(|(name, text)| std::fs::write(dir.join(name), text).unwrap());
    let lists = Arc::new(nn_dvb::lists::load_with(&dir, false, web).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
    let reach = Reach::new(nn_dvb::Tuners::default(), lists.clone());
    s.set_lists(lists, reach);
    s.current = 0;
    s.set_home(Kind::Favourites);
    s.start();
    Some(s)
}

fn on(s: &State) -> &str {
    s.current().and_then(|id| s.lists.channel(id)).map_or("", |channel| channel.display_name())
}

fn rows(s: &State) -> Vec<&str> {
    let list = match s.top() {
        Some(Content::Channels) => &s.list,
        Some(Content::Shelves { screen, .. }) => &**screen,
        _ => panic!("no list"),
    };
    list.rows().iter().map(|row| row.name.as_str()).collect()
}

fn run(s: &mut State, name: &str) -> Vec<Effect> {
    s.act(Action::Command(name.into()))
}

/// GUI-LIVE-03, 04
#[test]
fn zapping_stays_in_the_bouquet_or_goes_on() {
    let Some(mut s) = with_bouquets("zap-cycle") else { return };
    let round = |s: &mut State| -> Vec<String> {
        (0..4)
            .map(|_| {
                s.act(Action::Up);
                on(s).to_owned()
            })
            .collect()
    };
    assert_eq!(on(&s), "Three");
    assert_eq!(round(&mut s), ["One HD", "Three", "One HD", "Three"]);
    s.set_home(Kind::Providers);
    s.settings.set(table::ZAP_CYCLE, false);
    // from Best into the channels no provider has, and around to Acme
    assert_eq!(round(&mut s), ["Far", "Fresh", "One HD", "Two"]);
    s.act(Action::Down);
    s.act(Action::Down);
    assert_eq!(on(&s), "Fresh");
}

/// GUI-CHAN-11, 15, 16, 17, 22, 27, GUI-BOUQ-03, 04, 06
#[test]
fn the_list_shows_one_bouquet() {
    let Some(mut s) = with_bouquets("shelves") else { return };
    s.act(Action::Confirm);
    assert_eq!((s.list.title(), rows(&s)), ("favorites.bouquetname", vec!["Three", "One HD"]));
    // the favourites keep their order
    assert!(run(&mut s, "green").is_empty());
    run(&mut s, "yellow");
    assert_eq!(rows(&s), ["favorites.bouquetname"]);
    s.act(Action::Right);
    assert_eq!(rows(&s), ["Acme", "Best", "bouquetname.other"]);
    s.act(Action::Right);
    assert_eq!(rows(&s), ["West", "East"]);
    run(&mut s, "blue");
    assert_eq!(rows(&s), ["channellist.head", "bouquetname.new", "bouquetname.removed"]);
    // as it was
    s.act(Action::Back);
    assert_eq!(rows(&s), ["Three", "One HD"]);
    run(&mut s, "yellow");
    run(&mut s, "blue");
    s.act(Action::Confirm);
    assert_eq!(rows(&s), ["Far", "Fresh", "One HD", "Three", "Two"]);
    assert_eq!(s.list.selected(), 3);
    s.act(Action::Right);
    assert_eq!(rows(&s), ["Fresh"]);
    s.act(Action::Right);
    assert_eq!(rows(&s), ["Gone"]);
    s.act(Action::Right);
    run(&mut s, "green");
    run(&mut s, "green");
    assert_eq!(rows(&s), ["Far", "Fresh", "One HD", "Three", "Two"], "by satellite");
    run(&mut s, "green");
    assert_eq!(rows(&s), ["Three", "One HD", "Two", "Far", "Fresh"], "by number");
    // nothing is kept without a zap
    s.act(Action::Back);
    s.act(Action::Confirm);
    assert_eq!(rows(&s), ["Three", "One HD"]);
    run(&mut s, "satellites");
    s.act(Action::Up);
    s.act(Action::Confirm);
    assert_eq!(rows(&s), ["Far"]);
    assert!(zapped(&s.act(Action::Confirm)).is_some());
    assert_eq!((on(&s), s.home.kind, s.settings.get(table::CHANNEL_MODE)), ("Far", Kind::Satellites, 3));
}

/// GUI-CHAN-20, 21, 25
#[test]
fn keys_in_the_list() {
    let Some(mut s) = with_bouquets("list-keys") else { return };
    s.set_home(Kind::All);
    s.act(Action::Confirm);
    run(&mut s, "blue");
    assert!(s.list.title().ends_with(" - infoviewer.next"), "{}", s.list.title());
    run(&mut s, "blue");
    assert!(s.list.title().ends_with(" - channellist.primetime"));
    s.act(Action::Back);
    s.act(Action::Confirm);
    assert_eq!(s.list.title(), "channellist.head");
    s.settings.set(table::SMS_CHANNEL, true);
    let mut jump = |digit| {
        s.act(Action::Digit(digit));
        rows(&s)[s.list.selected()].to_owned()
    };
    assert_eq!([jump(8), jump(8), jump(3), jump(3), jump(6)], ["Two", "Three", "Far", "Fresh", "One HD"]);
    s.settings.set(table::SMS_CHANNEL, false);
    s.act(Action::Digit(2));
    assert!(s.info_shown() && s.picked_number().is_some());
}

/// GUI-LIVE-22, GUI-RADIO-01, 03
#[test]
fn radio_and_back() {
    let Some(mut s) = with_bouquets("radio") else { return };
    s.act(Action::Up);
    let television = s.current();
    s.act(Action::Confirm);
    let effects = run(&mut s, "radio");
    assert!(s.is_radio() && zapped(&effects) == s.current());
    assert!(!matches!(s.top(), Some(Content::Channels)));
    // no provider has this one, and there are no favourites
    assert_eq!((on(&s), s.home.kind), ("Tune", Kind::Providers));
    assert_eq!(s.mode(), nn_web::tv::Mode::Radio);
    s.set_home(Kind::All);
    s.act(Action::Down);
    assert_eq!(on(&s), "Air");
    let air = s.current().unwrap();
    // back to the channels that were on
    assert_eq!(zapped(&run(&mut s, "television")), television);
    assert!(!s.is_radio());
    s.set_radio(true);
    assert_eq!(s.current(), Some(air));
    s.history.keep();
    // a channel of the other mode brings its mode along
    let two = s.lists.find("Two").unwrap().id;
    assert_eq!(zapped(&s.zap_to_channel(two)), Some(two));
    assert!(!s.is_radio() && s.current() == Some(two));
    s.history.keep();
    // the channel before was radio
    s.act(Action::Digit(0));
    assert!(s.is_radio());
}

#[test]
fn radio_without_channels_is_told() {
    let Some(mut s) = state("no-radio") else { return };
    s.start();
    assert_eq!(zapped(&s.set_radio(true)), None);
    assert!(!s.is_radio() && matches!(s.top(), Some(Content::Told(_))));
}

/// GUI-SET-35, 36
#[test]
fn a_channel_to_start_with() {
    use super::scan_tests::{choose, place};
    let Some(mut s) = with_bouquets("start-channel") else { return };
    s.act(Action::MainMenu);
    choose(&mut s, "mainsettings.head");
    choose(&mut s, "zapitsetup.head");
    let of = |s: &State| {
        let items = super::setup::menu_of(s.top().unwrap()).unwrap().items();
        let item = &items[place(s, "zapitsetup.last_tv")];
        (item.disabled, item.value.clone())
    };
    assert_eq!(of(&s), (true, String::new()));
    s.set_number(table::USELASTCHANNEL.info(), 0);
    choose(&mut s, "zapitsetup.last_tv");
    choose(&mut s, "Acme");
    choose(&mut s, "Two");
    assert_eq!(of(&s), (false, "Two".to_owned()));
    assert_eq!(s.settings.get(table::STARTCHANNELTV_ID) as u64, s.lists.find("Two").unwrap().id.0);
}
