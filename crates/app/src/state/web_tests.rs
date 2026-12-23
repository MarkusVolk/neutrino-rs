use super::scan_tests::{Dir, choose, service_page, tuners};
use super::*;
use crate::webserver::{Invitation, Seen, WebJob};
use nn_dvb::tuners::Delivery;
use nn_web::config::Config;
use nn_web::pairing::Device;

fn seen(devices: &[&str]) -> Seen {
    let device = |name: &&str| Device { id: format!("id-{name}"), name: (*name).into(), created: 1, last_used: 2 };
    let config = Config {
        port: 80,
        host: "0.0.0.0".into(),
        https: true,
        https_port: 443,
        password: "geheim".into(),
        ..Config::default()
    };
    Seen { config, devices: devices.iter().map(device).collect() }
}

fn job(effects: &[Effect]) -> Option<&WebJob> {
    effects.iter().find_map(|effect| if let Effect::Web(job) = effect { Some(job) } else { None })
}

fn web_page(name: &str) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(Delivery::Dvbs))?;
    s.act(Action::Back);
    choose(&mut s, "mainsettings.head");
    choose(&mut s, "mainsettings.network");
    assert_eq!(job(&choose(&mut s, "networkmenu.httpd")), Some(&WebJob::Look));
    s.web_seen(seen(&["Phone", "Tablet"]));
    Some((s, dir))
}

#[test]
fn ports_and_passwords() {
    let Some((mut s, _dir)) = web_page("web-ports") else { return };
    assert!(s.select("networkmenu.httpd_pass").is_err());
    choose(&mut s, "networkmenu.httpd_auth");
    assert!(!s.screen_text().contains("geheim"));
    choose(&mut s, "networkmenu.httpd_pass");
    assert!(!s.screen_text().contains("geheim"));
    s.input("new one").unwrap();
    choose(&mut s, "networkmenu.httpd_port");
    s.input("443").unwrap();
    s.act(Action::Back);
    s.select("yes").unwrap();
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    choose(&mut s, "networkmenu.httpd_port");
    s.input("8080").unwrap();
    s.act(Action::Back);
    let effects = s.select("yes").unwrap();
    let Some(WebJob::Save(config)) = job(&effects) else { panic!("{effects:?}") };
    assert_eq!((config.port, config.authenticate, config.password.as_str()), (8080, true, "new one"));
    assert!(matches!(s.top(), Some(Content::Page { .. })));
}

#[test]
fn nothing_changed_is_nothing_to_ask() {
    let Some((mut s, _dir)) = web_page("web-same") else { return };
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Page { .. })));
}

#[test]
fn a_device_is_removed() {
    let Some((mut s, _dir)) = web_page("web-devices") else { return };
    choose(&mut s, "networkmenu.httpd_devices");
    choose(&mut s, "Phone");
    let effects = s.select("yes").unwrap();
    assert_eq!(job(&effects), Some(&WebJob::Remove("id-Phone".into())));
    s.web_seen(seen(&["Tablet"]));
    assert!(!s.screen_text().contains("Phone") && s.screen_text().contains("Tablet"));
    let effects = choose(&mut s, "networkmenu.httpd_devices_remove_all");
    assert_eq!(job(&effects), Some(&WebJob::RemoveAll));
    s.web_seen(seen(&[]));
    assert!(s.screen_text().contains("networkmenu.httpd_devices_none"));
}

#[test]
fn the_code_is_for_the_viewer_alone() {
    let Some((mut s, _dir)) = web_page("web-pair") else { return };
    assert_eq!(job(&choose(&mut s, "networkmenu.httpd_pair")), Some(&WebJob::Pair));
    s.show_invitation(None);
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    let address = "https://192.168.1.5/remote.html?pair=abcdefghjk".to_owned();
    s.show_invitation(Some(Invitation { address, fingerprint: "AA:BB".into() }));
    assert!(s.is_for_viewer() && s.shows_code() && !s.screen_text().contains("abcdefghjk"));
    assert!(s.select("back").is_err());
    let effects = s.device_was_paired();
    assert_eq!(job(&effects), Some(&WebJob::Look));
    assert!(!s.shows_code() && matches!(s.top(), Some(Content::Told(_))));
}
