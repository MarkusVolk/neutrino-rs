use super::film_tools::FilmsOrder;
use super::player::Here;
use super::setup::{Form, Place, Words};
use super::tests::{at, film, opened, orders, state, with_film};
use super::*;
use crate::films::{Edit, Note, Number, Text};
use nn_record::MovieInfo;
use nn_record::cut::Way;

/// Three films in the list.
fn films(name: &str) -> Option<State> {
    let mut s = state(name)?;
    let info = |title: &str, genre, series: &str, minutes| MovieInfo {
        title: title.into(),
        genre,
        series: series.into(),
        minutes,
        ..MovieInfo::default()
    };
    let films = [info("B", 0x14, "Tales", 30), info("a", 0x81, "", 90), info("C", 0x10, "Tales", 60)];
    s.library = films.into_iter().map(|info| film(&format!("{name}-{}", info.title), info)).collect();
    for (at, film) in s.library.iter_mut().enumerate() {
        film.size = at as u64;
    }
    s.show_films();
    Some(s)
}

fn list(s: &State) -> &FilmList {
    let list = s.layers.iter().rev().find_map(|layer| match &layer.content {
        Content::Films(list) => Some(list),
        _ => None,
    });
    list.expect("no list")
}

fn titles(s: &State) -> Vec<&str> {
    list(s).screen.rows().iter().map(|row| row.title.as_str()).collect()
}

/// GUI-MOVIE-17
#[test]
fn sorting_films() {
    let Some(mut s) = films("tools-sort") else { return };
    s.command("sort");
    assert!(matches!(s.top(), Some(Content::Choice { .. })));
    for (by, expected) in [("title", ["a", "B", "C"]), ("length", ["a", "C", "B"]), ("size", ["C", "a", "B"])] {
        assert!(s.films_order(FilmsOrder::Sort(by)).contains(&Effect::SaveSettings));
        assert_eq!(titles(&s), expected);
    }
}

/// GUI-MOVIE-18
#[test]
fn filtering_films() {
    let Some(mut s) = films("tools-filter") else { return };
    s.films_order(FilmsOrder::Sort("title"));
    s.command("filter");
    s.obey(Order::OfFilms(FilmsOrder::Filters(Some("genre"))), 0);
    let Some(Content::Choice { orders, .. }) = s.top() else { panic!("no values") };
    assert_eq!(orders.iter().flatten().count(), 2);
    s.obey(Order::OfFilms(FilmsOrder::Filter("genre:1".into())), 0);
    assert!(matches!(s.top(), Some(Content::Films(_))));
    assert_eq!(titles(&s), ["B", "C"]);
    assert!(s.films_title().ends_with(s.text("GENRE.MOVIE.0")));
    // what is chosen is what is seen
    s.act(Action::Up);
    let chosen = s.selected_film().unwrap().title().to_owned();
    assert!(chosen == titles(&s)[list(&s).screen.selected()]);
    s.films_order(FilmsOrder::Filter("series:Nothing".into()));
    assert!(titles(&s).len() == 1 && s.selected_film().is_none());
    s.films_order(FilmsOrder::Filter(String::new()));
    assert_eq!(titles(&s).len(), 3);
}

/// GUI-MOVIE-13, GUI-MOVIE-14, GUI-MOVIE-41
#[test]
fn several_films() {
    let Some(mut s) = films("tools-several") else { return };
    s.films_order(FilmsOrder::Sort("title"));
    while list(&s).screen.selected() > 0 {
        s.act(Action::Up);
    }
    s.act(Action::PlayPause);
    s.act(Action::PlayPause);
    assert_eq!(list(&s).marked_ones().len(), 2);
    assert_eq!(list(&s).screen.selected(), 2);
    assert_eq!(list(&s).screen.rows()[0].symbols, ["btn_checked"]);
    assert!(s.screen_text().contains("(marked)"));

    s.act(Action::Confirm);
    s.film_news(opened());
    assert_eq!(s.film.as_ref().unwrap().about().0, "a");
    s.film_news(crate::films::News::Ended(1));
    assert_eq!(s.film.as_ref().unwrap().about().0, "B");
    s.film_news(crate::films::News::Ended(2));
    assert!(s.film.is_none() && matches!(s.top(), Some(Content::Films(_))));

    while list(&s).screen.selected() > 0 {
        s.act(Action::Up);
    }
    s.act(Action::PlayPause);
    s.act(Action::PlayPause);
    s.command("delete");
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    s.act(Action::Left);
    let effects = s.act(Action::Confirm);
    assert_eq!(effects.iter().filter(|effect| matches!(effect, Effect::DeleteFilm(_))).count(), 2);
    assert_eq!(titles(&s), ["C"]);
}

#[test]
fn a_film_of_its_own_ends_the_marked_ones() {
    let Some(mut s) = films("tools-left") else { return };
    s.act(Action::PlayPause);
    s.act(Action::PlayPause);
    s.act(Action::Confirm);
    s.film_news(opened());
    assert_eq!(s.next_films.len(), 1);
    s.end_film();
    s.play_film("/x/other.ts".into(), MovieInfo::default(), false, Duration::ZERO);
    let id = s.films;
    s.film_news(crate::films::News::Ended(id));
    assert!(s.film.is_none());
}

#[test]
fn the_list_after_a_film_has_its_own_time() {
    let Some(mut s) = films("tools-time") else { return };
    s.viewing.wall_time = Some(Duration::from_secs(60));
    s.act(Action::Confirm);
    s.film_news(opened());
    // left over from the infobar
    s.close_at = Some(Instant::now());
    s.film_news(crate::films::News::Ended(s.films));
    assert!(matches!(s.top(), Some(Content::Films(_))));
    assert!(s.closing().is_some_and(|at| at > Instant::now() + Duration::from_secs(5)));
}

