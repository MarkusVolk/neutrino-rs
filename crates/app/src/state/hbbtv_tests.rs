use super::hbbtv::*;
use super::tests::{TUNER, pmt, state};
use super::*;
use crate::films::{Film, News};
use nn_dvb::ait::App;
use nn_dvb::psi::AudioCodec;
use std::time::Duration;

fn app(application: u16, autostart: bool, name: &str) -> App {
    let url = format!("http://tv.example/{application}");
    App { organisation: 19, application, autostart, name: name.into(), url }
}

/// A channel with an application for the red key and another one.
fn with_apps(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.set_browser(true);
    s.start();
    s.layers.clear();
    let mut tables = pmt(&[(0x101, AudioCodec::Mpeg, false)]);
    tables.applications = Some(0x110);
    s.found(s.current()?, TUNER, tables);
    assert!(s.waits_for_apps());
    s.apps_found(vec![app(1, false, "Text"), app(2, true, "Start")]);
    assert!(!s.waits_for_apps());
    Some(s)
}

fn with_page(name: &str) -> Option<State> {
    let mut s = with_apps(name)?;
    assert_eq!(s.press_red().len(), 1);
    assert!(s.has_page());
    Some(s)
}

fn red(s: &mut State) -> Vec<Effect> {
    s.act(Action::Command("red".into()))
}

fn say(line: &str) -> Effect {
    Effect::Browser(BrowserOrder::Say(line.into()))
}

fn close() -> Effect {
    Effect::Browser(BrowserOrder::Close)
}

/// GUI-HBBTV-01, 02
#[test]
fn red_starts_the_application_that_wants_it() {
    let Some(mut s) = with_apps("red") else { return };
    s.settings.set(table::HBBTV_RED_KEY, false);
    // the menu of the key
    red(&mut s);
    assert!(matches!(s.top(), Some(Content::Choice { .. })));
    s.layers.clear();
    s.settings.set(table::HBBTV_RED_KEY, true);
    let launch = Launch {
        url: "http://tv.example/2".into(),
        channel: "1.1.1:One".into(),
        others: "19.1=http://tv.example/1 19.2=http://tv.example/2".into(),
        start_key: Some(403),
        bar: s.colour_bar(),
        own: None,
    };
    assert_eq!(red(&mut s), [Effect::Browser(BrowserOrder::Open(1, launch))]);
    assert!(!s.is_bare());
    assert!(s.close_page("done").contains(&close()));
    // the next channel has not told yet, so the key has its menu
    s.settings.set_raw("personalize_redbutton", "0");
    s.act(Action::Up);
    assert_eq!(red(&mut s), []);
    // no browser, no applications
    s.set_browser(false);
    s.apps_found(vec![app(2, true, "Start")]);
    assert_eq!(red(&mut s), []);
}

#[test]
fn the_row_of_colours_is_for_a_remote_without() {
    let Some(mut s) = with_apps("colour-bar") else { return };
    let bar = s.colour_bar();
    let parts: Vec<_> = bar.splitn(5, ' ').collect();
    assert!(parts.len() == 5 && parts[..4].iter().all(|colour| colour.len() == 7 && colour.starts_with('#')), "{bar}");
    assert_eq!(parts[4], s.text("hbbtv.end"));
    s.given_keys = Rc::new(Profile::parse(Profile::INFRARED).unwrap());
    s.take_keys("");
    assert_eq!(s.colour_bar(), "");
}

#[test]
fn the_quick_menu_lists_them() {
    let Some(mut s) = with_apps("quick") else { return };
    s.show_apps();
    let Some(Content::Choice { screen, .. }) = s.top() else { panic!("no menu") };
    let names: Vec<_> = screen.items().iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["Text", "Start"]);
    let effects = s.act(Action::Digit(1));
    let opened = effects.iter().find_map(|e| match e {
        Effect::Browser(BrowserOrder::Open(_, launch)) => Some(launch),
        _ => None,
    });
    // only that of the red key gets the red key
    assert_eq!(opened.unwrap().start_key, None);
}

