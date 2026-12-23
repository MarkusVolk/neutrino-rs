use super::menus::HEAD;
use super::scan::ScanOrder;
use super::setup::{Does, menu_of, menu_of_mut};
use super::tests::state;
use super::walk::Walk;
use super::*;
use crate::tuner::Reach;
use nn_dvb::frontend::Signal;
use nn_dvb::sources::Kind;
use nn_dvb::tuners::{Deliveries, Delivery, SatelliteSetup, Tuner, Tuners};
use nn_dvb::{FrontendConfig, Options};
use nn_scan::{Counts, End, Message};
use nn_timer::Target;

const SATELLITES: &str = r#"<?xml version="1.0"?>
<satellites>
  <sat name="West" position="-300"/>
  <sat name="East" position="192">
    <transponder frequency="12000000" symbol_rate="27500000" polarization="1" fec_inner="3" system="0"/>
    <transponder frequency="10800000" symbol_rate="22000000" polarization="0" fec_inner="3" system="0"/>
  </sat>
  <sat name="Not set up" position="130"/>
</satellites>"#;

/// Gone at the end.
pub(super) struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn tuners(delivery: Delivery) -> Tuners {
    let setup = SatelliteSetup { configured: true, ..Default::default() };
    let satellites = if delivery == Delivery::Dvbs { [(192, setup), (-300, setup)].into() } else { Default::default() };
    let config = FrontendConfig { satellites, ..Default::default() };
    let tuner = Tuner { id: TunerId::default(), deliveries: Deliveries::from_iter([delivery]), config };
    Tuners { list: vec![tuner], one_channel_each: false }
}

/// On the first page of the search.
pub(super) fn bench(name: &str, delivery: Delivery) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(delivery))?;
    choose(&mut s, "servicemenu.scants");
    Some((s, dir))
}

pub(super) fn service_page(name: &str, tuners: Tuners) -> Option<(State, Dir)> {
    let mut s = state(name)?;
    let dir = Dir(std::env::temp_dir().join(format!("nn-pages-{}-{name}", std::process::id())));
    std::fs::create_dir_all(dir.0.join("zapit")).unwrap();
    std::fs::write(dir.0.join("satellites.xml"), SATELLITES).unwrap();
    std::fs::write(dir.0.join("cables.xml"), "<cables><cable name=\"Net\" nid=\"7\"/></cables>").unwrap();
    s.set_config_dir(dir.0.clone());
    let reach = Reach::new(tuners, s.lists.clone());
    s.set_schedule(Schedule::new(&s.settings, &dir.0, reach).unwrap());
    s.tick(Moment { now: 1_000_000, right: true });
    s.start();
    s.act(Action::MainMenu);
    choose(&mut s, "servicemenu.head");
    Some((s, dir))
}

pub(super) fn place(s: &State, entry: &str) -> usize {
    let items = menu_of(s.top().unwrap()).unwrap().items();
    items.iter().position(|item| item.name == entry).unwrap_or_else(|| panic!("no {entry} in {items:?}"))
}

pub(super) fn mark(s: &mut State, entry: &str) -> bool {
    let at = place(s, entry);
    menu_of_mut(&mut s.layers.last_mut().unwrap().content).unwrap().choose(at)
}

pub(super) fn choose(s: &mut State, entry: &str) -> Vec<Effect> {
    assert!(mark(s, entry), "{entry}");
    s.act(Action::Confirm)
}

pub(super) fn value(s: &State, entry: &str) -> String {
    menu_of(s.top().unwrap()).unwrap().items()[place(s, entry)].value.clone()
}

pub(super) fn typed(s: &mut State, text: &str) {
    let Some(Content::Number { screen, .. }) = s.layers.last_mut().map(|layer| &mut layer.content) else {
        panic!("no input")
    };
    screen.set_text(text);
    s.choose(0);
}

fn told(s: &State) -> (String, String) {
    let screen = s.layers.iter().find_map(|layer| match &layer.content {
        Content::Scanning(screen) => Some(screen),
        _ => None,
    });
    let screen = screen.expect("no window");
    (screen.title().to_owned(), screen.text())
}

fn is_zapped(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| matches!(effect, Effect::Zap(_)))
}

fn finished(end: End) -> Message {
    Message::Finished { end, counts: Counts { tv: 3, radio: 1, ..Default::default() } }
}

const AUTO: &str = "satsetup.auto_scan";
const MANUAL: &str = "satsetup.manual_scan";
const START: &str = "scants.startnow";

