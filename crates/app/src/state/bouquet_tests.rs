use super::bouquets::{Level, Named};
use super::scan_tests::{Dir, choose, service_page, tuners};
use super::*;
use nn_dvb::edit::Bouquets;
use nn_dvb::tuners::Delivery;
use nn_timer::Target;

const PROVIDED: &str = r#"<zapit><Bouquet name="Acme">
  <S i="1" t="1" on="1" s="192" frq="11000"/><S i="2" t="1" on="1" s="192" frq="11000"/>
</Bouquet></zapit>"#;
const OWN: &str = r#"<zapit><Bouquet name="Favorites">
  <S i="2" t="1" on="1" s="192" frq="11000"/><S i="1" t="1" on="1" s="192" frq="11000"/>
</Bouquet><Bouquet name="Empty"/></zapit>"#;

/// In the editor.
fn editor(name: &str) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(Delivery::Dvbs))?;
    std::fs::write(dir.0.join("zapit/bouquets.xml"), PROVIDED).unwrap();
    std::fs::write(dir.0.join("zapit/ubouquets.xml"), OWN).unwrap();
    choose(&mut s, "bouqueteditor.name");
    Some((s, dir))
}

fn list(s: &State) -> (Level, &ListScreen) {
    let Some(Content::Edit { level, screen }) = s.top() else { panic!("no list") };
    (*level, screen)
}

fn names(s: &State) -> Vec<&str> {
    list(s).1.rows().iter().map(|row| row.name.as_str()).collect()
}

fn run(s: &mut State, name: &str) -> Vec<Effect> {
    s.act(Action::Command(name.into()))
}

fn name(s: &mut State, text: &str) {
    assert!(matches!(s.top(), Some(Content::Named { .. })));
    s.input(text).unwrap();
}

/// Leaves the editor with yes.
fn saved(s: &mut State) -> Bouquets {
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Keep(..))));
    let effects = s.select("yes").unwrap();
    assert!(!s.is_editing());
    let bouquets = effects.into_iter().find_map(|effect| match effect {
        Effect::SaveBouquets(bouquets) => Some(*bouquets),
        _ => None,
    });
    bouquets.expect("nothing to save")
}

/// GUI-BEDIT-01, 05, 06, 09, 10, 13
#[test]
fn bouquets_are_made_renamed_hidden_and_removed() {
    let Some((mut s, _dir)) = editor("edit-bouquets") else { return };
    assert_eq!(names(&s), ["favorites.bouquetname", "Empty", "Acme"]);
    let rows = list(&s).1.rows();
    assert_eq!((rows[0].symbols.as_slice(), rows[0].dimmed), (["marker_tv"].as_slice(), false));
    assert_eq!((rows[1].symbols.len(), rows[1].dimmed), (0, true));
    // known by its name
    run(&mut s, "blue");
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    run(&mut s, "green");
    name(&mut s, "Empty");
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    run(&mut s, "green");
    name(&mut s, "New");
    assert_eq!((names(&s), list(&s).1.selected()), (vec!["favorites.bouquetname", "Empty", "New", "Acme"], 2));
    s.act(Action::PlayPause);
    assert_eq!(list(&s).1.rows()[2].symbols, ["marker_hidden"]);
    s.act(Action::Down);
    run(&mut s, "blue");
    let Some(Content::Named { named, .. }) = s.top() else { panic!() };
    assert_eq!(*named, Named::Bouquet(3));
    name(&mut s, "Mine");
    // it is one of the user now, so it can be moved
    assert_eq!((names(&s)[3], list(&s).1.selected()), ("Mine", 3));
    s.select("Empty").unwrap();
    s.act(Action::Back);
    run(&mut s, "red");
    s.select("no").unwrap();
    assert_eq!(names(&s).len(), 4);
    run(&mut s, "red");
    s.select("yes").unwrap();
    let bouquets = saved(&mut s);
    let kept: Vec<_> = bouquets.iter().map(|b| (b.name, b.user, b.hidden)).collect();
    assert_eq!(kept, [("Favorites", true, false), ("New", true, true), ("Mine", true, false)]);
    // and without changes there is no question
    choose(&mut s, "bouqueteditor.name");
    s.act(Action::Back);
    assert!(!s.is_editing() && matches!(s.top(), Some(Content::Page { .. })));
}

