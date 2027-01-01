use super::media::MediaOrder;
use super::quick::Order;
use super::tests::state;
use super::*;
use crate::films::{News, Tracks};
use crate::media::{Filter, Found, Goes, Item, Job, Kind, News as MediaNews, Place, Track};
use crate::online::{Found as OnlineFound, Hit};
use std::path::Path;
use std::time::Duration;

fn order(s: &mut State, order: MediaOrder) -> Vec<Effect> {
    s.follow(Order::Media(order), 0)
}

fn track(name: &str) -> Track {
    Track { address: format!("/m/{name}"), name: name.into(), ..Track::default() }
}

fn item(name: &str, goes: Goes) -> Item {
    Item { name: name.into(), goes, size: 1, time: 0, mode: Some(0o100_640) }
}

fn plays(name: &str, kind: Kind) -> Item {
    item(name, Goes::Plays(kind, track(name)))
}

/// The number of the last job, and the job.
fn job(effects: &[Effect]) -> Option<(u64, &Job)> {
    effects.iter().rev().find_map(|effect| match effect {
        Effect::Media(job @ (Job::Look(id, ..) | Job::Collect(id, ..) | Job::Stations(id, _))) => Some((*id, job)),
        _ => None,
    })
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

fn shows(s: &mut State, asked: &[Effect], place: &str, items: Vec<Item>) {
    let id = job(asked).unwrap().0;
    let place = Place::Dir(place.into());
    let above = Some(Place::Dir("/".into()));
    s.media_news(MediaNews::Found(id, Found { place, title: "Here".into(), above, items, trouble: None }));
}

fn disk(s: &mut State) -> &mut ListScreen {
    match &mut s.layers.last_mut().unwrap().content {
        Content::Disk(disk) => &mut disk.screen,
        _ => panic!("no files"),
    }
}

fn list(s: &State) -> &ListScreen {
    match &s.layers.last().unwrap().content {
        Content::Music(screen) | Content::Pictures(screen) => screen,
        _ => panic!("no list"),
    }
}

fn with_channel(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.start();
    Some(s)
}

/// Titles in the list, the first one plays.
fn with_music(name: &str) -> Option<(State, u64)> {
    let mut s = with_channel(name)?;
    order(&mut s, MediaOrder::Music);
    let effects = s.add_titles(vec![track("a.mp3"), track("b.mp3"), track("c.mp3")], true);
    let (id, address) = opened(&effects).unwrap();
    assert_eq!(address, "/m/a.mp3");
    assert!(effects.contains(&Effect::LeaveLive));
    Some((s, id))
}

/// GUI-FILE-02, 04, 07, 08, 09, 12
#[test]
fn looking_for_files() {
    let Some(mut s) = with_channel("disk") else { return };
    let asked = order(&mut s, MediaOrder::Files(Kind::Film));
    let (_, wanted) = job(&asked).unwrap();
    assert!(matches!(wanted, Job::Look(_, Place::Dir(_), Filter { kind: Some(Kind::Film), all: false })));
    let folder = |name: &str| item(name, Goes::Into(Place::Dir(format!("/films/{name}").into())));
    shows(&mut s, &asked, "/films", vec![plays("b.mkv", Kind::Film), folder("sub"), plays("a.mkv", Kind::Film)]);
    // the news of an older question change nothing
    let place = Place::Dir("/old".into());
    s.media_news(MediaNews::Found(0, Found { place, title: String::new(), above: None, items: vec![], trouble: None }));
    assert_eq!(disk(&mut s).rows().len(), 3);
    assert_eq!(disk(&mut s).title(), "Here");
    let at = |s: &mut State, name: &str| disk(s).rows().iter().position(|row| row.name == name).unwrap();
    s.act(Action::Digit(7));
    assert_eq!(disk(&mut s).selected(), at(&mut s, "sub"));
    let into = s.act(Action::Right);
    assert!(matches!(job(&into), Some((_, Job::Look(_, Place::Dir(dir), _))) if dir.ends_with("sub")));
    shows(&mut s, &into, "/films/sub", vec![plays("c.mkv", Kind::Film)]);
    let up = s.act(Action::Left);
    shows(&mut s, &up, "/films", vec![plays("a.mkv", Kind::Film), folder("sub"), folder("zoo")]);
    assert_eq!(disk(&mut s).selected(), at(&mut s, "sub"));
    let all = s.act(Action::Command("blue".into()));
    assert!(matches!(job(&all), Some((_, Job::Look(_, _, Filter { all: true, .. })))));
    shows(&mut s, &all, "/films", vec![plays("a.mkv", Kind::Film), folder("sub"), folder("zoo")]);
    let before = s.settings.get(table::FILEBROWSER_SORTMETHOD);
    assert!(s.act(Action::Command("red".into())).contains(&Effect::SaveSettings));
    assert_ne!(s.settings.get(table::FILEBROWSER_SORTMETHOD), before);
    let (sub, zoo) = (at(&mut s, "sub"), at(&mut s, "zoo"));
    for at in [sub, zoo] {
        disk(&mut s).select(at);
        s.act(Action::Command("yellow".into()));
    }
    let taken = s.act(Action::Confirm);
    let (id, Job::Collect(_, chosen, Kind::Film, false)) = job(&taken).unwrap() else { panic!("nothing taken") };
    assert_eq!(chosen.len(), 2);
    // reading them can be ended
    assert!(s.act(Action::Back).contains(&Effect::Media(Job::Stop)));
    assert!(opened(&s.media_news(MediaNews::Collected(id, Kind::Film, vec![track("a.mkv")], false))).is_none());
    assert_eq!(disk(&mut s).rows().len(), 3);
}

/// In the audio player OK takes a directory, too.
#[test]
fn adding_a_directory_of_music() {
    let Some((mut s, _)) = with_music("disk-music") else { return };
    let asked = s.act(Action::Command("green".into()));
    let folder = item("album", Goes::Into(Place::Dir("/music/album".into())));
    shows(&mut s, &asked, "/music", vec![folder]);
    // where there are only directories the first one is marked, and OK goes into it
    assert_eq!((disk(&mut s).rows().len(), disk(&mut s).selected()), (2, 1));
    let into = s.act(Action::Confirm);
    assert!(matches!(job(&into), Some((_, Job::Look(_, Place::Dir(dir), _))) if dir.ends_with("album")));
    shows(&mut s, &into, "/music/album", vec![plays("d.mp3", Kind::Music), plays("e.mp3", Kind::Music)]);
    assert_eq!(disk(&mut s).selected(), 0);
    // the row itself is nothing to mark or to delete
    s.act(Action::Command("yellow".into()));
    assert!(s.act(Action::Mute).is_empty());
    let taken = s.act(Action::Confirm);
    let (id, Job::Collect(_, chosen, Kind::Music, false)) = job(&taken).unwrap() else { panic!("nothing taken") };
    assert_eq!(chosen, &[Goes::Into(Place::Dir("/music/album".into()))]);
    s.media_news(MediaNews::Collected(id, Kind::Music, vec![track("d.mp3"), track("e.mp3")], false));
    assert_eq!((list(&s).rows().len(), list(&s).selected()), (5, 3));
}

/// GUI-FILE-11
#[test]
fn deleting_a_file() {
    let Some(mut s) = with_channel("disk-delete") else { return };
    let asked = order(&mut s, MediaOrder::Files(Kind::Film));
    shows(&mut s, &asked, "/films", vec![plays("a.mkv", Kind::Film)]);
    let delete = Effect::Media(Job::Delete("/m/a.mkv".into()));
    s.act(Action::Mute);
    assert!(!s.act(Action::Back).contains(&delete));
    s.act(Action::Mute);
    assert!(s.act(Action::Command("green".into())).contains(&delete));
    assert!(job(&s.media_news(MediaNews::Done(Ok(())))).is_some());
}

/// GUI-PLAY-01, 02, 03, 24, 26
#[test]
fn films_one_after_the_other() {
    let Some(mut s) = with_channel("reel") else { return };
    s.settings.set(table::MOVIEPLAYER_REPEAT_ON, 0);
    let asked = order(&mut s, MediaOrder::Files(Kind::Film));
    shows(&mut s, &asked, "/m", vec![plays("a.mkv", Kind::Film)]);
    let taken = s.act(Action::Confirm);
    let tracks = vec![track("a.mkv"), track("b.mkv")];
    let effects = s.media_news(MediaNews::Collected(job(&taken).unwrap().0, Kind::Film, tracks, false));
    assert!(s.layers.iter().all(|layer| !matches!(layer.content, Content::Disk(_))));
    assert_eq!(s.settings.get(table::NETWORK_NFS_MOVIEDIR), "/m");
    let (id, address) = opened(&effects).unwrap();
    assert_eq!(address, "/m/a.mkv");
    s.film_news(News::Opened(id, Box::<Tracks>::default()));
    let next = s.act(Action::ChannelUp);
    let (id, address) = opened(&next).unwrap();
    assert_eq!(address, "/m/b.mkv");
    s.film_news(News::Opened(id, Box::default()));
    let back = s.act(Action::ChannelDown);
    let (id, _) = opened(&back).unwrap();
    s.film_news(News::Opened(id, Box::default()));
    let next = s.film_news(News::Ended(id));
    let (id, address) = opened(&next).unwrap();
    assert_eq!(address, "/m/b.mkv");
    assert!(!tuned(&next));
    s.film_news(News::Opened(id, Box::default()));
    // where it was started from comes back
    let end = s.film_news(News::Ended(id));
    assert!(tuned(&end) && opened(&end).is_none());
    assert_eq!(disk(&mut s).rows().len(), 1);

    s.start_reel(vec![track("a.mkv"), track("b.mkv")], 1);
    s.set_repeat(2);
    let next = s.film_news(News::Ended(s.films));
    assert_eq!(opened(&next).unwrap().1, "/m/a.mkv");
    s.set_repeat(1);
    let next = s.film_news(News::Ended(s.films));
    assert_eq!(opened(&next).unwrap().1, "/m/a.mkv");
    // something else ends it all
    s.zap_to(1);
    assert!(s.media.reel.is_none() && s.film.is_none());
}

/// GUI-PLAY-63, 64
#[test]
fn the_running_list_is_changed() {
    let Some(mut s) = with_channel("reel-changed") else { return };
    s.settings.set(table::MOVIEPLAYER_REPEAT_ON, 0);
    let names = |s: &mut State| {
        let Some(Content::Reel(screen)) = s.top() else { panic!("no list") };
        screen.rows().iter().map(|row| row.name.clone() + if row.marked { "*" } else { "" }).collect::<Vec<_>>()
    };
    s.start_reel(vec![track("b.mkv"), track("a.mkv"), track("c.mkv")], 0);
    s.film_news(News::Opened(s.films, Box::default()));
    s.show_reel();
    assert_eq!(names(&mut s), ["b.mkv*", "a.mkv", "c.mkv"]);
    s.command("sort");
    s.command("sort");
    assert_eq!(names(&mut s), ["a.mkv", "b.mkv*", "c.mkv"]);
    // the film goes on without its place, and what follows is the one after it
    s.command("remove");
    assert_eq!(names(&mut s), ["a.mkv", "c.mkv"]);
    let asked = s.command("add");
    shows(&mut s, &asked, "/m", vec![plays("d.mkv", Kind::Film)]);
    let taken = s.act(Action::Confirm);
    let added = MediaNews::Collected(job(&taken).unwrap().0, Kind::Film, vec![track("d.mkv")], false);
    assert!(opened(&s.media_news(added)).is_none() && s.film.is_some());
    assert_eq!(names(&mut s), ["a.mkv", "c.mkv", "d.mkv"]);
    let next = s.film_news(News::Ended(s.films));
    assert_eq!(opened(&next).unwrap().1, "/m/c.mkv");
    s.show_reel();
    s.command("shuffle");
    assert!(names(&mut s).contains(&"c.mkv*".to_owned()));
    for _ in 0..5 {
        s.command("remove");
    }
    assert_eq!(names(&mut s).len(), 1);
    assert!(opened(&s.act(Action::Confirm)).is_some() && !matches!(s.top(), Some(Content::Reel(_))));
}

/// GUI-MUSIC-01, 05, 06, 09, 17, 18
#[test]
fn music_goes_from_title_to_title() {
    let Some((mut s, id)) = with_music("music") else { return };
    s.settings.set(table::AUDIOPLAYER_REPEAT_ON, false);
    s.settings.set(table::AUDIOPLAYER_FOLLOW, true);
    s.film_news(News::Opened(id, Box::default()));
    s.film_news(News::At(id, Duration::from_secs(3), Duration::from_secs(63)));
    s.film_news(News::About(id, vec![("TITLE".into(), "Song".into()), ("artist".into(), "Band".into())]));
    assert_eq!(list(&s).rows()[0].name, "Band, Song");
    assert_eq!(list(&s).below().unwrap()[0].0, "1. Band, Song");
    assert!(!list(&s).rows()[0].event.is_empty());
    assert!(s.act(Action::PlayPause).contains(&Effect::Film(FilmOrder::Speed(0))));
    assert!(s.act(Action::Confirm).contains(&Effect::Film(FilmOrder::Speed(1))));
    assert_eq!(opened(&s.film_news(News::Ended(id))).unwrap().1, "/m/b.mp3");
    assert_eq!(list(&s).selected(), 1);
    // news of the one before are late
    assert!(s.film_news(News::Ended(id)).is_empty());
    assert_eq!(opened(&s.act(Action::Right)).unwrap().1, "/m/c.mp3");
    let end = s.film_news(News::Ended(s.films));
    assert!(end.contains(&Effect::Film(FilmOrder::Close)) && !tuned(&end));
    assert!(tuned(&s.act(Action::Back)));
    assert!(s.layers.is_empty() && !s.media.is_tv_gone);
    // the list is still there
    order(&mut s, MediaOrder::Music);
    assert_eq!(list(&s).rows().len(), 3);
    assert!(!tuned(&s.act(Action::Back)));
}

#[test]
fn the_picture_beside_a_title() {
    let Some((mut s, _)) = with_music("beside") else { return };
    let dir = std::env::temp_dir().join(format!("nn-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str| std::fs::write(dir.join(name), "").unwrap();
    let music = |name: &str| Track { address: dir.join(name).to_string_lossy().into_owned(), ..track(name) };
    ["1. One.mp3", "1. One.jpg", "2.mp3", "folder.jpg"].into_iter().for_each(write);
    s.set_radio_picture("/pictures/radiomode.jpg".into());
    s.play_these(vec![music("1. One.mp3"), music("2.mp3")], 0);
    assert_eq!(s.cover_on(), Some(dir.join("1. One.jpg")));
    // it is large beside the list, and the label of the record takes its place if there is none
    assert_eq!(s.cover_beside().unwrap().0.path, dir.join("1. One.jpg"));
    let wanted = s.skin.pictures.next().unwrap();
    s.skin.pictures.put(wanted, None);
    assert_eq!(s.cover_beside().unwrap().0.path, Path::new("/pictures/turntable_label.png"));
    s.play_title(1);
    assert_eq!(s.cover_on(), Some(dir.join("folder.jpg")));
    std::fs::remove_file(dir.join("folder.jpg")).unwrap();
    let inside = format!("inside://{}", dir.join("2.mp3").display());
    assert!(s.play_title(1).contains(&Effect::Media(Job::Picture(inside.clone()))));
    assert_eq!(s.cover_on(), None);
    let loaded = dir.join("loaded");
    std::fs::write(&loaded, "").unwrap();
    s.media_news(MediaNews::Picture(inside, Some(loaded.clone())));
    assert_eq!(s.cover_on(), Some(loaded));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The screensaver covers the record and the list, and stays from title to title until a key.
#[test]
fn the_screensaver_over_the_record() {
    let Some((mut s, id)) = with_music("record-saver") else { return };
    s.set_radio_picture("/pictures/radiomode.jpg".into());
    s.film_news(News::Opened(id, Box::default()));
    s.turn_deck(Instant::now() + Duration::from_secs(21));
    assert!(s.deck_is_full());
    let due = s.saver_due().expect("it comes while a title plays");
    s.timeout(due);
    assert!(s.is_saving() && !s.deck_is_full() && s.deck_due().is_none());
    let (id, _) = opened(&s.film_news(News::Ended(id))).expect("the next title");
    assert!(s.is_saving());
    s.film_news(News::Opened(id, Box::default()));
    assert!(s.is_saving(), "it goes with the next title");
    let selected = list(&s).selected();
    s.act(Action::Down);
    assert!(!s.is_saving() && !s.deck_is_full() && list(&s).selected() == selected);
    assert!(s.saver_due().is_some_and(|at| at > Instant::now() + Duration::from_secs(60)));
}

#[test]
fn a_record_turns_while_music_plays() {
    let Some((mut s, id)) = with_music("turntable") else { return };
    let is_far = |due: Option<Instant>| due.is_some_and(|at| at > Instant::now() + Duration::from_secs(10));
    s.set_radio_picture("/pictures/radiomode.jpg".into());
    assert_eq!(s.deck_due(), None, "it turns before the title has begun");
    s.film_news(News::Opened(id, Box::default()));
    assert!(is_far(s.deck_due()));
    s.act(Action::PlayPause);
    assert_eq!(s.deck_due(), None);
    s.act(Action::PlayPause);
    // without a key it fills the screen, and the first one brings the list back
    let later = Instant::now() + Duration::from_secs(21);
    s.turn_deck(later);
    assert!(s.deck_is_full());
    let next = s.deck_due().unwrap();
    assert!(next > later && next < later + Duration::from_secs(1));
    assert!(is_far(s.saver_due()), "the screensaver comes later");
    s.act(Action::PlayPause);
    assert!(s.deck_is_full() && s.deck_due().is_none() && s.saver_due().is_some());
    s.act(Action::PlayPause);
    assert!(s.deck_is_full() && s.deck_due().is_some());
    let selected = list(&s).selected();
    s.act(Action::Down);
    assert!(!s.deck_is_full() && list(&s).selected() == selected);
    s.act(Action::Down);
    assert_ne!(list(&s).selected(), selected);
    s.settings.set(table::AUDIOPLAYER_TURNTABLE, false);
    assert_eq!(s.deck_due(), None);
    s.settings.set(table::AUDIOPLAYER_TURNTABLE, true);
    s.command("stop");
    assert_eq!(s.deck_due(), None);
}

/// GUI-MUSIC-08, 12, 13
#[test]
fn the_list_of_titles() {
    let Some((mut s, _)) = with_music("titles") else { return };
    s.act(Action::Digit(3));
    assert_eq!(list(&s).selected(), 2);
    s.media.jukebox = std::mem::take(&mut s.media.jukebox);
    s.act(Action::Command("blue".into()));
    assert_eq!(list(&s).rows()[0].name, "a.mp3");
    assert!(list(&s).rows()[0].marked);
    // without the title that plays, the next one is the first
    s.act(Action::Command("red".into()));
    assert_eq!(list(&s).rows().len(), 2);
    let next = s.film_news(News::Ended(s.films));
    assert!(opened(&next).is_some() && list(&s).rows()[0].marked);
    assert!(s.act(Action::Command("yellow".into())).contains(&Effect::Film(FilmOrder::Close)));
    assert!(s.titles().is_empty());
}

/// GUI-MUSIC-22: something else that is on ends the music and its screens.
#[test]
fn a_zap_ends_the_music() {
    let Some((mut s, _)) = with_music("music-zap") else { return };
    let effects = s.zap_to(1);
    let at = |order| effects.iter().position(|effect| matches!(effect, Effect::Film(is) if *is == order));
    // only what is closed can be given back
    assert!(at(FilmOrder::Close).unwrap() < at(FilmOrder::Trim).unwrap() && tuned(&effects));
    assert!(s.layers.is_empty() && !s.jukebox_plays());
}

#[test]
fn music_that_cannot_be_played() {
    let Some((mut s, id)) = with_music("music-broken") else { return };
    s.film_news(News::Failed(id, "broken".into()));
    assert!(!s.jukebox_plays() && !matches!(s.layers.last().unwrap().content, Content::Music(_)));
}

/// GUI-MUSIC-23, 24
#[test]
fn stations_of_the_internet() {
    let Some(mut s) = with_channel("stations") else { return };
    order(&mut s, MediaOrder::Radio);
    let asked = order(&mut s, MediaOrder::Stations(crate::media::Source::Directory("deutsch".into())));
    s.settings.set(table::INETRADIO_AUTOSTART, true);
    let effects = s.media_news(MediaNews::Stations(job(&asked).unwrap().0, Ok(vec![track("x"), track("y")])));
    let (id, _) = opened(&effects).unwrap();
    s.settings.set(table::AUDIOPLAYER_ENABLE_SC_METADATA, true);
    s.film_news(News::Opened(id, Box::default()));
    s.film_news(News::About(id, vec![("icy-title".into(), "Now".into()), ("title".into(), "Other".into())]));
    assert_eq!(list(&s).below().unwrap()[1].0, "Now");
    assert_eq!(list(&s).rows()[0].name, "x");
    // it is recorded while another one may play
    let record = |s: &mut State| s.act(Action::Command("record".into()));
    let taped = record(&mut s);
    let Some(Effect::RecordRadio(tape, job)) = taped.iter().find(|e| matches!(e, Effect::RecordRadio(..))) else {
        panic!("not recorded")
    };
    assert_eq!((job.address.as_str(), job.station.as_str()), ("/m/x", "x"));
    assert_eq!(list(&s).rows()[0].symbols, ["marker_record"]);
    assert_eq!(record(&mut s), [Effect::StopLoad(*tape)]);
    s.loaded(crate::loads::News::Heard(*tape, Ok(3)));
    assert!(list(&s).rows()[0].symbols.is_empty());
    // a station that ends is not followed by the next one
    assert!(opened(&s.film_news(News::Ended(id))).is_none());
}

/// GUI-PIC-02, 04, 05, 06, 07, 11, 12
#[test]
fn pictures_and_a_slide_show() {
    let Some(mut s) = with_channel("pictures") else { return };
    order(&mut s, MediaOrder::Pictures);
    let old = Track { time: 5, ..track("b.jpg") };
    s.add_pictures(vec![Track { time: 9, ..track("a.jpg") }, old], false);
    assert!(s.act(Action::Confirm).contains(&Effect::LeaveLive));
    let shown = |s: &State| match &s.layers.last().unwrap().content {
        Content::Photo(screen) => screen.path().unwrap().to_owned(),
        _ => panic!("no picture"),
    };
    assert_eq!(shown(&s), Path::new("/m/a.jpg"));
    s.act(Action::Right);
    assert_eq!(shown(&s), Path::new("/m/b.jpg"));
    s.act(Action::Digit(3));
    // the arrows move it now
    s.act(Action::Right);
    assert_eq!(shown(&s), Path::new("/m/b.jpg"));
    s.act(Action::Confirm);
    assert!(s.slide_due().is_none());
    s.act(Action::PlayPause);
    let due = s.slide_due().unwrap();
    s.timeout(due);
    assert_eq!(shown(&s), Path::new("/m/a.jpg"));
    s.act(Action::Mute);
    assert!(s.slide_due().is_none());
    let gone = s.act(Action::Command("green".into()));
    assert!(gone.contains(&Effect::Media(Job::Delete("/m/a.jpg".into()))));
    assert_eq!(shown(&s), Path::new("/m/b.jpg"));
    assert!(!tuned(&s.act(Action::Back)));
    assert_eq!(list(&s).rows().len(), 1);
    s.add_pictures(vec![Track { time: 1, ..track("c.jpg") }], false);
    s.gallery_command("sort");
    assert_eq!(list(&s).rows()[0].name, "c.jpg");
    assert!(tuned(&s.act(Action::Back)));
}

/// GUI-UPNP-06, 08, 13
#[test]
fn music_from_a_server() {
    let Some(mut s) = with_channel("upnp") else { return };
    let asked = order(&mut s, MediaOrder::Servers);
    assert!(matches!(job(&asked), Some((_, Job::Look(_, Place::Servers, Filter { kind: None, .. })))));
    shows(&mut s, &asked, "/server", vec![plays("a", Kind::Music), plays("b", Kind::Music), plays("c", Kind::Picture)]);
    let b = disk(&mut s).rows().iter().position(|row| row.name == "b").unwrap();
    disk(&mut s).select(b);
    assert_eq!(opened(&s.act(Action::Confirm)).unwrap().1, "/m/b");
    // it goes on beside the folder
    assert!(s.act(Action::Back).iter().all(|effect| !matches!(effect, Effect::Film(_) | Effect::Zap(_))));
    assert!(s.jukebox_plays());
    // and with a picture on the screen
    let c = disk(&mut s).rows().iter().position(|row| row.name == "c").unwrap();
    disk(&mut s).select(c);
    s.act(Action::Confirm);
    s.act(Action::Back);
    assert!(s.jukebox_plays());
    let end = s.act(Action::Back);
    assert!(end.contains(&Effect::Film(FilmOrder::Close)) && tuned(&end));
}

fn hit(title: &str) -> Hit {
    Hit { title: title.into(), address: format!("https://a/{title}"), ..Hit::default() }
}

/// The number of the search for the programme that is shown.
fn asks_online(s: &mut State) -> Option<u64> {
    let effects = s.act(Action::Command("green".into()));
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Media(Job::Online(id, wanted)) => Some((*id, wanted.title.as_str())),
            _ => None,
        })
        .map(|(id, title)| {
            assert_eq!(title, "Now");
            id
        })
}

#[test]
fn what_is_over_is_loaded() {
    let Some(mut s) = super::tests::with_bar("load") else { return };
    s.show_running(1);
    let (channel, entry) = s.shown_programme().unwrap();
    s.act(Action::Back);
    s.tick(Moment { now: entry.end() + 60, right: true });
    s.show_about(channel, entry.clone());
    let record = |s: &mut State| s.act(Action::Command("red".into()));
    let asked = |effects: &[Effect]| {
        effects.iter().find_map(|effect| match effect {
            Effect::Media(Job::Online(id, _)) => Some(*id),
            _ => None,
        })
    };
    let load = |effects: &[Effect]| {
        effects.iter().find_map(|effect| match effect {
            Effect::Load(id, job) => Some((*id, job.address.clone(), job.programme.title.clone())),
            _ => None,
        })
    };
    let id = asked(&record(&mut s)).unwrap();
    let found = OnlineFound { is_certain: true, sure: Some(hit("x")), all: vec![hit("x")] };
    let effects = s.media_news(MediaNews::Online(id, Ok(found)));
    assert_eq!(load(&effects), Some((1, "https://a/x".into(), "Now".into())));
    assert_eq!(s.timer_symbols(channel, &entry), ["marker_record"]);
    assert!(s.load_online(channel, &entry, &hit("x"), true).is_empty());
    s.act(Action::Back);
    // the same key takes it back
    assert!(record(&mut s).contains(&Effect::StopLoad(1)));
    assert!(s.timer_symbols(channel, &entry).is_empty());
    s.act(Action::Back);
    // one that the viewer picks keeps its own name
    let id = asked(&record(&mut s)).unwrap();
    s.media_news(MediaNews::Online(id, Ok(OnlineFound { all: vec![hit("y"), hit("z")], ..OnlineFound::default() })));
    s.act(Action::Down);
    assert_eq!(load(&s.act(Action::Confirm)), Some((2, "https://a/z".into(), "z".into())));
    s.act(Action::Back);
    assert!(s.loaded(crate::loads::News::Done(1, Err("late".into()))).is_empty());
    s.loaded(crate::loads::News::Done(2, Err("no".into())));
    assert!(matches!(s.top(), Some(Content::Told(_))) && s.timer_symbols(channel, &entry).is_empty());
}

#[test]
fn a_programme_from_the_media_libraries() {
    let Some(mut s) = super::tests::with_bar("online") else { return };
    s.show_running(1);
    let id = asks_online(&mut s).unwrap();
    assert!(matches!(s.top(), Some(Content::Busy(..))));
    // nobody waits for it any more
    s.act(Action::Back);
    let found = OnlineFound { is_certain: true, sure: Some(hit("x")), all: vec![hit("x")] };
    assert!(s.media_news(MediaNews::Online(id, Ok(found.clone()))).is_empty());
    let id = asks_online(&mut s).unwrap();
    let effects = s.media_news(MediaNews::Online(id, Ok(found)));
    assert_eq!(opened(&effects).unwrap().1, "https://a/x");
    s.leave_film();
    assert!(matches!(s.top(), Some(Content::About(_))));
    // the same when the viewer picks one
    let id = asks_online(&mut s).unwrap();
    s.media_news(MediaNews::Online(id, Ok(OnlineFound { all: vec![hit("y"), hit("z")], ..OnlineFound::default() })));
    s.act(Action::Down);
    assert_eq!(opened(&s.act(Action::Confirm)).unwrap().1, "https://a/z");
    assert!(s.leave_film().contains(&Effect::Draw));
    assert!(matches!(s.top(), Some(Content::About(_))));
    let id = asks_online(&mut s).unwrap();
    s.media_news(MediaNews::Online(id, Ok(OnlineFound::default())));
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
}

#[test]
fn the_library_beside_the_tuner() {
    use crate::loads::News;
    let Some(mut s) = super::tests::with_timers("beside-tuner") else { return };
    super::tests::with_programmes(&mut s, 0, &[(999_000, 5400, "Now"), (1_020_000, 5400, "Later")]);
    let channel = s.channels[0];
    let programme = |s: &mut State, at: usize| s.programmes.list(channel).swap_remove(at);
    let sure = || OnlineFound { is_certain: true, sure: Some(hit("x")), all: vec![hit("x")] };
    let looks = |effects: &[Effect]| {
        effects
            .iter()
            .any(|e| matches!(e, Effect::LookBeside(_, entry, wanted) if entry.title == "Now" && wanted.title == "Now"))
    };
    let recording =
        |effects: &[Effect]| effects.iter().find_map(|e| if let Effect::Record(id, _) = e { Some(*id) } else { None });
    let loading =
        |effects: &[Effect]| effects.iter().find_map(|e| if let Effect::Load(id, _) = e { Some(*id) } else { None });
    let whole = |id, is_whole| News::Done(id, Ok(nn_record::fetch::Fetched { path: PathBuf::from("/f.ts"), is_whole }));
    let record = |s: &mut State| s.act(Action::Command("record".into()));

    let now = programme(&mut s, 0);
    let effects = record(&mut s);
    assert!(looks(&effects));
    let id = recording(&effects).unwrap();
    s.recording_news(crate::recorder::News::Started(id, PathBuf::from("/t.ts")));
    let load = loading(&s.loaded(News::Found(channel, Box::new(now.clone()), sure()))).unwrap();
    // the tuner goes on if the library fails, and nobody is told
    let layers = s.layers.len();
    let effects = s.loaded(News::Done(load, Err("no".into())));
    assert!(!effects.contains(&Effect::DropRecording(id)) && s.layers.len() == layers);
    let load = loading(&s.loaded(News::Found(channel, Box::new(now.clone()), sure()))).unwrap();
    assert!(!s.loaded(whole(load, false)).contains(&Effect::DropRecording(id)));
    s.act(Action::Back);
    // it may have come with the programme
    assert!(!looks(&s.tick(Moment { now: now.end() - 1, right: true })));
    assert!(looks(&s.tick(Moment { now: now.end(), right: true })));
    assert!(!looks(&s.tick(Moment { now: now.end() + 1, right: true })));
    let load = loading(&s.loaded(News::Found(channel, Box::new(now.clone()), sure()))).unwrap();
    assert!(s.loaded(whole(load, true)).contains(&Effect::DropRecording(id)));
    s.recording_news(crate::recorder::News::Ended(id));
    assert!(!s.is_recording());
    // what is no longer recorded is not loaded
    assert!(s.loaded(News::Found(channel, Box::new(now), sure())).is_empty());

    s.tick(Moment { now: 1_004_500, right: true });
    // what is to come is taken at once, or gets its timer
    while s.top().is_some() {
        s.act(Action::Back);
    }
    let later = programme(&mut s, 1);
    s.show_about(channel, later.clone());
    let effects = s.act(Action::Command("red".into()));
    let asked = effects.iter().find_map(|e| if let Effect::Media(Job::Online(id, _)) = e { Some(*id) } else { None });
    s.media_news(MediaNews::Online(asked.unwrap(), Ok(OnlineFound::default())));
    assert!(s.is_to_be_recorded(channel, &later));
    // it is looked for once a day until it is there, and then the timer goes
    let ahead = |effects: &[Effect]| {
        effects.iter().any(|e| matches!(e, Effect::LookBeside(_, entry, _) if entry.title == "Later"))
    };
    assert!(ahead(&s.tick(Moment { now: 1_004_600, right: true })));
    assert!(!ahead(&s.tick(Moment { now: 1_004_800, right: true })));
    let doubtful = OnlineFound { is_certain: false, ..sure() };
    assert_eq!(loading(&s.loaded(News::Found(channel, Box::new(later.clone()), doubtful))), None);
    let load = loading(&s.loaded(News::Found(channel, Box::new(later.clone()), sure()))).unwrap();
    s.loaded(News::Done(load, Err("no".into())));
    assert!(s.is_to_be_recorded(channel, &later));
    let load = loading(&s.loaded(News::Found(channel, Box::new(later.clone()), sure()))).unwrap();
    s.loaded(whole(load, true));
    assert!(!s.is_to_be_recorded(channel, &later));

    s.settings.set(table::RECORDING_LIBRARY, false);
    while s.top().is_some() {
        s.act(Action::Back);
    }
    assert!(!looks(&record(&mut s)));
}
