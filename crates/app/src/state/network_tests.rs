use super::scan_tests::{Dir, choose, service_page, tuners};
use super::*;
use crate::network::{Answer as Said, BluetoothJob, Bluetooths, Job, Known, News, Seen, WlanJob};
use nn_dvb::tuners::Delivery;
use nn_net::bluetooth::{Device, Kind};
use nn_net::interfaces::{Interface, Link};
use nn_net::setup::Fixed;
use nn_net::wlan::{Fault, Network};

fn network_page(name: &str) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(Delivery::Dvbs))?;
    s.act(Action::Back);
    choose(&mut s, "mainsettings.head");
    choose(&mut s, "mainsettings.network");
    Some((s, dir))
}

fn job(effects: Vec<Effect>) -> Job {
    let job = effects.into_iter().find_map(|effect| if let Effect::Network(job) = effect { Some(job) } else { None });
    job.expect("nothing is done")
}

fn known(name: &str, address: Option<&str>, can_write: bool) -> Known {
    let interface = Interface {
        name: name.into(),
        index: 1,
        mac: "00:11:22:33:44:55".into(),
        wireless: name == "wlan0",
        link: if address.is_some() { Link::Up } else { Link::NoCable },
        address: address.map(|address| (address.parse().unwrap(), "255.255.255.0".parse().unwrap())),
    };
    Known { interface, setup: None, can_write }
}

fn seen(can_write: bool) -> News {
    News::Seen(Box::new(Seen {
        interfaces: vec![known("eth0", None, can_write), known("wlan0", Some("192.168.1.5"), can_write)],
        default: Some("wlan0".into()),
        gateway: Some("192.168.1.1".parse().unwrap()),
        name_server: Some("192.168.1.2".parse().unwrap()),
        host: "box".into(),
    }))
}

fn address_page(name: &str, can_write: bool) -> Option<(State, Dir)> {
    let (mut s, dir) = network_page(name)?;
    assert_eq!(job(choose(&mut s, "Interface and addresses")), Job::Look);
    s.network_news(seen(can_write));
    Some((s, dir))
}

#[test]
fn addresses_are_set_by_hand() {
    let Some((mut s, _dir)) = address_page("net-hand", true) else { return };
    let text = s.screen_text();
    // the one all goes through, with what it has now
    assert!(text.contains("wlan0 (192.168.1.5)") && text.contains("192.168.1.255"), "{text}");
    assert!(s.select("networkmenu.gateway").is_err());
    choose(&mut s, "networkmenu.dhcp");
    choose(&mut s, "networkmenu.ipaddress");
    s.input("192.168.1.300").unwrap();
    // what is wrong leads back
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Keep(Keeps::Addresses, _))));
    s.select("yes").unwrap();
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    choose(&mut s, "networkmenu.ipaddress");
    s.input("192.168.1.30").unwrap();
    // the other one keeps what it has
    s.act(Action::Back);
    let effects = s.select("yes").unwrap();
    assert!(!effects.contains(&Effect::Scan(super::scan::ScanOrder::Save)));
    let fixed = Fixed {
        address: "192.168.1.30".parse().unwrap(),
        mask: "255.255.255.0".parse().unwrap(),
        gateway: Some("192.168.1.1".parse().unwrap()),
        name_server: Some("192.168.1.2".parse().unwrap()),
    };
    assert_eq!(job(effects), Job::Apply { setups: vec![("wlan0".into(), Some(fixed))], host: None });
    assert!(matches!(s.top(), Some(Content::Busy(..))));
    s.network_news(News::Applied(true));
    assert!(matches!(s.top(), Some(Content::Page { .. })));
}

#[test]
fn addresses_are_left_as_they_were() {
    let Some((mut s, _dir)) = address_page("net-left", true) else { return };
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Page { .. })));
    choose(&mut s, "Interface and addresses");
    s.network_news(seen(true));
    s.act(Action::Left);
    assert!(s.screen_text().contains("= eth0 ("));
    s.act(Action::Back);
    choose(&mut s, "Interface and addresses");
    s.network_news(seen(true));
    assert!(s.screen_text().contains("= wlan0 ("));
    choose(&mut s, "networkmenu.hostname");
    s.input("-no name-").unwrap();
    s.act(Action::MainMenu);
    s.select("cancel").unwrap();
    assert!(matches!(s.top(), Some(Content::Form { .. })));
    s.act(Action::Back);
    assert!(!s.select("no").unwrap().iter().any(|effect| matches!(effect, Effect::Network(_))));
    assert!(matches!(s.top(), Some(Content::Page { .. })));
    // it is forgotten
    choose(&mut s, "Interface and addresses");
    s.network_news(seen(true));
    assert!(s.screen_text().contains("networkmenu.hostname = box"));
}

#[test]
fn others_care_for_the_addresses() {
    let Some((mut s, _dir)) = address_page("net-system", false) else { return };
    assert!(s.screen_text().contains("networkmenu.managed_by_system"));
    assert!(s.select("networkmenu.dhcp").is_err() && s.select("networkmenu.hostname").is_err());
}

#[test]
fn an_answer_that_comes_too_late_opens_nothing() {
    let Some((mut s, _dir)) = network_page("net-late") else { return };
    choose(&mut s, "Interface and addresses");
    s.act(Action::Back);
    let layers = s.layers.len();
    s.network_news(seen(true));
    assert_eq!(s.layers.len(), layers);
}

