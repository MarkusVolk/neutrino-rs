use super::scan::ScanOrder;
use super::scan_tests::{Dir, choose, mark, place, service_page, tuners, typed, value};
use super::setup::{Does, menu_of};
use super::*;
use nn_dvb::tuners::{Delivery, Diseqc, Mode, Tuner, Tuners};

const FIRST: TunerId = TunerId { adapter: 0, number: 0 };
const SECOND: TunerId = TunerId { adapter: 0, number: 1 };

/// Two equal tuners, on the page that lists them.
fn bench(name: &str) -> Option<(State, Dir)> {
    let mut two = tuners(Delivery::Dvbs);
    let second = Tuner { id: SECOND, ..two.list[0].clone() };
    two.list.push(second);
    page(name, two)
}

fn page(name: &str, tuners: Tuners) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners)?;
    choose(&mut s, "satsetup.fe_setup");
    Some((s, dir))
}

fn set(s: &mut State, entry: &str, to: &str) {
    choose(s, entry);
    choose(s, to);
}

fn config(s: &State, id: TunerId) -> &nn_dvb::FrontendConfig {
    &s.setup.as_ref().unwrap().tuners.get(id).unwrap().config
}

/// GUI-SCAN-01, GUI-SCAN-05, GUI-SCAN-06, GUI-SCAN-07, GUI-SCAN-10
#[test]
fn a_tuner_linked_to_another() {
    let Some((mut s, _dir)) = bench("tuner-link") else { return };
    assert_eq!(value(&s, "satsetup.fe_tuner 1"), "satsetup.fe_mode_independent");
    choose(&mut s, "satsetup.fe_tuner 2");
    choose(&mut s, "satsetup.fe_mode");
    let offered = |s: &State| menu_of(s.top().unwrap()).unwrap().items().iter().any(|i| i.name.ends_with("_loop"));
    assert!(!offered(&s), "there is no master yet");
    s.act(Action::Back);
    s.act(Action::Back);
    choose(&mut s, "satsetup.fe_tuner 1");
    set(&mut s, "satsetup.fe_mode", "satsetup.fe_mode_master");
    set(&mut s, "satsetup.diseqc", "satsetup.diseqc10");
    s.act(Action::Back);
    choose(&mut s, "satsetup.fe_tuner 2");
    set(&mut s, "satsetup.fe_mode", "satsetup.fe_mode_link_twin");
    assert_eq!((config(&s, SECOND).mode, config(&s, SECOND).diseqc), (Mode::Twin(0), Diseqc::V1_0));
    assert_eq!(value(&s, "satsetup.fe_mode_master"), "satsetup.fe_tuner 1");
    assert!(!mark(&mut s, "satsetup.select_sat") && mark(&mut s, "satsetup.diseqc"));
    // the master's or one cable for several
    choose(&mut s, "satsetup.diseqc");
    assert_eq!(config(&s, SECOND).diseqc, Diseqc::Unicable);
    set(&mut s, "satsetup.fe_mode", "satsetup.fe_mode_link_loop");
    assert!(!mark(&mut s, "satsetup.diseqc"));
    assert_eq!(config(&s, SECOND).diseqc, Diseqc::V1_0);
    s.act(Action::Back);
    choose(&mut s, "satsetup.fe_tuner 1");
    assert!(!mark(&mut s, "satsetup.fe_mode"), "somebody is linked to it");
    assert!(s.act(Action::MainMenu).contains(&Effect::Scan(ScanOrder::Save)));
    let changed = s.save_scan().unwrap().unwrap();
    assert!(changed.antenna && s.may_tune_again());
}