/// GUI-SCAN-31, GUI-SCAN-32, GUI-SCAN-33
#[test]
fn the_page_follows_the_tuners() {
    let Some((mut s, dir)) = bench("scan-page", Delivery::Dvbs) else { return };
    for entry in [AUTO, "satsetup.auto_scan_all", MANUAL, "zapit.scantype", "scants.bouquet"] {
        place(&s, entry);
    }
    let names = |s: &State| -> Vec<String> {
        menu_of(s.top().unwrap()).unwrap().items().iter().map(|item| item.name.clone()).collect()
    };
    assert!(!names(&s).iter().any(|name| name == "extra.zapit_fe_timeout" || name == "satsetup.cable"));
    // more than two values open a list
    choose(&mut s, "scants.bouquet");
    assert_eq!(choose(&mut s, "scants.bouquet_leave"), [Effect::Draw, Effect::Draw]);
    assert_eq!(value(&s, "scants.bouquet"), "scants.bouquet_leave");
    mark(&mut s, "scants.bouquet_writenames");
    s.act(Action::Right);
    assert_eq!(value(&s, "scants.bouquet_writenames"), "scants.bouquet_writenames_never");
    // it is kept when the pages are left
    assert!(s.act(Action::MainMenu).contains(&Effect::Scan(ScanOrder::Save)));
    let changed = s.save_scan().unwrap().unwrap();
    assert!(changed.names && changed.options.write_names == 0);
    assert!(std::fs::read_to_string(dir.0.join("scan.conf")).unwrap().contains("bouquetMode=2"));

    let Some((s, _dir)) = bench("scan-cable", Delivery::Cable) else { return };
    let all = names(&s);
    assert!(["satsetup.cable", "extra.zapit_fe_timeout"].iter().all(|entry| all.iter().any(|name| name == entry)));
}

/// GUI-SCAN-35
#[test]
fn several_satellites() {
    let Some((mut s, _dir)) = bench("scan-several", Delivery::Dvbs) else { return };
    choose(&mut s, "satsetup.auto_scan_all");
    assert!(!mark(&mut s, START), "nothing is chosen yet");
    choose(&mut s, "satsetup.select_sat");
    assert_eq!(menu_of(s.top().unwrap()).unwrap().items().len(), HEAD + 2);
    choose(&mut s, "West");
    assert_eq!((value(&s, "West").as_str(), value(&s, "East").as_str()), ("options.on", "options.off"));
    s.act(Action::Back);
    let effects = choose(&mut s, START);
    let order = |order| effects.iter().position(|effect| *effect == Effect::Scan(order)).unwrap();
    let left = effects.iter().position(|effect| *effect == Effect::LeaveLive).unwrap();
    assert!(order(ScanOrder::Save) < order(ScanOrder::Start) && left < order(ScanOrder::Start));
    let request = s.scan_request().unwrap().unwrap();
    assert_eq!(request.targets.iter().map(|t| t.source.name.as_str()).collect::<Vec<_>>(), ["West"]);
    assert!(s.is_whole_scan());
    // the setup of the tuners has the choice
    let changed = s.save_scan().unwrap().unwrap();
    assert_eq!(changed.tuners.list[0].config.satellites[&-300].in_scan, 1);
}

/// GUI-SCAN-36, GUI-SCAN-37, GUI-SCAN-38
#[test]
fn a_transponder_by_hand() {
    let Some((mut s, _dir)) = bench("scan-manual", Delivery::Dvbs) else { return };
    choose(&mut s, MANUAL);
    // where the channel is
    assert_eq!((value(&s, "satsetup.satellite").as_str(), value(&s, "extra.tp_freq").as_str()), ("East", "11000000"));
    assert!(!mark(&mut s, "extra.tp_plm"), "only with a stream");
    // the known ones by frequency, with those of the channel lists
    choose(&mut s, "scants.select_tp");
    choose(&mut s, "12000 V 27500 DVB-S");
    assert_eq!(
        (value(&s, "extra.tp_freq").as_str(), value(&s, "extra.tp_pol").as_str()),
        ("12000000", "extra.tp_pol_v")
    );
    choose(&mut s, "extra.tp_freq");
    typed(&mut s, "no number");
    assert_eq!(value(&s, "extra.tp_freq"), "12000000");
    choose(&mut s, "extra.tp_freq");
    typed(&mut s, "11500000");
    assert_eq!((value(&s, "extra.tp_freq").as_str(), value(&s, "scants.select_tp").as_str()), ("11500000", ""));
    choose(&mut s, "extra.tp_delsys");
    choose(&mut s, "extra.tp_pli");
    typed(&mut s, "5");
    assert!(mark(&mut s, "extra.tp_plm"));
    choose(&mut s, START);
    let request = s.scan_request().unwrap().unwrap();
    let Some(nn_dvb::lists::Tuning::Satellite(tuning)) = &request.targets[0].only else { panic!("no transponder") };
    assert_eq!((tuning.frequency, tuning.stream.map(|stream| stream.id)), (11_500_000, Some(5)));
    assert!(!request.network && !s.is_whole_scan());
}

