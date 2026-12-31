use super::media::MediaOrder;
use super::quick::Order;
use super::tests::state;
use super::*;
use crate::films::News;
use crate::media::Track;
use nn_web::tv::{Cast, CastKind, Stage};
use std::time::Duration;

const S: fn(u64) -> Duration = Duration::from_secs;

fn cast(address: &str, kind: Option<CastKind>) -> Cast {
    Cast { address: address.into(), kind, title: "From the phone".into(), length: S(100), ..Cast::default() }
}

fn opened(effects: &[Effect]) -> Option<(u64, &str)> {
    effects.iter().rev().find_map(|effect| match effect {
        Effect::Film(FilmOrder::Open(id, film)) => Some((*id, film.address.as_str())),
        _ => None,
    })
}

fn tuned(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| matches!(effect, Effect::Zap(_)))
}

fn plays(s: &mut State, address: &str) -> u64 {
    let (taken, effects) = s.cast(cast(address, None));
    assert!(taken);
    let (id, played) = opened(&effects).unwrap();
    assert_eq!((played, s.casting().stage), (address, Stage::Opening));
    s.film_news(News::Opened(id, Box::default()));
    s.film_news(News::At(id, S(10), S(100)));
    id
}

#[test]
fn a_film_of_a_phone() {
    let Some(mut s) = state("cast-film") else { return };
    s.start();
    s.settings.set(nn_config::table::MOVIEPLAYER_REPEAT_ON, 1);
    plays(&mut s, "http://phone/a.mp4?x=1");
    let on = s.casting();
    assert_eq!((on.stage, on.at, on.length), (Stage::Plays, S(10), S(100)));
    assert!(s.hold_cast(true).0);
    assert_eq!(s.casting().stage, Stage::Stands);
    assert!(s.seek_cast(S(50)).0);
    assert_eq!((s.casting().stage, s.casting().at), (Stage::Plays, S(50)));
    // another one takes its place, and that is over at its end
    let id = plays(&mut s, "http://phone/b.mp4");
    let effects = s.film_news(News::Ended(id));
    assert!(tuned(&effects) && opened(&effects).is_none());
    assert_eq!((s.casting().stage, s.layers.len()), (Stage::Stopped, 0));
    assert!(!s.hold_cast(true).0 && !s.seek_cast(S(1)).0 && s.stop_cast().is_empty());
}

#[test]
fn not_while_the_viewer_watches_a_film() {
    let Some(mut s) = state("cast-busy") else { return };
    s.start();
    s.play_track(crate::media::Kind::Film, Track { address: "/m/a.mkv".into(), ..Track::default() });
    let (taken, effects) = s.cast(cast("http://phone/a.mp4", None));
    assert!(!taken && effects.is_empty() && s.film.is_some());
    // nor can the phone stop it
    assert!(s.stop_cast().is_empty() && s.film.is_some());
}

#[test]
fn songs_of_a_phone() {
    let Some(mut s) = state("cast-music") else { return };
    s.start();
    s.follow(Order::Media(MediaOrder::Music), 0);
    s.add_titles(vec![Track { address: "/m/own.mp3".into(), ..Track::default() }], false);
    let id = plays(&mut s, "http://phone/a.mp3");
    s.hold_cast(true);
    s.hold_cast(true);
    assert_eq!(s.casting().stage, Stage::Stands);
    s.hold_cast(false);
    assert_eq!(s.casting().stage, Stage::Plays);
    // the phone sends the next one, not the list
    let effects = s.film_news(News::Ended(id));
    assert!(opened(&effects).is_none() && !tuned(&effects) && s.cast_due().is_some());
    assert_eq!(s.casting().stage, Stage::Stopped);
    plays(&mut s, "http://phone/b.mp3");
    assert!(s.cast_due().is_none());
    let names: Vec<_> = s.titles().iter().map(|track| track.address.as_str()).collect();
    assert_eq!(names, ["/m/own.mp3", "http://phone/b.mp3"]);
    // nothing follows
    s.stop_cast();
    let due = s.cast_due().unwrap();
    assert!(tuned(&s.timeout(due)));
    assert_eq!((s.layers.len(), s.titles().len()), (0, 1));
}

#[test]
fn pictures_of_a_phone() {
    let Some(mut s) = state("cast-picture") else { return };
    s.start();
    for address in ["http://phone/a.jpg", "http://phone/b.jpg"] {
        assert!(s.cast(cast(address, Some(CastKind::Picture))).0);
        assert_eq!(s.casting().stage, Stage::Plays);
    }
    // it stays for a moment, as another one may follow
    assert!(!tuned(&s.stop_cast()) && !s.layers.is_empty());
    let due = s.cast_due().unwrap();
    assert!(tuned(&s.timeout(due)) && s.layers.is_empty());
}
