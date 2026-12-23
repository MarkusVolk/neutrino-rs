use super::pages::MAIN;
use super::tests::state;
use super::*;
use nn_ui::MenuItemKind;

/// Opens a page by the names of its entries, as the texts call them.
pub(super) fn open(name: &str, path: &[&str]) -> Option<State> {
    let mut s = state(name)?;
    s.act(Action::MainMenu);
    for entry in path {
        choose(&mut s, entry);
    }
    Some(s)
}

fn screen(s: &State) -> &MenuScreen {
    match s.top() {
        Some(Content::Page { screen, .. } | Content::Choice { screen, .. } | Content::Form { screen, .. }) => screen,
        _ => panic!("no menu"),
    }
}

fn place(s: &State, entry: &str) -> usize {
    screen(s).items().iter().position(|item| item.name == entry).unwrap_or_else(|| panic!("no {entry}"))
}

fn mark(s: &mut State, entry: &str) {
    let at = place(s, entry);
    let Some(Content::Page { screen, .. }) = s.layers.last_mut().map(|layer| &mut layer.content) else {
        panic!("no page")
    };
    assert!(screen.choose(at), "{entry}");
}

fn choose(s: &mut State, entry: &str) -> Vec<Effect> {
    mark(s, entry);
    s.act(Action::Confirm)
}

fn value(s: &State, entry: &str) -> String {
    screen(s).items()[place(s, entry)].value.clone()
}

fn typed(s: &mut State, text: &str) -> Vec<Effect> {
    let Some(Content::Value { screen, .. }) = s.layers.last_mut().map(|layer| &mut layer.content) else {
        panic!("no input")
    };
    screen.set_text(text);
    s.choose(0)
}

const SETTINGS: &str = "mainsettings.head";

/// GUI-WIDGET-04, GUI-WIDGET-05, GUI-MENU-09
#[test]
fn back_leaves_one_page_and_the_menu_key_all() {
    let Some(mut s) = open("menu-back", &[SETTINGS, "mainsettings.audio"]) else { return };
    assert_eq!(s.layers.len(), 3);
    assert_eq!(s.act(Action::Back), [Effect::Draw]);
    // the first entry does the same
    let back = place(&s, "menu.back");
    s.choose(back);
    assert!(matches!(s.top(), Some(Content::Page { page, .. }) if std::ptr::eq(*page, &MAIN)));
    assert_eq!(s.act(Action::Back), [Effect::Clear, Effect::SaveSettings]);

    s.act(Action::MainMenu);
    choose(&mut s, SETTINGS);
    assert_eq!(s.act(Action::MainMenu), [Effect::Clear, Effect::SaveSettings]);
    assert!(s.is_bare());
}

/// GUI-WIDGET-19, GUI-WIDGET-20, GUI-WIDGET-24
#[test]
fn left_and_right_change_a_value_around_the_ends() {
    let step = "audiomenu.volume_step";
    let Some(mut s) = open("menu-step", &[SETTINGS, "mainsettings.audio"]) else { return };
    mark(&mut s, step);
    let key = table::CURRENT_VOLUME_STEP.info().key;
    assert_eq!(s.act(Action::Right), [Effect::Setting(key.into()), Effect::Draw]);
    assert_eq!((value(&s, step).as_str(), s.step), ("6", 6));
    for _ in 0..6 {
        s.act(Action::Left);
    }
    assert_eq!(s.settings.get(table::CURRENT_VOLUME_STEP), 25);
    // a switch goes over with OK, too
    let dolby = s.voices.wishes.dolby;
    choose(&mut s, "audiomenu.dolbydigital");
    assert_ne!(s.voices.wishes.dolby, dolby);
}

