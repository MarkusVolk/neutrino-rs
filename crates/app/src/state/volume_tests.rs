use super::scan_tests::{Dir, choose, service_page, tuners};
use super::*;
use crate::network::{Job, News, VolumeJob};
use nn_config::lists::ShareKind;
use nn_dvb::tuners::Delivery;
use nn_net::hosts::Host;
use nn_net::mount::Fault;
use nn_web::tv::Mount;

fn volume_page(name: &str) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(Delivery::Dvbs))?;
    s.act(Action::Back);
    choose(&mut s, "mainsettings.head");
    choose(&mut s, "mainsettings.network");
    assert!(matches!(job(choose(&mut s, "networkmenu.mount")), VolumeJob::Look));
    s.network_news(News::Mounts(Vec::new()));
    s.select("1").unwrap();
    Some((s, dir))
}

fn job(effects: Vec<Effect>) -> VolumeJob {
    let job =
        effects.into_iter().find_map(|e| if let Effect::Network(Job::Volume(job)) = e { Some(job) } else { None });
    job.expect("nothing is done")
}

fn mounted(device: &str, point: &str) -> Mount {
    Mount { device: device.into(), point: point.into(), kind: "cifs".into(), is_known: false }
}

#[test]
fn a_server_is_found_and_mounted() {
    let Some((mut s, _dir)) = volume_page("volume-found") else { return };
    assert!(s.select("nfs.mountnow").is_err());
    assert_eq!(job(choose(&mut s, "Search for servers")), VolumeJob::Find);
    let host = Host { address: "192.168.1.9".parse().unwrap(), name: String::new(), smb: true, nfs: false };
    s.network_news(News::Hosts(Some(vec![host])));
    choose(&mut s, "192.168.1.9");
    choose(&mut s, "nfs.dir");
    s.input("films").unwrap();
    choose(&mut s, "nfs.password");
    let effects = s.input("open sesame").unwrap();
    assert!(effects.iter().any(|e| matches!(e, Effect::Secret(key, _) if key == "network_nfs_password_0")));
    let VolumeJob::Mount { share, password } = job(choose(&mut s, "nfs.mountnow")) else { panic!() };
    assert_eq!((share.host.as_str(), share.kind, share.remote_dir.as_str()), ("192.168.1.9", ShareKind::Cifs, "films"));
    assert_eq!(password.0, "network_nfs_password_0");
    s.network_news(News::Mounts(vec![mounted("//192.168.1.9/films", "/mnt/mnt0")]));
    s.network_news(News::Mounted(Ok(())));
    // what is mounted stays as it is
    assert!(s.select("nfs.ip").is_err() && s.select("nfs.mountnow").is_err());
    assert_eq!(job(choose(&mut s, "nfs.umount")), VolumeJob::Unmount("/mnt/mnt0".into()));
    s.act(Action::Back);
    assert!(s.screen_text().contains("//192.168.1.9/films = mounted"), "{}", s.screen_text());
}

#[test]
fn why_it_was_not_mounted() {
    let Some((mut s, _dir)) = volume_page("volume-fault") else { return };
    choose(&mut s, "nfs.ip");
    s.input("nas").unwrap();
    choose(&mut s, "nfs.mountnow");
    s.network_news(News::Mounted(Err(Fault::Login)));
    assert!(s.screen_text().contains("The server refused the login."));
    s.act(Action::Back);
    s.network_news(News::Mounts(vec![mounted("/dev/sda1", "/mnt/mnt0")]));
    assert!(s.select("nfs.mountnow").is_err());
    s.act(Action::Back);
    assert!(s.screen_text().contains("nas: = nfs.localdir_in_use"), "{}", s.screen_text());
}

#[test]
fn a_place_is_cleared() {
    let Some((mut s, _dir)) = volume_page("volume-clear") else { return };
    choose(&mut s, "nfs.ip");
    s.input("nas").unwrap();
    choose(&mut s, "Clear this entry");
    let effects = s.select("yes").unwrap();
    assert!(effects.iter().any(|e| matches!(e, Effect::Secret(_, text) if text.0.is_empty())));
    assert!(s.settings.shares()[0].host.is_empty());
}

#[test]
fn a_search_that_was_left_opens_nothing() {
    let Some((mut s, _dir)) = volume_page("volume-left") else { return };
    choose(&mut s, "Search for servers");
    s.act(Action::Back);
    let layers = s.layers.len();
    s.network_news(News::Hosts(Some(Vec::new())));
    assert_eq!(s.layers.len(), layers);
}
