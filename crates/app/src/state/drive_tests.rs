use super::drives::DriveOrder;
use super::quick::Order;
use super::setup::{Form, menu_of};
use super::tests::state;
use super::*;
use crate::drives::{Job, News};
use nn_drives::{Device, Drives, Kind, Progress, Record};

fn part(name: &str, point: &str) -> Device {
    Device {
        name: name.into(),
        disk: name.trim_end_matches(char::is_numeric).into(),
        path: format!("/dev/{name}").into(),
        kind: Kind::Part,
        fs: "ext4".into(),
        uuid: format!("of-{name}"),
        label: "films".into(),
        model: "Stick".into(),
        transport: "usb".into(),
        size: 16_000_000_000,
        points: Some(point).filter(|point| !point.is_empty()).map(PathBuf::from).into_iter().collect(),
        ..Device::default()
    }
}

fn disk(name: &str) -> Device {
    Device { name: name.into(), kind: Kind::Disk, fs: String::new(), has_parts: true, ..part(name, "") }
}

fn two() -> News {
    let list = vec![disk("sda"), part("sda1", "/media/record"), disk("sdb"), part("sdb1", ""), part("sdb2", "/boot")];
    News::Drives(Drives(list))
}

fn items(s: &State) -> Vec<(String, String)> {
    let screen = s.layers.last().and_then(|layer| menu_of(&layer.content)).unwrap();
    screen.items().iter().map(|item| (item.name.clone(), item.value.clone())).collect()
}

fn job(effects: &[Effect]) -> Option<&Job> {
    effects.iter().find_map(|effect| if let Effect::Drives(job) = effect { Some(job) } else { None })
}

#[test]
fn page_follows_the_drives() {
    let Some(mut s) = state("drives-page") else { return };
    s.show_form(Form::Drives);
    let before = items(&s).len();
    s.drive_news(two());
    let shown = items(&s);
    assert!(shown.len() > before);
    // the system runs from the second one
    assert!(shown.contains(&("sda".into(), "Stick 16 GB".into())) && !shown.iter().any(|(name, _)| name == "sdb"));
    let record = shown.iter().find(|(name, _)| name == "sda1 films (ext4)").unwrap();
    assert!(record.1.contains(", "), "{record:?}");
}

#[test]
fn formatting_asks_the_viewer() {
    let Some(mut s) = state("drives-format") else { return };
    s.drive_news(two());
    assert_eq!(job(&s.drive_order(DriveOrder::Format(0))), None);
    assert!(s.has_question());
    // No is chosen
    assert_eq!(job(&s.act(Action::Confirm)), None);
    s.drive_order(DriveOrder::Format(0));
    s.act(Action::Left);
    let effects = s.act(Action::Confirm);
    assert!(matches!(job(&effects), Some(Job::Format { disk, label, .. }) if disk == "sda" && label == "records"));
    // one thing at a time, and it cannot be left
    assert_eq!(job(&s.drive_order(DriveOrder::Turn(3))), None);
    s.drive_news(News::Step(Progress { whole: Some(20), step: None, says: "mkfs".into() }));
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Busy(..))));
    // it may take the recordings
    s.drive_news(News::Formatted(Some((part("sda1", "/media/records"), true))));
    assert!(s.has_question());
    s.act(Action::Left);
    let effects = s.act(Action::Confirm);
    assert_eq!(job(&effects), Some(&Job::Record("sda1".into())));
    let effects = s.drive_news(News::Chosen(Some(Record { uuid: "new".into(), auto: false })));
    assert!(effects.contains(&Effect::SaveSettings));
    assert_eq!(s.settings.get(table::HDD_RECORD_UUID), "new");
    assert_eq!(s.settings.get(table::NETWORK_NFS_RECORDINGDIR), "/media/record/movies");
}

#[test]
fn turning_and_failing() {
    let Some(mut s) = state("drives-turn") else { return };
    s.drive_news(two());
    let effects = s.follow(Order::Drive(DriveOrder::Turn(1)), 0);
    assert_eq!(job(&effects), Some(&Job::Unmount("sda1".into())));
    let before = s.layers.len();
    s.drive_news(News::Unmounted(false));
    assert_eq!(s.layers.len(), before + 1);
    s.act(Action::Confirm);
    let effects = s.drive_order(DriveOrder::Turn(3));
    assert_eq!(job(&effects), Some(&Job::Mount("sdb1".into())));
    s.drive_news(News::Mounted(Some((part("sdb1", "/media/films"), false))));
    assert!(!s.has_question());
    // what the system runs from is not for clients
    assert!(!s.turn_drive("sdb2", false).0);
    assert!(s.turn_drive("sda1", true).0);
}

#[test]
fn notes_come_and_go() {
    let Some(mut s) = state("drives-notes") else { return };
    s.drive_news(News::Came(part("sdc1", "/media/films"), false));
    assert!(!s.has_question() && s.over_until().is_some());
    s.drive_news(News::Gone("sdc1".into()));
    s.drive_news(News::Useless(disk("sdd")));
    s.end_over(Instant::now() + Duration::from_secs(4));
    assert!(s.over_until().is_none());
}