/// GUI-HBBTV-11
#[test]
fn plays_the_videos_of_the_page() {
    let Some(mut s) = with_page("video") else { return };
    let channel = s.current().unwrap();
    assert_eq!(s.browser_said(1, "play file:///etc/passwd"), [say("error")]);
    s.browser_said(1, "screen http://tv.example/\\nHeading: News\\nHighlighted: Play | button");
    let address = "https://tv.example/a.mpd".to_owned();
    let effects = s.browser_said(1, &format!("play {address}"));
    let film = Film { address, ..Film::default() };
    assert!(effects.contains(&Effect::Film(FilmOrder::Open(1, film))));
    assert!(!effects.contains(&Effect::Film(FilmOrder::Close)));
    // what comes while it opens is done afterwards
    assert_eq!(s.browser_said(1, "pause"), []);
    assert_eq!(s.browser_said(1, "seek 5000"), []);
    let to = |ms| Effect::Film(FilmOrder::Seek(Duration::from_millis(ms)));
    assert_eq!(s.film_news(News::Opened(1, Box::default())), [Effect::Film(FilmOrder::Speed(0)), to(5000)]);
    let at = News::At(1, Duration::from_secs(5), Duration::from_secs(60));
    assert_eq!(s.film_news(at), [say("position 5000 60000 paused")]);
    assert!(s.screen_text().contains("Plays: News, 0:00:05 of 0:01:00, paused\n"), "{}", s.screen_text());
    assert_eq!(s.browser_said(1, "resume"), [Effect::Film(FilmOrder::Speed(1)), say("position 5000 60000 playing")]);
    assert_eq!(s.browser_said(1, "seek 7000.5"), [to(7000)]);
    // another one in its place, without live TV in between
    let effects = s.browser_said(1, "play http://tv.example/b.mp4");
    assert!(matches!(&effects[..], [Effect::Film(FilmOrder::Close), Effect::Film(FilmOrder::Open(2, _))]));
    assert_eq!(s.film_news(News::Ended(1)), []);
    let end = s.film_news(News::Ended(2));
    assert_eq!(end, [say("ended"), Effect::Film(FilmOrder::Close), Effect::Zap(channel)]);
    assert!(s.has_page());
}

/// GUI-HBBTV-13
#[test]
fn protected_videos_need_widevine() {
    let Some(mut s) = with_page("drm") else { return };
    s.browser_said(1, "drm https://license.example/ https://certificate.example/");
    assert_eq!(s.browser_said(1, "play https://tv.example/a.mpd"), [say("error")]);
    s.settings.set(table::WIDEVINE, true);
    s.browser_said(1, "drm https://license.example/");
    let effects = s.browser_said(1, "play https://tv.example/a.mpd");
    let license = effects.iter().find_map(|effect| match effect {
        Effect::Film(FilmOrder::Open(_, film)) => film.drm.as_ref().map(|drm| drm.license.as_str()),
        _ => None,
    });
    assert_eq!(license, Some("https://license.example/"));
    // the viewer learns of the setting afterwards
    let effects = s.browser_gone(1);
    assert_eq!(effects.first(), Some(&close()));
    assert!(effects.contains(&Effect::Draw));
    assert!(s.screen_text().contains("widevine.off"));
}

#[test]
fn the_video_goes_where_the_page_wants_it() {
    let Some(mut s) = with_page("window") else { return };
    s.browser_said(1, "window 100 50 640 360");
    assert_eq!(s.window(), Some(nn_ui::Rect::new(100, 50, 640, 360)));
    s.browser_said(1, "window -10 700 100 100");
    assert_eq!(s.window(), Some(nn_ui::Rect::new(0, 700, 90, 20)));
    for all in ["window full", "window 0 0 1280 720", "window 1 2 -3 4", "window 2147483647 0 2147483647 9", "window 1"]
    {
        s.browser_said(1, "window 100 50 640 360");
        s.browser_said(1, all);
        assert_eq!(s.window(), None, "{all}");
    }
    s.browser_said(1, "window 100 50 640 360");
    s.close_page("done");
    assert_eq!(s.window(), None);
}