/// GUI-WIDGET-21
#[test]
fn typed_numbers_are_brought_into_range() {
    let start = "audiomenu.volume_start";
    let Some(mut s) = open("menu-type", &[SETTINGS, "mainsettings.audio"]) else { return };
    assert_eq!(value(&s, start), "audiomenu.volume_last_used");
    choose(&mut s, start);
    typed(&mut s, "400");
    assert_eq!(value(&s, start), "100");
    choose(&mut s, start);
    assert!(!typed(&mut s, "loud").iter().any(|effect| matches!(effect, Effect::Setting(_))));
    choose(&mut s, start);
    s.act(Action::Back);
    assert_eq!(value(&s, start), "100");
}

#[test]
fn a_choice_opens_a_list_above_its_page() {
    let sides = "keybindingmenu.mode_left_right_key_tv";
    let Some(mut s) = open("menu-choice", &[SETTINGS, "mainsettings.keybinding"]) else { return };
    choose(&mut s, sides);
    assert_eq!(screen(&s).selected(), Some(3));
    s.act(Action::Up);
    s.act(Action::Confirm);
    assert!(matches!(s.top(), Some(Content::Page { .. })));
    assert_eq!(value(&s, sides), "keybindingmenu.mode_left_right_key_tv_zap");
    assert_eq!(s.viewing.sides, live::Sides::Zap);
}

/// GUI-SET-16, GUI-SET-39
#[test]
fn what_has_no_effect_is_greyed_out() {
    let Some(mut s) = open("menu-grey", &[SETTINGS, "miscsettings.energy"]) else { return };
    let (standby, delay) = ("miscsettings.shutdown_real", "miscsettings.shutdown_real_rcdelay");
    // stored the other way round
    assert_eq!(value(&s, standby), "options.on");
    assert!(!screen(&s).items()[place(&s, delay)].disabled);
    choose(&mut s, standby);
    assert_eq!(value(&s, standby), "options.off");
    assert!(s.settings.get(table::SHUTDOWN_REAL));
    assert!(screen(&s).items()[place(&s, delay)].disabled);
}

#[test]
fn a_language_is_chosen_from_those_there_are() {
    let Some(mut s) = open("menu-language", &[SETTINGS, "mainsettings.language"]) else { return };
    s.set_languages(vec!["deutsch".into(), "english".into()]);
    choose(&mut s, "languagesetup.osd");
    assert_eq!(screen(&s).selected(), Some(3));
    s.act(Action::Up);
    let effects = s.act(Action::Confirm);
    assert!(effects.contains(&Effect::Setting("language".into())), "{effects:?}");
    assert_eq!(s.settings.get(table::LANGUAGE), "deutsch");
    s.set_texts(tests::texts("deutsch"));
    assert_eq!(value(&s, "languagesetup.osd"), "Deutsch");

    let second = "audiomenu.pref_lang 2";
    assert_eq!(value(&s, second), "English");
    s.set_text("pref_lang_1", "none");
    assert_eq!(value(&s, second), "options.off");
}

#[test]
fn every_page_opens_and_names_its_values() {
    let Some(mut s) = open("menu-all", &[SETTINGS]) else { return };
    let pages: Vec<_> =
        screen(&s).items()[2..].iter().filter(|i| i.kind == MenuItemKind::Entry && !i.disabled).cloned().collect();
    assert!(pages.len() > 7);
    for page in pages {
        choose(&mut s, &page.name);
        for item in screen(&s).items() {
            assert!(item.longest.is_empty() || !item.value.is_empty(), "{}: {}", page.name, item.name);
        }
        s.act(Action::Back);
    }
}

#[test]
fn orders_of_the_main_menu_leave_it_or_open_above() {
    let Some(mut s) = open("menu-orders", &[]) else { return };
    let quick = s.text("quick.title").to_owned();
    choose(&mut s, &quick);
    assert_eq!(s.layers.len(), 2);
    s.act(Action::Back);
    choose(&mut s, "moviebrowser.head");
    assert_eq!(s.layers.len(), 1);
    assert!(matches!(s.top(), Some(Content::Films(_))));
}
