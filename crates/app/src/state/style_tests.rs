//! Sizes, margins, the screensaver and pictures of the screen.

use super::mark_tests::{canvas_of, live};
use super::pages;
use super::quick::Order;
use super::*;
use std::time::Duration;

fn minutes(count: u64) -> Instant {
    Instant::now() + Duration::from_secs(count * 60 + 1)
}

/// GUI-OSD-14
#[test]
fn sizes_and_their_defaults() {
    let Some(mut s) = live("sizes") else { return };
    let height = |s: &State| s.skin.fonts.face(40, false).height();
    let before = height(&s);
    s.set_number(table::FONT_SCALING_Y.info(), 150);
    assert!(height(&s) > before);
    s.set_number(table::FONTSIZE_MENU.info(), 33);
    s.set_number(table::FONTSIZE_EPG_DATE.info(), 33);
    s.obey(Order::DefaultSizes("fontsize.menu"), 0);
    assert_eq!((s.settings.get(table::FONTSIZE_MENU), s.settings.get(table::FONTSIZE_EPG_DATE)), (20, 33));
    // a file that is none changes nothing
    s.set_text(table::FONT_FILE.info().key, "/dev/null");
    assert!(height(&s) > before);
}

#[test]
fn darker_behind_menus() {
    let Some(mut s) = live("dim") else { return };
    assert_eq!(s.dim(), 0);
    s.act(Action::MainMenu);
    assert_eq!(s.dim(), 40);
    s.set_number(nn_config::look::VIDEO_DIM.info(), 60);
    assert_eq!(s.dim(), 60);
    s.act(Action::Back);
    assert_eq!(s.dim(), 0);
    for action in [Action::Confirm, Action::Info] {
        s.act(action);
        assert!(!s.layers.is_empty());
        assert_eq!(s.dim(), 0);
        s.act(Action::Back);
    }
}

/// GUI-OSD-18 to 21
#[test]
fn the_part_that_is_used() {
    let Some(mut s) = live("area") else { return };
    s.set_number(table::MARGIN_LEFT.info(), 40);
    s.set_number(table::MARGIN_BOTTOM.info(), 20);
    assert_eq!((s.area(), s.size()), (nn_ui::Rect::new(40, 0, 1240, 700), (1240, 700)));
    s.show_page(&pages::AREA);
    assert_eq!(s.size(), (1240, 700));
    for (from, key, to) in [(1, Action::Left, 0), (199, Action::Right, 200)] {
        s.set_number(table::MARGIN_LEFT.info(), from);
        s.act(key.clone());
        s.act(key);
        assert_eq!(s.settings.get(table::MARGIN_LEFT), to);
    }

    let old = &mut s.settings;
    old.clear();
    for (key, value) in [("preset", "1"), ("StartX_a_0", "10"), ("EndX_a_0", "1249"), ("StartX_b_0", "22")] {
        old.set_raw(&format!("screen_{key}"), value);
    }
    style::import_margins(old);
    let margins = [table::MARGIN_LEFT, table::MARGIN_TOP, table::MARGIN_RIGHT, table::MARGIN_BOTTOM];
    assert_eq!(margins.map(|margin| old.get(margin)), [10, 0, 30, 0]);
    old.set_raw(table::MARGIN_LEFT.info().key, "5");
    style::import_margins(old);
    // only once
    assert_eq!(old.get(table::MARGIN_LEFT), 5);
}

/// GUI-IDLE-02 to 07
#[test]
fn the_first_key_only_ends_the_screensaver() {
    let Some(mut s) = live("saver") else { return };
    // live TV moves
    assert_eq!(s.saver_due(), None);
    s.radio = true;
    assert!(s.saver_due().is_some_and(|due| due <= minutes(10)));
    s.timeout(minutes(10));
    assert!(s.is_saving());
    let next = s.saver_due().unwrap();
    canvas_of(&mut s);
    // what comes from the guide does not end it
    s.guide_shown();
    canvas_of(&mut s);
    assert!(s.is_saving());
    s.timeout(next);
    assert!(s.is_saving() && s.saver_due().unwrap() > next);
    s.act(Action::MainMenu);
    assert!(!s.is_saving() && s.layers.is_empty());
    s.act(Action::MainMenu);
    // a menu that is open is no reason
    assert_eq!(s.saver_due(), None);
    s.layers.clear();
    s.settings.set(table::SCREENSAVER_DELAY, 0);
    assert_eq!(s.saver_due(), None);
}

/// GUI-IDLE-03, 05
#[test]
fn pictures_come_from_a_folder() {
    let Some(mut s) = live("saver-pictures") else { return };
    s.radio = true;
    s.settings.set(table::SCREENSAVER_MODE, 0);
    let wanted = crate::media::Job::Saver(s.settings.get(table::SCREENSAVER_DIR).into());
    assert!(s.timeout(minutes(10)).contains(&Effect::Media(wanted)));
    assert!(!s.saver_picture_read());
    s.media_news(crate::media::News::Saver(vec!["/a.png".into(), "/b.png".into()]));
    assert!(s.saver_picture_read());
    s.settings.set(table::SCREENSAVER_RANDOM, true);
    s.settings.set(table::SCREENSAVER_TIMEOUT, 0);
    s.timeout(s.saver_due().unwrap());
    // it stays now
    assert_eq!(s.saver_due(), None);
    // a message has to be seen
    s.show_note(&nn_web::tv::Message { text: "News".into(), ..Default::default() });
    canvas_of(&mut s);
    assert!(!s.is_saving());
}

/// A walk through the menus clears the screen between two drawings.
#[test]
fn what_was_cleared_is_drawn_again() {
    let Some(mut s) = live("cleared") else { return };
    s.act(Action::MainMenu);
    let shown = canvas_of(&mut s);
    assert!(canvas_of(&mut s).iter().all(|pixel| *pixel == 0), "nothing is new");
    s.screen_cleared();
    assert!(canvas_of(&mut s) == shown);
}

/// GUI-OSD-38
#[test]
fn a_picture_of_the_screen_is_named_after_what_is_on() {
    let Some(mut s) = live("screenshot") else { return };
    s.settings.set(table::SCREENSHOT_COUNT, 3);
    s.settings.set(table::SCREENSHOT_DIR, "/shots".into());
    let shot = Action::Command("screenshot".into());
    let [Effect::Screenshot(path, false, 3)] = &s.act(shot.clone())[..] else { panic!("no picture") };
    assert_eq!(path.parent(), Some("/shots".as_ref()));
    assert!(!path.file_name().unwrap().to_string_lossy().contains(' '));
    s.act(Action::MainMenu);
    let open = s.layers.len();
    // once, and what is open stays
    assert!(matches!(&s.act(shot)[..], [Effect::Screenshot(_, false, 1)]));
    assert_eq!(s.layers.len(), open);
}