/// GUI-HBBTV-06
#[test]
fn volume_without_a_bar() {
    let Some(mut s) = with_page("page-volume") else { return };
    assert_eq!(s.browser_said(1, "volume mute"), [Effect::Mute(true)]);
    assert_eq!(s.browser_said(1, "volume up"), [Effect::Mute(false), Effect::Volume(65)]);
    assert_eq!(s.browser_said(1, "volume down"), [Effect::Volume(60)]);
}

/// GUI-HBBTV-12
#[test]
fn ends_with_the_channel_and_in_standby() {
    let Some(mut s) = with_page("ends") else { return };
    let other = s.channels[1];
    let effects = s.zap_from_outside(other).unwrap().1;
    assert_eq!(effects[..2], [close(), Effect::Zap(other)]);
    assert!(s.screen_text().contains("HbbTV ended: the channel or the mode changed.\n"));
    // what an old one still says is for nobody
    assert_eq!((s.browser_said(1, "volume up"), s.browser_gone(1)), (Vec::new(), Vec::new()));

    s.apps_found(vec![app(1, true, "")]);
    let mut tables = pmt(&[]);
    tables.applications = Some(0x110);
    s.found(other, TUNER, tables);
    red(&mut s);
    s.browser_said(2, "play http://tv.example/a.mp4");
    let effects = s.go_to_standby(true);
    let standby = Effect::Standby { on: true, cec: true };
    assert_eq!(effects, [close(), Effect::Film(FilmOrder::Close), standby]);
}

#[test]
fn says_why_it_has_ended() {
    let Some(mut s) = with_page("why") else { return };
    s.browser_said(1, "exit page");
    s.browser_gone(1);
    assert!(s.screen_text().contains("HbbTV ended: the application ended itself.\n"));
}

#[test]
fn keys_of_clients_go_to_the_page() {
    let Some(mut s) = with_page("page-keys") else { return };
    assert!(s.knows_key(150));
    assert_eq!(s.press(103), Some(vec![say("key 103")]));
    assert_eq!(s.select("ok"), Ok(vec![say("key 352")]));
    assert_eq!(s.select("Some\nfilm"), Ok(vec![say("select Some film")]));
    assert_eq!(s.input("a\\b\n"), Ok(vec![say("input a\\b ")]));
    assert!(s.status().contains("assistant.tool_hbbtv: Text, Start (assistant.tool_hbbtv_open)\n"));
    assert!(s.press(174).unwrap().contains(&close()));
    assert!(!s.has_page());
}

