//! The menus of the coloured keys, and what the infobar says about them and about the reception.

use super::own_menus::KeyOrder;
use super::quick::Order;
use super::reception::Reception;
use super::setup::Form;
use super::tests::{TUNER, plugin, pmt, state};
use super::*;
use nn_dvb::psi::AudioCodec;

fn live(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.start();
    let channel = s.current()?;
    s.found(channel, TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false), (0x102, AudioCodec::Ac3, false)]));
    s.layers.clear();
    Some(s)
}

fn press(s: &mut State, colour: &str) -> Vec<Effect> {
    s.act(Action::Command(colour.into()))
}

/// The orders of the menu on the screen.
fn orders(s: &State) -> Vec<Option<Order>> {
    match s.top() {
        Some(Content::Choice { orders, .. }) => orders.clone(),
        _ => panic!("no menu"),
    }
}

/// GUI-USER
#[test]
fn a_coloured_key_opens_its_menu() {
    let Some(mut s) = live("key-menu") else { return };
    s.settings.set_raw("usermenu_tv_yellow", "1,2,0,1,1,99,10,one,gone,1");
    s.set_plugins(vec![plugin("one", "name=One\ntype=3\n")]);
    press(&mut s, "yellow");
    // a line only between entries, and nothing for what is unknown
    let there = orders(&s);
    assert_eq!(there[..3], [Some(Order::Events), None, Some(Order::Timers)]);
    assert!(matches!(&there[3], Some(Order::Plugin(name)) if name == "one"));
    s.layers.clear();
    // the only entry is started at once
    s.settings.set_raw("usermenu_tv_yellow", "10");
    press(&mut s, "yellow");
    assert!(!matches!(s.top(), Some(Content::Choice { .. })) && !s.layers.is_empty());
    s.layers.clear();
    for (key, text) in [("usermenu_tv_yellow", ""), ("personalize_greenbutton", "0")] {
        s.settings.set_raw(key, text);
    }
    assert_eq!((press(&mut s, "yellow"), press(&mut s, "green")), (vec![], vec![]));
    assert!(s.layers.is_empty() && s.key_label(Colour::Green).is_none());
}

#[test]
fn the_infobar_names_the_keys() {
    let Some(mut s) = live("key-names") else { return };
    s.given_keys = Rc::new(Profile::parse(Profile::INFRARED).unwrap());
    s.take_keys("");
    s.settings.set_raw("usermenu_tv_yellow", "10");
    s.settings.set_raw("usermenu_tv_yellow_text", "Mine");
    s.settings.set(table::INFOBAR_BUTTONS_USERTITLE, false);
    assert_eq!(s.key_label(Colour::Yellow).unwrap(), s.text("timerlist.name"));
    s.settings.set(table::INFOBAR_BUTTONS_USERTITLE, true);
    assert_eq!(s.key_label(Colour::Yellow).unwrap(), "Mine");
    assert_eq!(s.info().keys.len(), 4);
}

#[test]
fn the_menus_are_put_together() {
    let Some(mut s) = live("key-edit") else { return };
    s.show_form(Form::Keys(Some(2)));
    let items = |s: &State| s.settings.file().get("usermenu_tv_yellow").unwrap().to_owned();
    s.settings.set_raw("usermenu_tv_yellow", "2,4");
    for order in [KeyOrder::Choose(None), KeyOrder::Put(None, "6".into())] {
        s.obey(Order::Key(2, order), 0);
    }
    assert_eq!(items(&s), "2,4,6");
    for order in [KeyOrder::Entry(0), KeyOrder::Choose(Some(0)), KeyOrder::Put(Some(0), "10".into())] {
        s.obey(Order::Key(2, order), 0);
    }
    assert_eq!(items(&s), "10,4,6");
    for order in [KeyOrder::Entry(1), KeyOrder::Remove(1)] {
        assert!(s.obey(Order::Key(2, order), 0).len() < 9);
    }
    assert_eq!(items(&s), "10,6");
    assert!(matches!(s.top(), Some(Content::Form { form: Form::Keys(Some(2)), .. })));
    // the title of the language is not written
    s.set_key_title(2, "Mine");
    assert_eq!(s.key_title(2), "Mine");
    let title = s.text("usermenu.title_yellow").to_owned();
    s.set_key_title(2, &title);
    assert_eq!(s.settings.file().get("usermenu_tv_yellow_text"), Some(""));
    assert!(s.set_key_title(2, "x").contains(&Effect::SaveSettings));
}

