use super::remote::Zapped;
use super::shelf_tests::with_web;
use super::*;
use crate::films::{News, Tracks};
use nn_dvb::webchannels::WebList;
use nn_web::tv::Mode;

const TV: &str = r#"<webtvs name="Web">
    <webtv title="Stream" url="http://a/1.m3u8" description="About it"/>
    <webtv title="Found" url="http://a/page" script="find.lua"/></webtvs>"#;

fn web(name: &str) -> Option<State> {
    let list = |radio, text: &str| WebList::read("/x/web.xml", text.into(), radio).unwrap();
    let radio = r#"<webradios name="Web"><webradio title="Song" url="http://a/2.mp3"/></webradios>"#;
    with_web(name, &[list(false, TV), list(true, radio)])
}

fn on(s: &State) -> &str {
    s.current().and_then(|id| s.lists.channel(id)).map_or("", |channel| channel.display_name())
}

fn zap(s: &mut State, name: &str) -> Vec<Effect> {
    let id = s.lists.find(name).unwrap().id;
    s.zap_from_outside(id).unwrap().1
}

/// The number and the address of the film that is opened.
fn opened(effects: &[Effect]) -> Option<(u64, &str)> {
    effects.iter().find_map(|effect| match effect {
        Effect::Film(FilmOrder::Open(id, film)) => Some((*id, film.address.as_str())),
        _ => None,
    })
}

fn tuned(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| matches!(effect, Effect::Zap(_)))
}

fn closes(effects: &[Effect]) -> bool {
    effects.contains(&Effect::Film(FilmOrder::Close))
}

fn tracks() -> Box<Tracks> {
    Box::default()
}

#[test]
fn a_web_channel_plays_without_a_tuner() {
    let Some(mut s) = web("stream") else { return };
    let effects = zap(&mut s, "Stream");
    let (id, address) = opened(&effects).unwrap();
    assert_eq!(address, "http://a/1.m3u8");
    assert!(!tuned(&effects));
    assert_eq!((s.mode(), s.is_playing()), (Mode::WebTv, false));
    assert_eq!((s.zapped(s.zaps), s.web_channel_on()), (Zapped::Waiting, None));
    s.film_news(News::Opened(id, tracks()));
    assert_eq!(s.web_channel_on(), s.current());
    assert_eq!(s.zapped(s.zaps), Zapped::Here);
    // news of the player are nothing to the viewer
    assert!(s.film_news(News::At(id, Duration::from_secs(1), Duration::ZERO)).is_empty());
    let effects = s.act(Action::Command("record".into()));
    assert!(!effects.iter().any(|effect| matches!(effect, Effect::Record(..))));
    s.act(Action::Back);
    let effects = zap(&mut s, "Two");
    assert!(closes(&effects) && tuned(&effects));
    assert_eq!(s.web_channel_on(), None);
    assert!(s.film_news(News::Ended(id)).is_empty());
}

/// GUI-LIVE-44
#[test]
fn one_that_does_not_play_leads_back() {
    let Some(mut s) = web("stream-fails") else { return };
    zap(&mut s, "Two");
    let effects = zap(&mut s, "Stream");
    let (id, _) = opened(&effects).unwrap();
    let effects = s.film_news(News::Failed(id, "no route".into()));
    assert!(closes(&effects) && !tuned(&effects));
    let due = s.deadline().unwrap() + Duration::from_secs(60);
    let effects = s.timeout(due);
    let (again, _) = opened(&effects).unwrap();
    assert_ne!(again, id);
    let number = s.zaps;
    let effects = s.film_news(News::Failed(again, "no route".into()));
    assert_eq!(s.zapped(number), Zapped::Failed);
    assert!(closes(&effects) && tuned(&effects));
    assert_eq!(on(&s), "Two");
    let Some(Content::Told(screen)) = s.top() else { panic!("nothing is said") };
    assert!(screen.text().starts_with("Stream\n") && screen.text().ends_with("no route"));
}

