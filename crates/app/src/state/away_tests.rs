use super::tests::{plugin, state};
use super::*;
use nn_ui::MenuItemKind;
use programs::Order as Run;

const GAME: &str = "type=1\nfullscreen=1";

/// A game that has the display.
fn playing(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.start();
    let effects = s.start_program(&plugin("doom", GAME));
    assert_eq!(effects[effects.len() - 2], Effect::LeaveLive);
    assert_eq!(
        effects.last(),
        Some(&Effect::Program(Run::Start { script: "/doom.lua".into(), args: vec![], exit_key: true }))
    );
    assert!(s.is_away() && !s.is_bare());
    Some(s)
}

fn zaps(effects: &[Effect]) -> Vec<ChannelId> {
    effects.iter().filter_map(|e| if let Effect::Zap(id) = e { Some(*id) } else { None }).collect()
}

fn names(s: &State) -> Vec<String> {
    let Some(Content::Page { screen, .. } | Content::Choice { screen, .. }) = s.top() else { panic!("no menu") };
    screen.items().iter().filter(|i| i.kind == MenuItemKind::Entry).map(|i| i.name.clone()).collect()
}

/// GUI-GAME-12
#[test]
fn same_channel_after_the_program() {
    let Some(mut s) = playing("away-same") else { return };
    let channel = s.current().unwrap();
    // keys but the exit key are nothing to us
    assert_eq!(s.act(Action::Confirm), []);
    assert_eq!(s.act(Action::MainMenu), []);
    assert_eq!(zaps(&s.program_ended(Some(0))), [channel]);
    assert!(!s.is_away());
    assert_eq!(s.program_ended(Some(0)), []);
}

#[test]
fn list_after_the_program() {
    let Some(mut s) = state("away-list") else { return };
    s.start();
    let game = plugin("doom", GAME);
    s.set_plugins(vec![game.clone()]);
    s.act(Action::MainMenu);
    s.obey(Order::Games, 0);
    s.games_found(Default::default());
    s.obey(Order::Plugin("doom".into()), 0);
    s.start_program(&game);
    assert!(s.layers.is_empty());
    s.program_ended(Some(0));
    assert_eq!(names(&s), ["doom"]);
}

/// GUI-GAME-13
#[test]
fn exit_key_asks_and_twice_insists() {
    let Some(mut s) = playing("away-exit") else { return };
    let now = Instant::now();
    assert_eq!(s.exit_key_pressed(now), [Effect::Program(Run::AskToEnd)]);
    assert_eq!(s.exit_key_pressed(now + Duration::from_secs(3)), [Effect::Program(Run::AskToEnd)]);
    assert_eq!(s.exit_key_pressed(now + Duration::from_secs(4)), [Effect::Program(Run::End)]);
    // it is on its way
    assert_eq!(s.act(Action::Back), []);
}

/// GUI-GAME-14
#[test]
fn what_needs_the_screen_waits_for_the_end() {
    let Some(mut s) = playing("away-later") else { return };
    let end = [Effect::Program(Run::End)];
    assert_eq!(s.go_to_standby(true), end);
    assert!(!s.is_in_standby());
    let effects = s.program_ended(Some(0));
    assert!(s.is_in_standby() && effects.contains(&Effect::Standby { on: true, cec: true }));

    let mut s = playing("away-zap").unwrap();
    let other = s.channels[1];
    let (number, effects) = s.zap_from_outside(other).unwrap();
    assert_eq!(effects, end);
    assert_eq!(s.zapped(number), remote::Zapped::Waiting);
    assert_eq!(zaps(&s.program_ended(Some(0))), [other]);
    assert_eq!(s.zapped(number), remote::Zapped::Waiting);

    let mut s = playing("away-off").unwrap();
    assert_eq!(s.exit(Exit::Reboot, false), end);
    // the last wish counts
    assert_eq!(s.exit(Exit::PowerOff, false), []);
    assert_eq!(s.program_ended(Some(0)), [Effect::Exit(Exit::PowerOff)]);
}

/// GUI-GAME-15
#[test]
fn missing_data_offers_the_installer() {
    let Some(mut s) = state("away-data") else { return };
    let game = plugin("doom", "type=1\nfullscreen=1\ndata=/nowhere/doom.wad");
    s.start_program(&game);
    assert!(!s.is_away() && matches!(s.top(), Some(Content::Notice(_))));
    s.act(Action::Confirm);
    let installer = plugin("game-installer", "type=4\nintegration=3");
    s.set_plugins(vec![installer.clone()]);
    s.start_program(&game);
    assert!(s.act(Action::Confirm).contains(&Effect::StartPlugin(Box::new(installer))));
    // the list is there again below the question
    s.set_plugins(vec![game.clone()]);
    s.act(Action::MainMenu);
    s.obey(Order::Plugin("doom".into()), 0);
    s.start_program(&game);
    s.act(Action::Confirm);
    assert!(matches!(s.top(), Some(Content::Page { .. })));
}

/// GUI-PLUG-01, GUI-PLUG-02
#[test]
fn plugins_are_where_they_want_to_be() {
    let Some(mut s) = state("away-menus") else { return };
    s.act(Action::MainMenu);
    let without = names(&s);
    assert!(!without.contains(&"mainmenu.media".into()) && !without.contains(&"mainmenu.games".into()));
    // the menu is open meanwhile
    s.set_plugins(vec![
        plugin("first", "type=4\nintegration=1"),
        plugin("library", "type=4\nintegration=2"),
        plugin("tool", "type=4\nintegration=6"),
        plugin("secret", "type=4\nhide=1"),
        plugin("doom", GAME),
    ]);
    let with = names(&s);
    assert_eq!(with.len(), without.len() + 3);
    assert_eq!(with.last().unwrap(), "first");
    s.command("blue");
    s.close_menus();
    s.show_plugins();
    // its menu is not there, so it is not to vanish
    assert_eq!(names(&s), ["tool"]);
}

/// GUI-PLUG-05
#[test]
fn menus_come_back_as_the_plugin_wants() {
    let Some(mut s) = state("away-back") else { return };
    s.set_plugins(vec![
        plugin("stays", "type=4\nintegration=1"),
        plugin("leaves", "type=4\nintegration=1\nmenu_return=exit_all"),
    ]);
    let run = |s: &mut State, name: &str| {
        s.act(Action::MainMenu);
        s.obey(Order::Plugin(name.into()), 0);
        assert!(s.layers.is_empty());
        s.plugin_started();
        s.plugin_ended();
        s.layers.len()
    };
    assert_eq!(run(&mut s, "leaves"), 0);
    assert_eq!(run(&mut s, "stays"), 1);
    // whoever zaps from outside wants to see the channel
    s.close_menus();
    s.act(Action::MainMenu);
    s.obey(Order::Plugin("stays".into()), 0);
    s.plugin_started();
    s.end_plugins();
    assert!(s.layers.is_empty());
}