#[test]
fn blue_is_the_quick_menu() {
    let Some(mut s) = live("key-blue") else { return };
    // what the old program has there does not count
    s.settings.set_raw("usermenu_tv_blue", "10");
    s.settings.set_raw("personalize_bluebutton", "0");
    assert_eq!(s.key_label(Colour::Blue).unwrap(), s.text("quick.title"));
    for can_pip in [false, true] {
        s.set_can_pip(can_pip);
        press(&mut s, "blue");
        let there = orders(&s);
        assert_eq!(there.contains(&Some(Order::Pip(super::pip::PipOrder::Turn))), can_pip);
        assert!(there.contains(&Some(Order::Favourite)) && there.contains(&Some(Order::Plugins)));
        assert!(!there.contains(&Some(Order::Show(&pages::WEB_TV))) && !there.contains(&Some(Order::BackInTime)));
        assert!(there.iter().flatten().count() <= 17);
        s.layers.clear();
    }
    // lines do not count for the digits
    press(&mut s, "blue");
    s.act(Action::Digit(5));
    assert!(s.screen_text().contains(s.text("AUDIOSelectMenue.head")) && s.layers.len() == 2);
}

#[test]
fn the_main_menu_has_it_without_a_blue_key() {
    let Some(mut s) = live("key-quick") else { return };
    let title = s.text("quick.title").to_owned();
    let is_there = |s: &mut State| {
        s.show_main();
        let (text, lines) = (s.screen_text(), s.shown_lines());
        s.layers.clear();
        let is_listed = lines.iter().any(|(item, _)| item.name == title);
        assert_eq!(text.contains(&title), is_listed);
        is_listed
    };
    assert!(is_there(&mut s));
    s.take_keys("KEY_BLUE = command blue\n");
    assert!(!is_there(&mut s));
    s.take_keys("KEY_BLUE = mute\n");
    assert!(is_there(&mut s));
}

/// GUI-PERS-13
#[test]
fn a_menu_on_another_key() {
    let Some(mut s) = live("own-menu") else { return };
    assert!(press(&mut s, "menu-1").is_empty() && press(&mut s, "menu-9").is_empty());
    s.show_form(Form::Keys(Some(3)));
    for order in [KeyOrder::Choose(None), KeyOrder::Put(None, "10".into())] {
        s.obey(Order::Key(3, order), 0);
    }
    s.obey(Order::Key(3, KeyOrder::Put(None, "2".into())), 0);
    assert_eq!(s.settings.file().get("usermenu_own1"), Some("10,2"));
    s.layers.clear();
    press(&mut s, "menu-1");
    assert_eq!(orders(&s), [Some(Order::Timers), Some(Order::Events)]);
}

/// GUI-INFO, GUI-INFO2-01
#[test]
fn the_reception_reaches_the_screen() {
    let Some(mut s) = live("reception") else { return };
    assert_eq!(s.wants_reception(), None);
    s.act(Action::Info);
    s.layers.clear();
    s.show_info();
    assert!(s.wants_reception().is_some());
    assert!(s.info().symbols.contains(&"aspect_000".into()) && !s.info().symbols.contains(&"16_9_gray".into()));
    let on = Reception { size: Some((1920, 1080)), is_wide: true, signal: Some([70, 90]), used: None };
    assert_eq!(s.receive(on.clone()), [Effect::Draw]);
    assert!(s.info().signal == Some([70, 90]) && s.info().symbols.contains(&"16_9".into()));
    assert!(s.wants_reception().unwrap() > Instant::now());
    s.layers.clear();
    s.obey(Order::Tell(about::Kind::Channel), 0);
    assert!(matches!(s.top(), Some(Content::Facts(_))) && s.wants_reception().is_some());
    assert_eq!(s.receive(on), [Effect::Draw]);
    s.texts = std::sync::Arc::new(nn_locale::Texts::built_in("english"));
    assert_eq!([(1, 1), (2, 2)].map(|tuner| s.tuner_text(tuner)), ["1", "2 of 2"]);
}