/// GUI-SCAN-43, GUI-SCAN-44, GUI-SCAN-46, GUI-SCAN-47
#[test]
fn a_search_from_start_to_end() {
    let Some((mut s, _dir)) = bench("scan-run", Delivery::Dvbs) else { return };
    choose(&mut s, AUTO);
    choose(&mut s, START);
    assert!(s.is_scanning() && s.is_playing());
    s.scan_message(Message::Satellite { name: "East".into(), position: 192 });
    s.scan_message(Message::Signal(Signal { locked: true, strength: 0xffff, snr: 0x8000, snr_db: Some(9.5) }));
    let counts = Counts { tv: 2, ..Default::default() };
    let (provider, name) = ("Someone".to_owned(), "News".to_owned());
    s.scan_message(Message::Channel { provider, name, family: nn_dvb::si::Family::Tv, counts });
    let (title, text) = told(&s);
    assert_eq!(title, "scants.head");
    for part in ["East", "Someone", "News", "scants.numberoftvservices: 2", "100 %", "dB"] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert_eq!(s.act(Action::VolumeUp), [Effect::Volume(s.volume)]);
    assert!(s.act(Action::Confirm).is_empty());
    // No is chosen, and it goes on
    s.act(Action::Back);
    s.act(Action::Confirm);
    assert!(matches!(s.top(), Some(Content::Scanning(_))));
    s.act(Action::Back);
    assert_eq!(s.choose(0).last(), Some(&Effect::Scan(ScanOrder::Abort)));
    // one that is open at the end has nothing left to ask
    s.act(Action::Back);
    let effects = s.scan_message(finished(End::Aborted));
    assert!(!is_zapped(&effects) && matches!(s.top(), Some(Content::Scanning(_))));
    assert_eq!(told(&s).0, "scants.canceled");
    assert!(!s.is_scanning());
    assert!(is_zapped(&s.act(Action::Confirm)));
    place(&s, START);
}

#[test]
fn what_comes_meanwhile_waits_for_the_end() {
    let Some((mut s, _dir)) = bench("scan-later", Delivery::Dvbs) else { return };
    choose(&mut s, AUTO);
    choose(&mut s, START);
    let two = s.channels[1];
    let (number, effects) = s.zap_from_outside(two).unwrap();
    assert_eq!(effects, [Effect::Scan(ScanOrder::Abort)]);
    let effects = s.scan_message(finished(End::Aborted));
    assert!(effects.contains(&Effect::Zap(two)));
    assert!(s.scanning.is_none() && s.current() == Some(two) && s.zapped(number) == remote::Zapped::Waiting);

    choose(&mut s, START);
    let target = Target { channel: two, ..Default::default() };
    assert_eq!(s.start_recording(5, target), [Effect::Scan(ScanOrder::Abort)]);
    assert!(s.scan_message(finished(End::Aborted)).contains(&Effect::Record(5, two)));
    // a recording has the tuner now
    s.act(Action::Back);
    assert!(!mark(&mut s, START));

    let Some((mut s, _dir)) = bench("scan-standby", Delivery::Dvbs) else { return };
    choose(&mut s, AUTO);
    choose(&mut s, START);
    s.act(Action::Standby);
    assert!(!s.is_in_standby());
    s.scan_message(finished(End::Aborted));
    assert!(s.is_in_standby() && s.layers.is_empty() && s.scanning.is_none());
}

/// GUI-SCAN-49, GUI-SCAN-50
#[test]
fn the_signal_of_one_after_the_other() {
    let Some((mut s, _dir)) = bench("scan-test", Delivery::Dvbs) else { return };
    choose(&mut s, MANUAL);
    assert_eq!(choose(&mut s, "scants.test").last(), Some(&Effect::Scan(ScanOrder::Watch)));
    let watched = |s: &State| s.watched().unwrap().tuning.freq_id();
    assert_eq!(watched(&s), 11_000);
    s.act(Action::Up);
    assert_eq!(watched(&s), 12_000);
    assert!(s.act(Action::Right).is_empty(), "there is none above it");
    s.act(Action::Down);
    s.act(Action::Left);
    assert_eq!(watched(&s), 10_800);
    let effects = s.act(Action::Confirm);
    assert!(effects.contains(&Effect::Scan(ScanOrder::Leave)) && is_zapped(&effects));
    // the page has what was set there
    assert_eq!(value(&s, "extra.tp_freq"), "11000000");
}