#[test]
fn a_wlan_with_a_passphrase() {
    let Some((mut s, _dir)) = network_page("net-wlan") else { return };
    assert_eq!(job(choose(&mut s, "networkmenu.wlan")), Job::Wlan(WlanJob::Scan));
    let new = Network::fake("new", "psk", false, false);
    let networks =
        vec![Network::fake("home", "psk", true, true), new.clone(), Network::fake("work", "8021x", false, false)];
    s.network_news(News::Wlan(Some(networks), Ok(())));
    assert!(matches!(s.top(), Some(Content::Form { .. })));
    choose(&mut s, "work");
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    choose(&mut s, "new");
    s.input("short").unwrap();
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    choose(&mut s, "new");
    if let Some(Content::Write { screen, .. }) = s.layers.last_mut().map(|layer| &mut layer.content) {
        screen.set_text("long enough");
    }
    assert!(!s.screen_text().contains("long enough"));
    let effects = s.input("long enough").unwrap();
    assert!(!format!("{effects:?}").contains("long enough"));
    let Job::Wlan(WlanJob::Connect(network, passphrase)) = job(effects) else { panic!() };
    assert_eq!((*network, passphrase.0.as_str()), (new, "long enough"));
    s.network_news(News::Wlan(Some(Vec::new()), Err(Fault::Failed)));
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    // one that hides
    choose(&mut s, "networkmenu.wlan_hidden");
    s.input("secret place").unwrap();
    let effects = s.input("").unwrap();
    assert!(matches!(job(effects), Job::Wlan(WlanJob::ConnectHidden(name, _)) if name == "secret place"));
}

#[test]
fn a_known_wlan_is_forgotten() {
    let Some((mut s, _dir)) = network_page("net-forget") else { return };
    choose(&mut s, "networkmenu.wlan");
    let home = Network::fake("home", "psk", true, true);
    s.network_news(News::Wlan(Some(vec![home.clone()]), Ok(())));
    choose(&mut s, "home");
    choose(&mut s, "networkmenu.wlan_forget");
    let effects = s.select("yes").unwrap();
    assert_eq!(job(effects), Job::Wlan(WlanJob::Forget(Box::new(home))));
    assert!(matches!(s.top(), Some(Content::Form { .. })));
}

#[test]
fn a_device_is_paired() {
    let Some((mut s, _dir)) = network_page("net-pair") else { return };
    choose(&mut s, "networkmenu.bluetooth");
    let device = Device {
        path: "/dev".into(),
        name: "Keys".into(),
        kind: Kind::Keyboard,
        paired: false,
        connected: false,
        signal: None,
    };
    let found = Some(Bluetooths { is_on: true, devices: vec![device.clone()] });
    s.network_news(News::Bluetooth(found.clone(), Ok(())));
    let effects = choose(&mut s, "Keys");
    assert_eq!(job(effects), Job::Bluetooth(BluetoothJob::Pair(Box::new(device))));
    s.network_news(News::Code("123456".into()));
    assert!(s.screen_text().contains("123456"));
    // only the viewer sees the device
    s.network_news(News::Confirm("654321".into()));
    assert!(s.is_for_viewer() && s.select("yes").is_err() && !s.screen_text().contains("654321"));
    s.act(Action::Left);
    assert!(s.act(Action::Confirm).contains(&Effect::PairingAnswer(Said::Same(true))));
    s.network_news(News::Pin);
    let effects = s.act(Action::Back);
    assert_eq!(effects.iter().filter(|e| matches!(e, Effect::PairingAnswer(_))).count(), 1);
    assert!(effects.contains(&Effect::PairingAnswer(Said::Pin(None))));
    s.network_news(News::Pin);
    let effects = s.input("1234").unwrap();
    let answers: Vec<_> = effects.iter().filter(|e| matches!(e, Effect::PairingAnswer(_))).collect();
    assert_eq!(answers, [&Effect::PairingAnswer(Said::Pin(Some("1234".into())))]);
    s.network_news(News::Bluetooth(found, Ok(())));
    assert!(matches!(s.top(), Some(Content::Form { .. })));
}

#[test]
fn the_password_of_the_proxy_is_kept_elsewhere() {
    let Some((mut s, _dir)) = network_page("net-proxy") else { return };
    choose(&mut s, "flashupdate.proxyserver_sep");
    choose(&mut s, "flashupdate.proxypassword");
    let effects = s.input("open sesame").unwrap();
    assert!(!format!("{effects:?}").contains("sesame"));
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Secret("softupdate_proxypassword", text) if text.0 == "open sesame"))
    );
}

#[test]
fn words_about_the_network() {
    let Some((mut s, _dir)) = network_page("net-words") else { return };
    choose(&mut s, "networkmenu.show");
    s.network_news(seen(true));
    let text = s.screen_text();
    assert!(text.contains("eth0: networkmenu.state_no_cable") && text.contains("192.168.1.1"), "{text}");
    s.act(Action::Back);
    assert_eq!(job(choose(&mut s, "networkmenu.test")), Job::Check);
    s.network_news(News::Checked(vec![("networkmenu.gateway", "192.168.1.1".into(), false)]));
    assert!(s.screen_text().contains("192.168.1.1 ping.unreachable"));
}
