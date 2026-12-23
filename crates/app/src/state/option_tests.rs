//! What single settings change.

use super::quick::Order;
use super::shelf_tests::with_web;
use super::shelves::Kind;
use super::tests::state;
use super::*;
use crate::films::Found;
use crate::media::{Found as Look, Goes, Item, Job, Kind as Media, News, Place, Track};

#[test]
fn a_channel_without_a_picture() {
    let Some(mut s) = state("no-picture") else { return };
    s.start();
    s.settings.set(table::SCRAMBLED_MESSAGE, false);
    assert!(s.no_picture().is_empty() && s.over.is_empty());
    s.settings.set(table::SCRAMBLED_MESSAGE, true);
    s.no_picture();
    assert_eq!(s.over.len(), 1);
    // it goes by itself
    s.timeout(Instant::now() + Duration::from_secs(6));
    assert!(s.over.is_empty());
}

#[test]
fn the_power_menu_begins_at_the_last_choice() {
    let Some(mut s) = state("power-last") else { return };
    s.start();
    s.set_can_shutdown(true);
    let selected = |s: &mut State| {
        s.show_power();
        let Some(Content::Choice { screen, orders, .. }) = s.top() else { panic!("no menu") };
        orders[screen.selected().unwrap()].clone()
    };
    s.settings.set(table::POWER_OFF_SELECTED, 1);
    assert_eq!(selected(&mut s), Some(Order::ShutDown));
    s.follow(Order::Standby, 0);
    assert_eq!(s.settings.get(table::POWER_OFF_SELECTED), 0);
}

#[test]
fn a_typed_number_leads_to_the_favourites() {
    let Some(mut s) = with_web("number-adjust", &[]) else { return };
    let favourite = s.current;
    s.set_home(Kind::All);
    for (adjusts, kind) in [(false, Kind::All), (true, Kind::Favourites)] {
        s.settings.set(table::CHANNELLIST_NUMERIC_ADJUST, adjusts);
        s.pick = Some(Pick { channel: Some(favourite), typed: Some(1), later: 0 });
        s.show_info();
        s.take_pick();
        assert!(s.shelf.kind == kind, "{adjusts}");
    }
}

#[test]
fn a_film_by_its_letter() {
    let Some(mut s) = state("film-letter") else { return };
    s.start();
    s.show_film_list();
    let dir = std::env::temp_dir().join(format!("nn-letters-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["Alpha", "Beta", "Kilo"] {
        std::fs::write(dir.join(format!("{name}.mkv")), "x").unwrap();
    }
    let mut scan = nn_record::library::Scan::start(vec![dir.clone()], true, Vec::new()).unwrap();
    let mut found = Vec::new();
    while !scan.is_done() {
        found.extend(scan.wait(Duration::from_secs(5)));
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(found.len(), 3);
    s.films_found(Found::Some(found));
    let title = |s: &State| {
        let Some(Content::Films(list)) = s.top() else { panic!("no films") };
        list.screen.rows()[list.screen.selected()].title.clone()
    };
    s.act(Action::Digit(5));
    assert_eq!(title(&s), "Kilo");
    s.settings.set(table::SMS_MOVIE, false);
    s.act(Action::Digit(2));
    assert_eq!(title(&s), "Kilo");
}

#[test]
fn rights_of_files() {
    let Some(mut s) = state("rights") else { return };
    s.start();
    for (shown, about) in [(false, "1 B"), (true, "rw-r-----  1 B")] {
        s.settings.set(table::FILEBROWSER_SHOWRIGHTS, shown);
        let asked = s.follow(Order::Media(super::media::MediaOrder::Files(Media::Music)), 0);
        let id = asked.iter().rev().find_map(|effect| match effect {
            Effect::Media(Job::Look(id, ..)) => Some(*id),
            _ => None,
        });
        let goes = Goes::Plays(Media::Music, Track::default());
        let items = vec![Item { name: "a.mp3".into(), goes, size: 1, time: 0, mode: Some(0o100_640) }];
        let place = Place::Dir("/m".into());
        let look = Look { place, title: "Here".into(), above: None, items, trouble: None };
        s.media_news(News::Found(id.unwrap(), look));
        let Some(Content::Disk(disk)) = s.top() else { panic!("no folder") };
        assert_eq!(disk.screen.rows()[0].event, about);
    }
}

#[test]
fn all_times_as_in_the_beginning() {
    let Some(mut s) = state("times") else { return };
    s.settings.set(table::TIMING_EPG, 7);
    s.settings.set(table::TIMING_INFOBAR_TV, 99);
    s.reset_times();
    let given = |setting: &nn_config::Setting| match setting.kind {
        nn_config::Kind::Int { default, .. } => default,
        _ => panic!("no number"),
    };
    assert_eq!(s.settings.get(table::TIMING_EPG), given(table::TIMING_EPG.info()));
    assert_eq!(s.settings.get(table::TIMING_INFOBAR_TV), given(table::TIMING_INFOBAR_TV.info()));
}

#[test]
fn a_cleared_number_is_nought() {
    let Some(mut s) = state("cleared") else { return };
    s.start();
    s.settings.set(table::SHUTDOWN_MIN, 180);
    for (typed, minutes) in [("soon", 180), (" ", 0)] {
        s.type_value(table::SHUTDOWN_MIN.info());
        s.take_typed(table::SHUTDOWN_MIN.info(), typed);
        assert_eq!(s.settings.get(table::SHUTDOWN_MIN), minutes, "{typed}");
    }
    let from = |min| super::setup::Takes::Number(min, 99).parse("");
    assert_eq!((from(0), from(6)), (Some(0), None));
}
