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
    s.settings.set_raw("usermenu_tv_yellow", "10");
    s.settings.set_raw("usermenu_tv_yellow_text", "Mine");
    s.settings.set(table::INFOBAR_BUTTONS_USERTITLE, false);
    assert_eq!(s.key_label(Colour::Yellow).unwrap(), s.text("timerlist.name"));
    s.settings.set(table::INFOBAR_BUTTONS_USERTITLE, true);
    assert_eq!(s.key_label(Colour::Yellow).unwrap(), "Mine");
    assert_eq!(s.info().keys.len(), 4 - usize::from(s.key_label(Colour::Blue).is_none()));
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

/// GUI-PERS-13
#[test]
fn a_menu_on_another_key() {
    let Some(mut s) = live("own-menu") else { return };
    assert!(press(&mut s, "menu-1").is_empty() && press(&mut s, "menu-9").is_empty());
    s.show_form(Form::Keys(Some(4)));
    for order in [KeyOrder::Choose(None), KeyOrder::Put(None, "10".into())] {
        s.obey(Order::Key(4, order), 0);
    }
    s.obey(Order::Key(4, KeyOrder::Put(None, "2".into())), 0);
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
