use super::tests::{plugin, state};
use super::*;
use crate::games::{Library, News, Order as Covers, Program};
use nn_games::{Game, System};
use programs::Order as Run;

const DOOM: &str = "type=1\nfullscreen=1\ncovers=GOG,Steam\ncover=DOOM (1993)";

fn system(id: &str, covers: &str) -> System {
    System { id: id.into(), name: id.to_uppercase(), covers: covers.into(), run: "/run.sh".into(), ..System::default() }
}

fn game(system: &str, title: &str, hardware: &str) -> Game {
    Game {
        system: system.into(),
        id: title.into(),
        file: format!("/games/{system}/{title}.zip").into(),
        title: title.into(),
        year: "1991".into(),
        hardware: hardware.into(),
        ..Game::default()
    }
}

fn library() -> Library {
    let mut games: Vec<_> = ["B1", "C2 (World)", "D3", "E4"].map(|title| game("arcade", title, "CPS / x")).into();
    games.extend([game("arcade", "F5", "Neo"), game("snes", "1942", ""), game("snes", "älter", "")]);
    let program = Program { found: plugin("doom", DOOM), cover: None, icon: Some("/doom.svg".into()) };
    Library { base: Some("/games".into()), games, programs: vec![program] }
}

/// The wall is on the screen.
fn wall(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.start();
    s.set_plugins(vec![plugin("doom", DOOM)]);
    s.set_systems(vec![system("arcade", "Arcade"), system("snes", "")], vec!["snes/älter".into(), "gone/x".into()]);
    s.act(Action::MainMenu);
    let effects = s.obey(Order::Games, 0);
    assert!(matches!(effects.last(), Some(Effect::FindGames(search)) if search.programs.len() == 1));
    assert_eq!(s.games_found(library()), [Effect::Draw]);
    assert_eq!(s.games_found(library()), []);
    Some(s)
}

fn screen(s: &State) -> &nn_ui::WallScreen {
    let Some(Content::Games(wall)) = s.top() else { panic!("no wall") };
    &wall.screen
}

/// `shelf: tile tile`
fn shelves(s: &State) -> Vec<String> {
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    for (shelf, tile) in screen(s).tiles() {
        match lines.last_mut() {
            Some((name, tiles)) if name == shelf => tiles.push(tile.caption.clone()),
            _ => lines.push((shelf.into(), vec![tile.caption.clone()])),
        }
    }
    lines.into_iter().map(|(shelf, tiles)| format!("{shelf}: {}", tiles.join(" "))).collect()
}

fn selected(s: &State) -> (String, String) {
    let (shelf, tile) = screen(s).tiles().nth(screen(s).selected().unwrap()).unwrap();
    (shelf.into(), tile.caption.clone())
}

/// GUI-GAME-04, GUI-GAME-06
#[test]
fn shelves_by_system_and_by_title() {
    let Some(mut s) = wall("games-shelves") else { return };
    let by_system = [
        "gamewall.recent: älter",
        "ARCADE: CPS: B1 C2 D3 E4",
        "ARCADE: gamewall.other: F5",
        "SNES: 1942 älter",
        "gamewall.programs: doom",
    ];
    assert_eq!(shelves(&s), by_system);
    s.act(Action::Command("yellow".into()));
    assert_eq!(shelves(&s), ["0-9: 1942", "B: B1", "C: C2", "D: D3 doom", "E: E4", "F: F5", "Ä: älter"]);
    assert_eq!(selected(&s), ("Ä".into(), "älter".into()));
    // the choice stays
    s.act(Action::Back);
    s.obey(Order::Games, 0);
    assert_eq!(shelves(&s).len(), 7);
}

