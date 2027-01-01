use super::tests::state;
use super::*;
use crate::films::Found;
use nn_record::MovieInfo;
use nn_record::library::Entry;
use std::time::{Duration, SystemTime};

/// Title, subtitle, series, genre and, if it was begun, when; the first one is the newest.
type Film = (&'static str, &'static str, &'static str, u32, u64);

const FILMS: [Film; 9] = [
    ("Two parts", "", "", 0x10, 0),
    ("Crime", "One | S01 E02", "", 0x15, 5),
    ("Match", "", "", 0x40, 0),
    ("News at eight", "", "News", 0x20, 0),
    ("Crime", "Two | S01 E01", "", 0x15, 9),
    ("Two parts", "", "", 0x10, 0),
    ("Animals", "", "", 0x91, 0),
    ("Alone", "", "Alone in a series", 0x10, 0),
    ("What", "", "", 0, 0),
];

fn library(name: &str) -> Vec<Entry> {
    let dir = std::env::temp_dir().join(format!("nn-wall-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let now = SystemTime::now();
    for (at, (title, subtitle, series, genre, begun)) in FILMS.into_iter().enumerate() {
        let path = dir.join(format!("{at}.ts"));
        std::fs::write(&path, "").unwrap();
        std::fs::write(path.with_extension("jpg"), "").unwrap();
        let time = now - Duration::from_secs(3600 * (at as u64 + 1));
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        let info = MovieInfo {
            title: title.into(),
            subtitle: subtitle.into(),
            series: series.into(),
            genre,
            minutes: 90,
            last_played: begun,
            stopped_at: begun as u32,
            ..MovieInfo::default()
        };
        info.save(&path).unwrap();
    }
    let mut scan = nn_record::library::Scan::start(vec![dir.clone()], true, Vec::new()).unwrap();
    let mut found = Vec::new();
    while !scan.is_done() {
        found.extend(scan.wait(Duration::from_secs(5)));
    }
    std::fs::remove_dir_all(dir).unwrap();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

fn with_wall(name: &str) -> Option<(State, Vec<Entry>)> {
    let mut s = state(name)?;
    s.start();
    s.settings.set(nn_config::table::MOVIEBROWSER_WALL, true);
    assert!(matches!(s.show_films().last(), Some(Effect::FindFilms(_))));
    let films = library(name);
    assert_eq!(s.films_found(Found::Some(films.clone())), [Effect::Draw]);
    s.films_found(Found::All(Vec::new()));
    Some((s, films))
}

fn screen(s: &State) -> &nn_ui::WallScreen {
    let Some(Content::FilmWall(wall)) = s.top() else { panic!("no wall") };
    &wall.screen
}

fn tiles(s: &State) -> Vec<(&str, &str)> {
    screen(s).tiles().map(|(shelf, tile)| (shelf, tile.caption.as_str())).collect()
}

fn go_to(s: &mut State, shelf: &str, caption: &str) {
    let at = tiles(s).iter().position(|tile| *tile == (shelf, caption)).unwrap();
    // as the viewer does it, one by one
    while screen(s).selected().unwrap() != at {
        let (here, _) = tiles(s)[screen(s).selected().unwrap()];
        s.act(if here == shelf { Action::Right } else { Action::Down });
    }
}

/// GUI-MOVIE-33, GUI-MOVIE-34
#[test]
fn shelves_of_films() {
    let Some((s, _)) = with_wall("shelves") else { return };
    let (first, rest) = (&tiles(&s)[..2], &tiles(&s)[2..]);
    assert_eq!(first, [("moviebrowser.wall_continue", "Crime"); 2]);
    assert_eq!(screen(&s).tiles().next().unwrap().1.line, "S01 E01 · Two");
    assert_eq!(rest[..2], [("moviebrowser.wall_newest", "Two parts"), ("moviebrowser.wall_newest", "Crime")]);
    let news = s.text("GENRE.NEWS.0");
    let sports = s.text("GENRE.SPORTS.0");
    let shelves = [
        ("moviebrowser.wall_movies", "Two parts"),
        ("moviebrowser.wall_series", "Crime"),
        ("moviebrowser.wall_series", "Alone in a series"),
        ("moviebrowser.wall_documentaries", "Animals"),
        (sports, "Match"),
        (news, "News"),
        ("moviebrowser.wall_other", "What"),
    ];
    assert_eq!(rest[9..], shelves);
    let lines: Vec<_> = screen(&s).tiles().skip(11).take(3).map(|(_, tile)| tile.line.as_str()).collect();
    assert_eq!(lines, ["moviebrowser.wall_parts", "moviebrowser.wall_episodes", "moviebrowser.wall_episodes"]);
}

/// GUI-MOVIE-34, GUI-MOVIE-36
#[test]
fn a_series_opens_and_closes() {
    let Some((mut s, films)) = with_wall("series") else { return };
    go_to(&mut s, "moviebrowser.wall_series", "Crime");
    assert_eq!(s.command("delete"), []);
    s.act(Action::Confirm);
    assert_eq!(tiles(&s), [("Crime", "S01 E02 · One"), ("Crime", "S01 E01 · Two")]);
    let info = &screen(&s).tiles().next().unwrap().1.info;
    assert!(info.starts_with("S01 E02 · One · Crime · ") && info.ends_with(" · moviebrowser.wall_minutes"), "{info}");
    s.act(Action::Right);
    // it goes on without the first one, and then not at all
    s.delete_film(films[1].path.clone());
    assert_eq!(tiles(&s), [("Crime", "S01 E01 · Two")]);
    s.act(Action::Back);
    assert_eq!(tiles(&s)[screen(&s).selected().unwrap()], ("moviebrowser.wall_series", "Crime"));
    s.act(Action::Confirm);
    s.delete_film(films[4].path.clone());
    assert!(
        !tiles(&s).contains(&("moviebrowser.wall_series", "Crime"))
            && tiles(&s).contains(&("moviebrowser.wall_movies", "Two parts"))
    );
    s.act(Action::Back);
    assert!(s.top().is_none());
}

/// GUI-MOVIE-20
#[test]
fn from_the_wall_to_the_list_and_back() {
    let Some((mut s, films)) = with_wall("view") else { return };
    go_to(&mut s, "moviebrowser.wall_movies", "Two parts");
    s.act(Action::Confirm);
    s.act(Action::Right);
    assert!(s.act(Action::Command("yellow".into())).contains(&Effect::SaveSettings));
    assert!(matches!(s.top(), Some(Content::Films(_))));
    assert_eq!(s.selected_film().map(|entry| &entry.path), Some(&films[5].path));
    s.act(Action::Down);
    s.act(Action::Command("yellow".into()));
    assert_eq!(tiles(&s)[screen(&s).selected().unwrap()], ("moviebrowser.wall_newest", "Animals"));
    // from here it is played as from the list
    let effects = s.act(Action::Confirm);
    assert!(effects.iter().any(|effect| matches!(effect, Effect::Film(crate::films::Order::Open(..)))), "{effects:?}");
}

#[test]
fn back_in_the_series_after_an_episode() {
    let Some((mut s, _)) = with_wall("episode") else { return };
    go_to(&mut s, "moviebrowser.wall_series", "Crime");
    for action in [Action::Confirm, Action::Right, Action::Confirm, Action::Confirm] {
        s.act(action);
    }
    s.film_news(crate::films::News::Opened(1, Box::default()));
    s.act(Action::Stop);
    assert_eq!(tiles(&s)[screen(&s).selected().unwrap()], ("Crime", "S01 E01 · Two"));
    let offered = |name: &str| screen(&s).commands().iter().any(|command| command.name == name);
    assert!(["about", "edit", "cut", "cover", "delete"].into_iter().all(offered));
    s.act(Action::Back);
    assert!(tiles(&s).len() > 2);
}

#[test]
fn a_wall_without_films() {
    let Some(mut s) = state("empty-wall") else { return };
    s.settings.set(nn_config::table::MOVIEBROWSER_WALL, true);
    s.show_films();
    s.films_found(Found::All(Vec::new()));
    assert_eq!((screen(&s).selected(), s.act(Action::Confirm)), (None, Vec::new()));
    assert_eq!(s.command("about"), []);
}