/// GUI-BEDIT-07, 08, 12, 21
#[test]
fn entries_are_moved_and_put_back() {
    let Some((mut s, _dir)) = editor("edit-move") else { return };
    run(&mut s, "yellow");
    assert_eq!(list(&s).1.rows()[0].lead, Some("btn_yellow"));
    // not among those of the providers
    s.act(Action::PageDown);
    assert_eq!((names(&s), list(&s).1.selected()), (vec!["Empty", "favorites.bouquetname", "Acme"], 1));
    run(&mut s, "red");
    assert!(matches!(s.top(), Some(Content::Edit { .. })));
    s.act(Action::Back);
    assert_eq!((names(&s)[0], list(&s).1.selected()), ("favorites.bouquetname", 0));
    s.select("Acme").unwrap();
    run(&mut s, "yellow");
    assert!(matches!(s.top(), Some(Content::Told(_))), "only by name");
    s.act(Action::Back);
    s.act(Action::Back);
    s.select("favorites").unwrap();
    assert_eq!(names(&s), ["Two", "One"]);
    run(&mut s, "yellow");
    s.act(Action::Down);
    s.act(Action::Confirm);
    assert_eq!((names(&s), list(&s).1.rows()[1].lead), (vec!["One", "Two"], None));
    s.act(Action::Back);
    let lists = s.lists.clone();
    // cancel and no
    s.act(Action::Back);
    s.act(Action::Back);
    assert!(s.is_editing());
    s.act(Action::Back);
    let effects = s.select("no").unwrap();
    assert!(!s.is_editing() && !effects.iter().any(|effect| matches!(effect, Effect::SaveBouquets(_))));
    choose(&mut s, "bouqueteditor.name");
    s.act(Action::Confirm);
    assert_eq!(names(&s), ["Two", "One"]);
    run(&mut s, "yellow");
    s.act(Action::Up);
    run(&mut s, "yellow");
    s.act(Action::Back);
    let order = saved(&mut s).channels(0, &lists, false);
    assert_eq!(order.iter().map(|id| lists.channels[id].name.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
}

/// GUI-BEDIT-15 to 20, 22, 25 to 27
#[test]
fn channels_of_a_bouquet() {
    let Some((mut s, _dir)) = editor("edit-channels") else { return };
    s.act(Action::Down);
    s.act(Action::Confirm);
    assert_eq!((list(&s).0, names(&s).len()), (Level::Channels, 0));
    assert!(run(&mut s, "red").is_empty() && run(&mut s, "yellow").is_empty());
    run(&mut s, "green");
    assert_eq!((list(&s).0, names(&s)), (Level::All, vec!["One", "Three", "Two"]));
    assert!(list(&s).1.rows()[0].event.starts_with("East, 11000 H"), "{:?}", list(&s).1.rows()[0]);
    s.act(Action::Confirm);
    s.act(Action::Confirm);
    assert_eq!((list(&s).1.rows()[1].lead, list(&s).1.selected()), (Some("btn_checked"), 2));
    s.select("One").unwrap();
    assert_eq!(list(&s).1.rows()[0].lead, None);
    for _ in 0..3 {
        run(&mut s, "red");
    }
    assert_eq!(names(&s), ["One", "Three", "Two"]);
    s.act(Action::Back);
    assert_eq!(names(&s), ["Three"]);
    // a new name, and that of the sender again
    run(&mut s, "blue");
    name(&mut s, "3");
    assert_eq!(names(&s), ["3"]);
    run(&mut s, "blue");
    name(&mut s, "");
    assert_eq!(names(&s), ["Three"]);
    assert!(s.act(Action::Confirm).iter().any(|effect| matches!(effect, Effect::Zap(_))));
    assert!(s.is_editing() && list(&s).1.rows()[0].marked);
    s.act(Action::Right);
    assert_eq!((names(&s), list(&s).1.title()), (vec!["One", "Two"], "Acme - TV"));
    s.act(Action::Right);
    assert_eq!(names(&s), ["Two", "One"]);
    run(&mut s, "mode");
    assert!(names(&s).is_empty() && list(&s).1.title().ends_with("Radio"));
    run(&mut s, "mode");
    run(&mut s, "red");
    s.select("yes").unwrap();
    assert_eq!(names(&s), ["One"]);
    assert!(s.screen_text().contains("Keys: red: bouqueteditor.delete"), "{}", s.screen_text());
    s.act(Action::Back);
    let lists = s.lists.clone();
    let bouquets = saved(&mut s);
    assert_eq!((bouquets.channels(0, &lists, false).len(), bouquets.channels(1, &lists, false).len()), (1, 1));
}

/// GUI-MENU-20, GUI-MENU-21
#[test]
fn channels_are_deleted_after_a_question() {
    let Some((mut s, _dir)) = service_page("delete-channels", tuners(Delivery::Dvbs)) else { return };
    assert_eq!(choose(&mut s, "reset_removed"), [Effect::DeleteChannels { gone_only: true }]);
    choose(&mut s, "reset_channels");
    assert_eq!(s.act(Action::Back), [Effect::Draw]);
    choose(&mut s, "reset_channels");
    assert!(s.select("yes").unwrap().contains(&Effect::DeleteChannels { gone_only: false }));
    // nothing is on without channels
    let empty = Arc::new(Lists::default());
    let effects = s.set_lists(empty.clone(), Reach::new(nn_dvb::Tuners::default(), empty));
    assert!(effects.contains(&Effect::LeaveLive) && s.tuner().is_none());
}

#[test]
fn a_recording_keeps_the_channels() {
    let Some((mut s, _dir)) = service_page("delete-recording", tuners(Delivery::Dvbs)) else { return };
    let channel = s.current().unwrap();
    let target = Target { channel, ..Default::default() };
    s.record_from_outside(target, 2_000_000).unwrap();
    choose(&mut s, "reset_removed");
    assert!(matches!(s.top(), Some(Content::Told(_))));
}