/// GUI-SCAN-09, GUI-SCAN-11, GUI-SCAN-12, GUI-SCAN-13, GUI-SCAN-14
#[test]
fn satellites_and_switches() {
    let Some((mut s, _dir)) = bench("tuner-switch") else { return };
    choose(&mut s, "satsetup.fe_tuner 1");
    assert_eq!(value(&s, "satsetup.select_sat"), "2/3");
    choose(&mut s, "satsetup.select_sat");
    choose(&mut s, "Not set up");
    s.act(Action::Back);
    assert_eq!(value(&s, "satsetup.select_sat"), "3/3");
    assert!(!mark(&mut s, "satsetup.diseqcrepeat") && !mark(&mut s, "satsetup.diseqc_order"));
    set(&mut s, "satsetup.diseqc", "satsetup.diseqc_advanced");
    assert!(mark(&mut s, "satsetup.diseqcrepeat") && mark(&mut s, "satsetup.diseqc_order"));
    assert!(!mark(&mut s, "satsetup.uni_settings"));
    choose(&mut s, "satsetup.sat_setup");
    choose(&mut s, "Not set up");
    assert!(!mark(&mut s, "satsetup.diseqc_input"));
    set(&mut s, "satsetup.comm_input", "3");
    set(&mut s, "satsetup.motor_pos", "7");
    choose(&mut s, "satsetup.lofl");
    typed(&mut s, "9760");
    let setup = config(&s, FIRST).satellites[&130];
    assert_eq!((setup.committed, setup.uncommitted, setup.motor, setup.lnb.low), (Some(2), None, 7, 9760));
    // the other tuner has its own
    assert!(!config(&s, SECOND).satellites.contains_key(&130));
}

/// GUI-SCAN-14, GUI-SCAN-15
#[test]
fn one_cable_for_several() {
    let Some((mut s, _dir)) = bench("tuner-unicable") else { return };
    choose(&mut s, "satsetup.fe_tuner 2");
    set(&mut s, "satsetup.diseqc", "satsetup.unicable2");
    choose(&mut s, "satsetup.uni_settings");
    set(&mut s, "unicable.scr", "31");
    choose(&mut s, "unicable.freq");
    typed(&mut s, "1420");
    let unicable = config(&s, SECOND).unicable;
    assert_eq!((unicable.slot, unicable.frequency), (31, 1420));
    s.act(Action::Back);
    choose(&mut s, "satsetup.sat_setup");
    choose(&mut s, "East");
    set(&mut s, "unicable.lnb", "3");
    assert_eq!(config(&s, SECOND).satellites[&192].input, Some(3));
}

/// GUI-SCAN-04, GUI-SCAN-16
#[test]
fn where_the_dish_stands() {
    let Some((mut s, dir)) = bench("tuner-site") else { return };
    choose(&mut s, "satsetup.extended_motor");
    choose(&mut s, "extra.latitude");
    typed(&mut s, "52,25");
    choose(&mut s, "extra.ladirection");
    choose(&mut s, "extra.longitude");
    typed(&mut s, "200");
    let shown = [value(&s, "extra.latitude"), value(&s, "extra.ladirection"), value(&s, "extra.longitude")];
    assert_eq!(shown, ["52.250000", "extra.south", "0.000000"]);
    let changed = s.save_scan().unwrap().unwrap();
    assert_eq!(changed.options.site.latitude, -52.25);
    assert_eq!(changed.tuners.list[1].config.site, changed.options.site);
    changed.options.save(&dir.0.join("zapit")).unwrap();
    assert_eq!(nn_dvb::Options::load(&dir.0.join("zapit")).unwrap(), changed.options);

    s.act(Action::Back);
    choose(&mut s, "satsetup.fe_tuner 1");
    choose(&mut s, "satsetup.extended_motor");
    assert_eq!(value(&s, "extra.zapit_motor_speed"), "1unit.decimal8°/unit.short.second");
}

/// GUI-SCAN-02, GUI-SCAN-07
#[test]
fn nothing_to_set_while_recording() {
    let Some((mut s, _dir)) = page("tuner-taken", tuners(Delivery::Dvbs)) else { return };
    choose(&mut s, "satsetup.fe_tuner 1");
    assert!(!mark(&mut s, "satsetup.fe_mode"), "the only one stays on");
    s.act(Action::Back);
    let channel = s.channels[0];
    s.start_recording(3, nn_timer::Target { channel, ..Default::default() });
    s.renew_forms(false);
    assert!(!mark(&mut s, "satsetup.fe_tuner 1") && !s.may_tune_again());
    assert!(matches!(s.form_line(place(&s, "extra.zapit_fe_timeout")).unwrap().1, Does::Value(..)));
}
