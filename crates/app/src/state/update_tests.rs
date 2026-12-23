use super::browse::{Aim, Listing};
use super::scan_tests::{Dir, choose, service_page, tuners};
use super::*;
use crate::update::{Image, Job, LoadFault, News, Slot, SlotState, Step, Version, Written, Zip};
use nn_dvb::tuners::Delivery;

/// On the page of the update, with a file of addresses.
fn update_page(name: &str) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(Delivery::Dvbs))?;
    assert!(!s.screen_text().contains("servicemenu.update"));
    let addresses = dir.0.join("images.urls");
    std::fs::write(&addresses, "").unwrap();
    s.settings.set(table::SOFTUPDATE_URL_FILE, addresses.display().to_string());
    s.settings.set(table::UPDATE_DIR, dir.0.display().to_string());
    s.set_slots(true);
    s.renew_pages();
    choose(&mut s, "servicemenu.update");
    Some((s, dir))
}

fn job(effects: Vec<Effect>) -> Job {
    let job = effects.into_iter().find_map(|effect| if let Effect::Update(job) = effect { job } else { None });
    job.expect("nothing is done")
}

fn slots() -> Vec<Slot> {
    let slot = |number, state, next, version| Slot { number, state, next, version: Version::parse(version) };
    vec![
        slot(1, SlotState::Running, true, "20261222194249"),
        slot(2, SlotState::Written, false, "20261220101500"),
        slot(3, SlotState::Empty, false, "-"),
    ]
}

/// GUI-UPD-01, 05 to 10, 14, 15, 16, 19
#[test]
fn an_image_from_the_net() {
    let Some((mut s, _dir)) = update_page("update-net") else { return };
    assert!(matches!(job(choose(&mut s, "flashupdate.checkupdate_internet")), Job::Find { looks: false, .. }));
    s.update_news(News::Step(Step::Lists, 0));
    assert!(s.screen_text().contains("flashupdate.getinfofile"));
    let image = |address: &str, version| Image {
        address: address.into(),
        version: Version::parse(version),
        md5: "0".into(),
        name: "Box".into(),
        list: "a.example/list".into(),
    };
    let images = vec![image("http://a/readme.txt", "T320202612230000"), image("http://a/new.zip", "20261223010203")];
    s.update_news(News::Found(Version::parse("20261222194249"), images));
    let text = s.screen_text();
    assert!(text.contains("> ") && text.contains("flashupdate.type_selfmade 2026.12 - 23.12.2026, 01:02"), "{text}");
    s.act(Action::Confirm);
    let effects = s.act(Action::Confirm);
    let Job::Load(image, _) = job(effects) else { panic!() };
    assert_eq!(image.address, "http://a/new.zip");
    s.update_news(News::Step(Step::Load, 40));
    assert!(s.screen_text().contains("40 %"));
    let zip = Zip { path: "/x/new.zip".into(), is_loaded: true };
    s.update_news(News::Loaded(Ok(zip.clone())));
    assert_eq!(job(s.select("yes").unwrap()), Job::Slots(Some(zip.clone())));
    s.update_news(News::Slots(slots(), Some(zip.clone())));
    assert!(s.screen_text().contains("flashupdate.slot_empty"));
    // one after the other, and only for the viewer; No is chosen
    s.act(Action::Digit(2));
    assert!(s.is_for_viewer() && s.select("yes").is_err());
    s.act(Action::Left);
    s.act(Action::Confirm);
    assert!(s.is_for_viewer());
    let effects = s.act(Action::Confirm);
    assert_eq!(job(effects), Job::Write { zip, slot: 2, boot: false });
    // nothing disturbs it
    s.update_news(News::Step(Step::System, 50));
    assert!(
        s.act(Action::Back).is_empty() && s.go_to_standby(true).is_empty() && s.exit(Exit::Reboot, true).is_empty()
    );
    s.update_news(News::Written(2, Written::Failed("broken".into())));
    assert!(matches!(s.top(), Some(Content::Told(_))) && !s.is_writing());
    // the slots are there again
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Choice { .. })));
}