/// GUI-MOVIE-45, GUI-MOVIE-47, GUI-MOVIE-48
#[test]
fn what_is_known_about_films() {
    let Some(mut s) = films("tools-edit") else { return };
    s.films_order(FilmsOrder::Sort("title"));
    while list(&s).screen.selected() > 0 {
        s.act(Action::Up);
    }
    s.command("edit");
    let path = s.library[0].path.clone();
    let effects = s.put(Place::Film(Number::Rating), 75);
    let note = Note::Edit(Edit::Number(Number::Rating, 75));
    assert_eq!(orders(&effects), [crate::films::Order::Note(path, note)]);
    s.write(Words::Film(Text::Title));
    s.take_words(Words::Film(Text::Title), " Zebra ".into());
    assert!(matches!(s.top(), Some(Content::Form { form: Form::Film, .. })));
    assert_eq!(titles(&s), ["B", "C", "Zebra"]);
    // the same one is meant still
    assert_eq!(s.film_number(Number::Rating), 75);
    s.obey(Order::OfFilms(FilmsOrder::Series), 0);
    s.obey(Order::OfFilms(FilmsOrder::TakeSeries("Tales".into())), 0);
    assert!(s.library.iter().all(|film| film.info.as_ref().unwrap().series == "Tales"));
    let of_one = s.film_lines().len();
    s.act(Action::Back);

    while list(&s).screen.selected() > 0 {
        s.act(Action::Up);
    }
    s.act(Action::PlayPause);
    s.command("mark");
    s.command("edit");
    assert!(s.film_lines().len() < of_one);
    assert_eq!(orders(&s.put(Place::Film(Number::Age), 12)).len(), list(&s).marked_ones().len());
}

/// GUI-MOVIE-02, GUI-MOVIE-50, GUI-MOVIE-51
#[test]
fn marks_and_cuts() {
    let info = MovieInfo { title: "Film".into(), minutes: 90, ..MovieInfo::default() };
    let Some((mut s, path, _)) = with_film("tools-cut", info) else { return };
    s.film_news(opened());
    s.film_news(at(100));
    s.mark_here(Here::Skip);
    s.film_news(at(105));
    assert!(orders(&s.mark_here(Here::Skip)).is_empty(), "too short");
    s.act(Action::Back);
    s.mark_here(Here::Skip);
    s.film_news(at(400));
    assert_eq!(orders(&s.mark_here(Here::Skip)).len(), 1);
    s.film_news(at(1000));
    s.mark_here(Here::End);
    // it goes on nevertheless
    s.film_news(at(1001));
    assert!(s.film.is_some());
    s.act(Action::Back);
    s.act(Action::Stop);

    let info = s.selected_film().unwrap().info.clone().unwrap();
    assert_eq!((info.bookmarks[0].position, info.bookmarks[0].jump, info.end), (105, 295, 1000));
    s.command("cut");
    s.obey(Order::OfFilms(FilmsOrder::AskCut(Way::Without)), 0);
    let effects = s.act(Action::Confirm);
    assert!(effects.contains(&Effect::Cut(path.clone(), Way::Without)));
    assert!(matches!(s.top(), Some(Content::Busy(..))));
    s.cut_goes_on(50);
    assert!(s.act(Action::Back).contains(&Effect::StopCut));
    // until it has stopped nothing else is cut
    assert!(!s.films_order(FilmsOrder::Cut(Way::Shorten)).iter().any(|effect| matches!(effect, Effect::Cut(..))));
    s.cut_done(Some(""));
    assert!(matches!(s.top(), Some(Content::Films(_))));
    s.command("cut");
    s.obey(Order::OfFilms(FilmsOrder::Cut(Way::Shorten)), 0);
    s.cut_done(Some("no room"));
    assert!(s.cutting.is_none() && !matches!(s.top(), Some(Content::Films(_))));
    s.act(Action::Confirm);

    s.obey(Order::OfFilms(FilmsOrder::Marks), 0);
    s.obey(Order::OfFilms(FilmsOrder::Edit(Edit::Unmark(105))), 0);
    assert!(s.library[0].info.as_ref().unwrap().bookmarks.is_empty());
}

/// GUI-MOVIE-25
#[test]
fn a_cover_is_fetched_or_deleted() {
    let Some(mut s) = films("film-cover") else { return };
    let path = s.selected_film().unwrap().path.clone();
    let effects = s.command("cover");
    assert_eq!(effects[0], Effect::FetchCover(path.clone(), false));
    s.pop();
    let cover = path.with_extension("jpg");
    s.library.iter_mut().find(|entry| entry.path == path).unwrap().cover = Some(cover.clone());
    s.command("cover");
    assert_eq!(s.act(Action::Confirm), [Effect::Draw]);
    s.command("cover");
    let effects = s.choose(0);
    assert!(effects.contains(&Effect::DeleteCover(cover)), "{effects:?}");
    assert!(matches!(s.cover_changed()[..], [Effect::FindFilms(_)]));
}

#[test]
fn clients_reach_the_menu_of_an_entry() {
    let Some(mut s) = films("tools-options") else { return };
    assert!(s.screen_text().contains("options"));
    s.select("options").unwrap();
    assert!(matches!(s.top(), Some(Content::Choice { .. })));
    assert!(s.select("options").is_err());
}