/// GUI-GAME-05, GUI-GAME-12
#[test]
fn starts_a_game_and_comes_back_to_it() {
    let Some(mut s) = wall("games-start") else { return };
    s.act(Action::Down);
    s.act(Action::Right);
    let effects = s.act(Action::Confirm);
    let args = vec!["C2 (World)".into(), "/games/arcade/C2 (World).zip".into()];
    let start = Run::Start { script: "/run.sh".into(), args, exit_key: true };
    assert_eq!(effects.last(), Some(&Effect::Program(start)));
    assert!(s.is_away() && s.layers.is_empty());
    let effects = s.program_ended(Some(0));
    let recent = ["arcade/C2 (World)", "snes/älter", "gone/x"].map(String::from).to_vec();
    assert_eq!(effects[0], Effect::SavePlayed(recent));
    assert_eq!(shelves(&s)[0], "gamewall.recent: C2 älter");
    assert_eq!(selected(&s), ("ARCADE: CPS".into(), "C2".into()));
    // a new one may have come
    let moment = s.moment;
    assert!(s.tick(moment).iter().any(|e| matches!(e, Effect::FindGames(_))));
    assert!(!s.tick(moment).iter().any(|e| matches!(e, Effect::FindGames(_))));

    s.act(Action::Confirm);
    let effects = s.program_ended(Some(1));
    assert!(!effects.iter().any(|e| matches!(e, Effect::SavePlayed(_))));
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    screen(&s);
    s.act(Action::Back);
    assert!(matches!(s.top(), Some(Content::Page { .. })));
}

#[test]
fn starts_a_program() {
    let Some(mut s) = wall("games-program") else { return };
    let effects = s.select("doom").unwrap();
    assert!(matches!(effects.last(), Some(Effect::StartPlugin(found)) if found.stem == "doom"));
    s.start_program(&plugin("doom", DOOM));
    s.program_ended(None);
    assert_eq!(selected(&s), ("gamewall.programs".into(), "doom".into()));
    let text = s.screen_text();
    assert!(
        text.contains("--- gamewall.programs ---\n> 9. doom\n") && text.contains("green: gamewall.covers"),
        "{text}"
    );
}

/// GUI-GAME-07
#[test]
fn covers_fill_the_wall() {
    let Some(mut s) = wall("games-covers") else { return };
    let green = || Action::Command("green".into());
    let effects = s.act(green());
    let Some(Effect::Covers(Covers::Fetch(_, jobs))) = effects.last() else { panic!("{effects:?}") };
    // one system has no source
    assert_eq!(jobs.len(), 6);
    assert_eq!((jobs[5].title.as_str(), jobs[5].sources.as_str()), ("DOOM (1993)", "GOG,Steam"));
    assert!(jobs[5].file.ends_with("programs/doom.game"));
    let file = jobs[5].file.clone();
    s.cover_news(News::Done(Some((file, "/games/programs/doom.jpg".into()))));
    let picture = |s: &State, at: usize| screen(s).tiles().nth(at).unwrap().1.picture.clone();
    assert_eq!(picture(&s, 8), Some("/games/programs/doom.jpg".into()));
    // goes on without the wall
    s.act(Action::Back);
    let file = jobs[1].file.clone();
    s.cover_news(News::Done(Some((file, "/c2.jpg".into()))));
    s.obey(Order::Games, 0);
    assert_eq!(picture(&s, 2), Some("/c2.jpg".into()));
    assert_eq!(s.act(green()), [Effect::Covers(Covers::Stop)]);
    s.cover_news(News::Over);
    assert!(matches!(s.act(green()).last(), Some(Effect::Covers(Covers::Fetch(_, jobs))) if jobs.len() == 4));
}

/// GUI-GAME-08
#[test]
fn details_of_a_game() {
    let Some(mut s) = wall("games-details") else { return };
    s.act(Action::Down);
    s.act(Action::Right);
    s.act(Action::Info);
    let Some(Content::Told(told)) = s.top() else { panic!("no box") };
    assert_eq!(told.text(), "C2 (World)\n1991\nCPS / x\n/games/arcade/C2 (World).zip");
}

/// GUI-GAME-10, GUI-GAME-11
#[test]
fn without_any_game() {
    let Some(mut s) = wall("games-none") else { return };
    s.games_found(Library::default());
    let Some(Content::Choice { screen: list, .. }) = s.top() else { panic!("no list") };
    assert_eq!(list.items()[0].name, "doom");
    s.act(Action::Back);
    s.set_plugins(Vec::new());
    s.obey(Order::Games, 0);
    assert_eq!(s.games_found(Library::default()), []);
    assert_eq!(s.act(Action::Confirm), []);
    assert_eq!(screen(&s).selected(), None);
}