#[test]
fn a_script_finds_the_stream() {
    let Some(mut s) = web("stream-script") else { return };
    let effects = zap(&mut s, "Found");
    let wanted = effects.iter().find_map(|e| if let Effect::FindStream(wanted) = e { Some(wanted) } else { None });
    assert_eq!(wanted.map(|w| (w.script.as_str(), w.address.as_str())), Some(("find.lua", "http://a/page")));
    assert!(opened(&effects).is_none() && !tuned(&effects));
    s.plugin_started();
    s.plugin_ended();
    let effects = s.stream_found(Ok(r#"[{"url":"http://b/1","res1":"1920"}]"#.into()));
    assert_eq!(opened(&effects).unwrap().1, "http://b/1");
    // the viewer does not want to wait
    zap(&mut s, "Two");
    zap(&mut s, "Found");
    s.plugin_started();
    let effects = s.act(Action::Back);
    assert!(effects.contains(&Effect::AbortPlugin) && tuned(&effects));
    assert_eq!((on(&s), s.depth), ("Two", 0));
    // another channel is chosen from outside meanwhile
    zap(&mut s, "Found");
    s.plugin_started();
    assert!(zap(&mut s, "Three").contains(&Effect::AbortPlugin));
    assert_eq!((on(&s), s.depth), ("Three", 0));
}

#[test]
fn web_channels_have_lists_of_their_own() {
    let Some(mut s) = web("stream-lists") else { return };
    s.act(Action::Command("web-channels".into()));
    let Some(Content::Shelves { screen, .. }) = s.top() else { panic!("no bouquets") };
    let names: Vec<_> = screen.rows().iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["Web"]);
    s.act(Action::Confirm);
    assert_eq!(s.list.rows().iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Stream", "Found"]);
    let effects = s.act(Action::Confirm);
    assert!(opened(&effects).is_some());
    let effects = zap(&mut s, "Song");
    assert!(opened(&effects).is_some() && closes(&effects));
    assert_eq!((s.is_radio(), s.mode()), (true, Mode::WebRadio));
    let effects = s.go_to_standby(false);
    assert!(closes(&effects));
    assert!(opened(&s.wake(false)).is_some());
}

/// GUI-MSET-05 to 13
#[test]
fn lists_are_added_changed_and_removed() {
    use nn_config::lists::Sources;
    let Some(mut s) = web("stream-sources") else { return };
    s.settings.set(table::WEBTV_XML_AUTO, false);
    let own = |s: &State| s.settings.sources(Sources::WebTv);
    let walk = |s: &mut State, path: &[&str], here| {
        let path = path.iter().map(|name| (*name).to_owned()).collect();
        s.walk(&walk::Walk { path, set: None, leave: false, here, visible: true }).0.unwrap();
    };
    let before = own(&s).len();
    walk(&mut s, &["mainsettings.head", "webtv.head", "webtv.xml", "Enter an address"], false);
    let effects = s.input("http://a/list.m3u").unwrap();
    assert!(effects.contains(&Effect::ReloadSources(false)));
    assert_eq!(own(&s).last().unwrap(), "http://a/list.m3u");
    let Some(Content::Form { screen, .. }) = s.top() else { panic!("no page") };
    assert!(screen.items().iter().any(|item| item.name == "http://a/list.m3u"));
    walk(&mut s, &["Enter an address"], true);
    s.input("ftp://a").unwrap();
    assert_eq!(own(&s).len(), before + 1);
    s.act(Action::Confirm);
    walk(&mut s, &["http://a/list.m3u", "Remove"], true);
    assert_eq!(own(&s).len(), before);
    assert!(s.act(Action::Command("blue".into())).contains(&Effect::ReloadSources(true)));
    assert!(s.top().is_none());
}

#[test]
fn another_resolution_takes_another_stream() {
    let Some(mut s) = web("stream-resolution") else { return };
    zap(&mut s, "Found");
    s.stream_found(Ok(r#"[{"url":"http://b/1","res1":1920},{"url":"http://b/2","res1":1280}]"#.into()));
    let key = table::LIVESTREAM_RESOLUTION.info().key;
    assert_eq!(opened(&s.set_text(key, "1280")).unwrap().1, "http://b/2");
    assert!(opened(&s.set_text(key, "1280")).is_none());
}