/// GUI-SCAN-39, GUI-SCAN-41
#[test]
fn the_numbers_of_a_cable_provider() {
    let Some((mut s, _dir)) = bench("scan-numbers", Delivery::Cable) else { return };
    choose(&mut s, "satsetup.cable");
    assert_eq!(value(&s, "satsetup.cable_nid"), "7");
    assert!(!mark(&mut s, "satsetup.logical_numbers"));
    s.settings.set(table::KEEP_CHANNEL_NUMBERS, true);
    s.renew_forms(false);
    choose(&mut s, "satsetup.logical_numbers");
    assert!(mark(&mut s, "satsetup.logical_hd"));
    choose(&mut s, START);
    let request = s.scan_request().unwrap().unwrap();
    assert!(request.network && request.logical_numbers == Some(true));
    assert_eq!((request.cable_network, request.targets[0].source.kind), (Some(7), Kind::Cable));
}

#[test]
fn clients_set_values_by_name() {
    let Some((mut s, _dir)) = bench("scan-walk", Delivery::Dvbs) else { return };
    s.act(Action::MainMenu);
    let walk = |path: &[&str], set: Option<&str>| Walk {
        path: path.iter().map(|&entry| entry.to_owned()).collect(),
        set: set.map(str::to_owned),
        leave: false,
        here: false,
        visible: true,
    };
    let path = ["servicemenu.head", "servicemenu.scants", MANUAL, "extra.tp_rate"];
    assert_eq!(s.walk(&walk(&path, Some("22000"))).0.unwrap(), "extra.tp_rate = 22000");
    assert!(s.walk(&walk(&path, Some("fast"))).0.unwrap_err().contains("0 to 99999999"));
    assert!(s.walk(&walk(&path[..3], None)).0.unwrap().contains("extra.tp_pol: extra.tp_pol_h, extra.tp_pol_v"));
    assert!(matches!(s.form_line(HEAD).unwrap().1, Does::Value(..)));
    // the same with nothing to be seen
    s.act(Action::MainMenu);
    let unseen = |path: &[&str], set| Walk { visible: false, ..walk(path, set) };
    assert_eq!(s.walk(&unseen(&path, Some("27500"))).0.unwrap(), "extra.tp_rate = 27500");
    assert!(s.layers.is_empty());
    let start = ["servicemenu.head", "servicemenu.scants", MANUAL, START];
    assert!(s.walk(&unseen(&start, None)).0.is_err() && !s.is_scanning());
}

#[test]
fn nothing_changed_is_nothing_to_write() {
    let Some((mut s, dir)) = bench("scan-same", Delivery::Dvbs) else { return };
    assert!(s.save_scan().unwrap().is_none());
    assert_eq!(Options::load(&dir.0.join("zapit")).unwrap(), Options::default());
}

/// GUI-SCAN-17 to GUI-SCAN-30
#[test]
fn the_dish_is_turned_by_hand() {
    use nn_scan::{Aim, Motor};
    let Some((mut s, _dir)) = bench("scan-dish", Delivery::Dvbs) else { return };
    choose(&mut s, MANUAL);
    assert_eq!(choose(&mut s, "Satellite finder").last(), Some(&Effect::Draw));
    let aim = |effects: Vec<Effect>| {
        effects.into_iter().find_map(|effect| match effect {
            Effect::Scan(ScanOrder::Aim(aim)) => Some(aim),
            _ => None,
        })
    };
    let blue = || Action::Command("blue".into());
    assert_eq!(aim(s.act(Action::Digit(6))), None);
    assert_eq!(aim(s.act(Action::Left)), Some(Aim::Motor(Motor::Steps(true, 2))));
    s.act(blue());
    assert_eq!(aim(s.act(Action::Right)), Some(Aim::ToBest(false)));
    s.act(blue());
    assert_eq!(aim(s.act(Action::Right)), Some(Aim::Motor(Motor::Drive(false))));
    assert_eq!(aim(s.act(Action::Command("red".into()))), Some(Aim::Motor(Motor::Stop)));
    s.act(blue());
    assert_eq!(aim(s.act(Action::Digit(3))), Some(Aim::DriveFor(false, Duration::from_millis(20))));
    s.act(Action::Up);
    assert_eq!(aim(s.act(Action::Digit(7))), Some(Aim::Motor(Motor::Turn(2))));

    // the list has what no key does
    s.act(Action::Confirm);
    assert_eq!(aim(choose(&mut s, "Set the west limit here")), Some(Aim::Motor(Motor::Limit(true))));
    assert!(matches!(s.top(), Some(Content::Scanning(_))));

    // the number of another satellite is not taken without a question
    let setup = s.setup.as_mut().unwrap();
    setup.tuners.list[0]
        .config
        .satellites
        .insert(130, SatelliteSetup { configured: true, motor: 2, ..Default::default() });
    assert_eq!(aim(s.act(Action::Digit(5))), None);
    s.act(Action::Left);
    assert_eq!(aim(s.act(Action::Confirm)), Some(Aim::Motor(Motor::Store(2))));

    assert!(s.act(Action::Back).contains(&Effect::Scan(ScanOrder::Leave)));
    assert!(matches!(s.top(), Some(Content::Form { .. })) && s.scanning.is_none());
}