#[test]
fn what_goes_wrong_is_told() {
    let Some((mut s, dir)) = update_page("update-wrong") else { return };
    choose(&mut s, "flashupdate.checkupdate_internet");
    let effects = s.act(Action::Back);
    assert!(effects.contains(&Effect::Update(None)) && matches!(s.top(), Some(Content::Page { .. })));
    assert!(s.update_news(News::Found(Version::default(), Vec::new())).is_empty(), "stopped");
    choose(&mut s, "flashupdate.checkupdate_internet");
    s.update_news(News::Loaded(Err(LoadFault::InMemory)));
    assert!(s.screen_text().contains("flashupdate.update_dir_ram"));
    s.act(Action::Back);
    // without addresses it cannot be chosen
    std::fs::remove_file(dir.0.join("images.urls")).unwrap();
    s.renew_pages();
    assert!(s.select("flashupdate.checkupdate_internet").is_err());
}

/// GUI-UPD-11, 12, 20 to 22
#[test]
fn an_image_from_a_disk_and_another_slot() {
    let Some((mut s, dir)) = update_page("update-disk") else { return };
    std::fs::create_dir(dir.0.join("images")).unwrap();
    std::fs::write(dir.0.join("images/a.zip"), "").unwrap();
    let show = |s: &mut State, effects: Vec<Effect>| {
        let Some(Effect::Browse(aim, dir)) = effects.first() else { panic!("{effects:?}") };
        s.show_listing(*aim, &Listing::read(dir, *aim));
        *aim
    };
    let effects = choose(&mut s, "flashupdate.checkupdate_local");
    assert_eq!(show(&mut s, effects), Aim::Image);
    let effects = s.select("images/").unwrap();
    show(&mut s, effects);
    s.select("a.zip").unwrap();
    let effects = s.act(Action::Confirm);
    let Job::Slots(Some(zip)) = job(effects) else { panic!() };
    assert_eq!((zip.path, zip.is_loaded), (dir.0.join("images/a.zip"), false));
    s.update_news(News::Slots(Vec::new(), None));
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Page { .. })));
    assert_eq!(job(choose(&mut s, "flashupdate.boot_slot")), Job::Slots(None));
    s.update_news(News::Slots(slots(), None));
    s.act(Action::Digit(3));
    assert!(!s.is_for_viewer(), "it is empty");
    s.act(Action::Digit(2));
    s.act(Action::Left);
    assert_eq!(job(s.act(Action::Confirm)), Job::Start(2));
    s.update_news(News::Started(2, Err("no".into())));
    assert!(matches!(s.top(), Some(Content::Told(_))));
}

/// GUI-UPD-03, 04
#[test]
fn settings_and_the_look_for_an_image() {
    let Some((mut s, dir)) = update_page("update-settings") else { return };
    choose(&mut s, "flashupdate.settings");
    let effects = s.act(Action::Confirm);
    let Some(Effect::Browse(aim, place)) = effects.first() else { panic!() };
    assert_eq!(*place, dir.0);
    s.show_listing(*aim, &Listing::read(place, *aim));
    s.select("Use this directory").unwrap();
    assert!(matches!(s.top(), Some(Content::Page { .. })));
    s.act(Action::Confirm);
    s.show_listing(*aim, &Listing::read(place, *aim));
    s.select("Type it").unwrap();
    s.input("/media").unwrap();
    assert_eq!(s.settings.get(table::UPDATE_DIR), "/media");
    let look = |s: &mut State, now| {
        let effects = s.tick(Moment { now, right: true });
        effects.iter().any(|effect| matches!(effect, Effect::Update(Some(Job::Find { looks: true, .. }))))
    };
    assert!(!look(&mut s, 1_000_000));
    s.settings.set(table::SOFTUPDATE_AUTOCHECK, true);
    assert!(look(&mut s, 1_000_060) && !look(&mut s, 1_000_120) && look(&mut s, 1_030_000));
    s.update_news(News::Newer(true));
    s.act(Action::Back);
    s.renew_pages();
    assert!(s.screen_text().contains("flashupdate.new_found"), "{}", s.screen_text());
}