#[test]
fn a_page_on_one_line() {
    let Some(mut s) = with_page("line") else { return };
    assert!(s.screen_text().contains("The page is loading.\n"));
    s.browser_said(1, "load finished http://tv.example/2");
    s.browser_said(1, r"screen http://tv.example/2\nPage: A\\nb\nText:\nHello\");
    let text = s.screen_text();
    assert!(text.starts_with("Window: HbbTV Start\nAddress: http://tv.example/2\n"), "{text}");
    assert!(text.contains("\nPage: A\\nb\nText:\nHello\n"), "{text}");
    s.browser_said(1, "load failed http://tv.example/3");
    assert!(s.screen_text().contains("Loading http://tv.example/3 failed.\n"));
}

/// The page of a plugin in a state with a browser.
fn with_own_page(name: &str) -> Option<(State, Vec<Effect>)> {
    let mut s = with_apps(name)?;
    s.plugin_started();
    let page = nn_script::Page {
        url: "https://www.tv.example/".into(),
        name: "Films".into(),
        script: "/usr/share/films.js".into(),
        resolver: "find-film".into(),
        ..Default::default()
    };
    let effects = s.open_page(page.clone()).unwrap();
    assert_eq!(s.open_page(page), None);
    Some((s, effects))
}

/// GUI-HBBTV-10
#[test]
fn a_plugin_opens_a_page() {
    let Some((mut s, effects)) = with_own_page("own") else { return };
    let channel = s.current().unwrap();
    let launch = Launch {
        url: "https://www.tv.example/".into(),
        channel: "1.1.1:One".into(),
        others: String::new(),
        start_key: None,
        bar: String::new(),
        own: Some(OwnPage { script: "/usr/share/films.js".into(), data: String::new(), is_app: false }),
    };
    assert!(effects.contains(&Effect::LeaveLive));
    assert_eq!(effects.last(), Some(&Effect::Browser(BrowserOrder::Open(1, launch))));
    assert!(s.screen_text().starts_with("Window: HbbTV Films\n"));
    assert_eq!(s.select("ok"), Ok(vec![say("key 352")]));
    // live TV comes back with the end of the page only
    s.browser_said(1, "play https://tv.example/a.mpd");
    assert_eq!(s.browser_said(1, "stop"), [Effect::Film(FilmOrder::Close)]);
    let effects = s.browser_gone(1);
    assert_eq!(effects[..3], [close(), Effect::Answer(Answer::Ended), Effect::Zap(channel)]);
    s.plugin_ended();

    s.set_browser(false);
    assert_eq!(s.open_page(nn_script::Page::default()), None);
}

#[test]
fn the_channel_that_was_on_ends_the_page() {
    let Some((mut s, _)) = with_own_page("own-zap") else { return };
    let channel = s.current().unwrap();
    let effects = s.zap_from_outside(channel).unwrap().1;
    assert_eq!(effects[..3], [close(), Effect::Answer(Answer::Ended), Effect::Zap(channel)]);
}

#[test]
fn the_plugin_finds_the_streams() {
    let Some((mut s, _)) = with_own_page("resolve") else { return };
    let resolve = |id, command: &str| Effect::Browser(BrowserOrder::Resolve(id, command.into()));
    assert_eq!(s.browser_said(1, "prepare"), [resolve(1, "find-film prepare ''")]);
    assert_eq!(s.browser_said(1, "resolve it's"), [resolve(2, r"find-film resolve 'it'\''s'")]);
    // the page does not give up meanwhile
    let now = Instant::now();
    assert!(s.deadline().unwrap() <= now);
    assert_eq!(s.timeout(now), [say("position 0 0 playing")]);
    assert!(s.deadline().unwrap() > now);
    assert_eq!(s.resolved(1, "http://tv.example/old\n"), []);

    let effects = s.resolved(2, "http://tv.example/v\nhttp://tv.example/a\ntitle A film\n1080\n10 20\n");
    let (address, sound) = ("http://tv.example/v".into(), "http://tv.example/a".into());
    assert_eq!(effects.first(), Some(&say("height 1080")));
    let film = Film { address, sound, ..Film::default() };
    assert_eq!(effects.last(), Some(&Effect::Film(FilmOrder::Open(1, film))));
    s.film_news(News::Opened(1, Box::default()));
    assert!(s.screen_text().contains("Plays: A film, "));
    let at = |s| News::At(1, Duration::from_secs(s), Duration::from_secs(60));
    assert_eq!(s.film_news(at(9)), [say("position 9000 60000 playing")]);
    let skip = Effect::Film(FilmOrder::Seek(Duration::from_secs(20)));
    assert_eq!(s.film_news(at(10)), [skip, say("position 20000 60000 playing")]);

    s.browser_said(1, "resolve other");
    assert_eq!(s.resolved(3, "no such film"), [say("error"), Effect::Film(FilmOrder::Close)]);
    s.browser_said(1, "resolve other");
    assert_eq!(s.browser_said(1, "stop"), [Effect::Browser(BrowserOrder::StopResolving)]);
    assert_eq!(s.resolved(4, "http://tv.example/late"), []);
}
