use super::*;
use crate::state::channels_of;
use crate::state::hbbtv::BrowserOrder;
use crate::state::tests as states;
use crate::state::{Moment, Schedule};
use nn_dvb::Lists;
use nn_epg::{Code, Event, Text};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::Sender;
use std::thread::sleep;
use std::time::Instant;

const SECOND: Duration = Duration::from_secs(1);

/// The program without a box: the channel is there at once, unless it is told otherwise.
struct Double {
    state: State,
    settings: Settings,
    effects: Arc<Mutex<Vec<String>>>,
    is_silent: Arc<AtomicBool>,
}

impl Host for Double {
    fn state(&mut self) -> &mut State {
        &mut self.state
    }

    fn run(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            lock(&self.effects).push(format!("{effect:?}"));
            if let Effect::Zap(channel) = effect
                && !self.is_silent.load(Ordering::Relaxed)
            {
                let tracks = states::pmt(&[(0x101, nn_dvb::psi::AudioCodec::Mpeg, false)]);
                let tracks = nn_dvb::psi::Pmt { applications: Some(0x110), ..tracks };
                self.state.found(channel, states::TUNER, tracks);
                continue;
            }
            // a page with a list, of which only one entry is there
            if let Effect::Browser(BrowserOrder::Say(line)) = effect {
                let said = match line.as_str() {
                    "describe" => r"screen http://tv.example/\nPage: Films\nText:\nOne film",
                    "select One" => "answer ",
                    _ if line.starts_with("select ") => "answer no such entry",
                    _ => continue,
                };
                self.state.browser_said(1, said);
            }
        }
    }

    fn settings(&mut self) -> &mut Settings {
        &mut self.settings
    }

    fn reload_lists(&mut self) -> bool {
        lock(&self.effects).push("lists".into());
        true
    }

    fn settings_changed(&mut self) -> bool {
        self.settings.save().is_ok()
    }

    fn capture(&mut self, shot: Shot) -> Option<Capture> {
        shot.osd.then(|| Capture { bgra: vec![0xff; 16], width: 2, is_clear: true })
    }

    fn reception(&self) -> Reception {
        Reception { size: Some((1920, 1080)), ..Reception::default() }
    }
}

struct Bench {
    remote: Arc<Remote>,
    dir: PathBuf,
    effects: Arc<Mutex<Vec<String>>>,
    is_silent: Arc<AtomicBool>,
    jobs: Sender<Job>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn bench(name: &str) -> Option<Bench> {
    let dir = std::env::temp_dir().join(format!("nn-remote-{}-{name}", std::process::id()));
    fs::create_dir_all(dir.join("movies")).unwrap();
    let conf = format!("network_nfs_recordingdir={}\n", dir.join("movies").display());
    fs::write(dir.join("neutrino.conf"), conf).unwrap();
    let (jobs, work) = mpsc::channel::<Job>();
    let (effects, is_silent) = (Arc::<Mutex<Vec<String>>>::default(), Arc::new(AtomicBool::new(false)));
    let (tell, told) = mpsc::channel();
    let (ran, silent, place, own) = (effects.clone(), is_silent.clone(), dir.clone(), format!("remote-{name}"));
    // the state never leaves its thread
    std::thread::spawn(move || {
        let Some(mut state) = states::state(&own) else { return };
        let settings = Settings::load(place.join("neutrino.conf")).unwrap();
        let lists = states::lists(&state);
        let programmes = Programmes::new(guide(&lists), nn_epg::Languages::default(), HashMap::new());
        state.set_programmes(programmes.clone());
        state.set_schedule(Schedule::new(&settings, &place, states::reach(&state)).unwrap());
        state.tick(Moment { now: nn_hal::now(), right: true });
        let effects = state.start();
        let mut host = Double { state, settings, effects: ran, is_silent: silent };
        host.run(effects);
        tell.send((lists, programmes)).unwrap();
        while let Ok(job) = work.recv() {
            job(&mut host);
        }
    });
    let Ok((lists, programmes)) = told.recv() else {
        let _ = fs::remove_dir_all(&dir);
        return None;
    };
    let fixed = Fixed {
        shown: Shown::new(&lists, None, HashMap::new()),
        texts: states::texts("english"),
        programmes,
        theme: Default::default(),
        logo_dirs: vec![dir.join("logos")],
        channel_dir: dir.clone(),
        languages: dir.join("none"),
    };
    let settings = Settings::load(dir.join("neutrino.conf")).unwrap();

    let send = jobs.clone();

    let remote = Arc::new(Remote::new(fixed, &settings, secrets_in(&dir), move |job| send.send(job).is_ok()));
    Some(Bench { remote, dir, effects, is_silent, jobs })
}

/// The second channel, which is Three, has a programme that is on, and one tomorrow.
fn guide(lists: &Lists) -> nn_epg::Shared {
    let mut store = nn_epg::Store::default();
    let now = nn_hal::now();
    let event = |id, start, title: &str, text: &str| Event {
        id,
        start,
        duration: 3600,
        table: 0x50,
        texts: vec![Text { language: Code::new(*b"deu"), title: title.into(), text: text.into(), extended: "".into() }],
        ..Event::default()
    };
    let channel = ChannelId(channels_of(lists, false)[1].without_place());
    assert!(store.add_event(channel, &event(1, now - 600, "Morning", ""), now));
    assert!(store.add_event(channel, &event(2, tomorrow(), "The Hill: Part One", "About a hill"), now));
    nn_epg::shared(store)
}

/// A full minute, the same during a test.
fn tomorrow() -> i64 {
    (nn_hal::now() / 86400 + 1) * 86400 + 43200
}

impl Bench {
    fn tool(&self, name: &str, input: Value) -> (bool, String) {
        let input: Map<String, Value> = input.as_object().unwrap().clone();
        self.remote.run_tool(name, &input, 3 * SECOND).unwrap()
    }

    /// What was good.
    fn good(&self, name: &str, input: Value) -> String {
        let (is_good, text) = self.tool(name, input);
        assert!(is_good, "{name}: {text}");
        text
    }

    /// Why it was not.
    fn bad(&self, name: &str, input: Value) -> String {
        let (is_good, text) = self.tool(name, input);
        assert!(!is_good, "{name}: {text}");
        text
    }

    fn did(&self, effect: &str) -> bool {
        lock(&self.effects).iter().any(|done| done.starts_with(effect))
    }

    fn recording(&self, title: &str) -> PathBuf {
        let path = self.dir.join("movies").join(format!("{title}.ts"));
        fs::write(&path, [0; 188]).unwrap();
        let long_ago = std::time::SystemTime::now() - 3600 * SECOND;
        fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
        path
    }
}

#[test]
fn answers_come_from_the_main_loop() {
    let Some(b) = bench("live") else { return };
    let two = b.remote.known().watchable[1];
    assert!(b.remote.zap(two) && !b.remote.zap(ChannelId(1)));
    assert_eq!((b.remote.current(), b.remote.mode()), (Some(two), Mode::Tv));
    assert_eq!(b.remote.streams().video, "hevc");
    b.remote.set_volume(30);
    b.remote.set_muted(true);
    assert_eq!((b.remote.volume(), b.remote.is_muted()), (30, true));
    assert_eq!(b.remote.now_next(two).current.unwrap().title, "Morning");
    assert_eq!((b.remote.picture().width, b.remote.sound()), (1920, "MP2".into()));
    assert!(b.remote.standby(true, false) && b.remote.mode() == Mode::Standby);
    assert!(b.did("Standby { on: true, cec: false }"));
    assert!(b.remote.standby(false, true) && b.remote.mode() == Mode::Tv);
    assert!(b.remote.power(Power::Reboot) && b.did("Exit(Reboot)"));
    // what is not there is not pretended
    assert!(!b.remote.edit_bouquets(Edit::Lock(0, true)) && !b.remote.set_mode(true));
    let png = b.remote.screenshot(Shot { osd: true, ..Shot::default() }).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(b.remote.screenshot(Shot { video: true, ..Shot::default() }), Err(NoScreen::Impossible));
}

#[test]
fn what_comes_too_late_is_not_done() {
    let Some(b) = bench("late") else { return };
    let (go, wait) = mpsc::channel::<()>();
    b.jobs.send(Box::new(move |_| wait.recv().unwrap())).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let mark = done.clone();
    assert_eq!(b.remote.ask_for(SECOND / 20, move |_| mark.store(true, Ordering::Relaxed)), None);
    go.send(()).unwrap();
    assert!(b.remote.ask(|_| ()).is_some());
    assert!(!done.load(Ordering::Relaxed));
    // but what has begun is waited for
    assert_eq!(b.remote.ask_for(SECOND / 20, |_| std::thread::sleep(SECOND / 5)), Some(()));
}

#[test]
fn a_question_hides_the_screen() {
    let Some(b) = bench("question") else { return };
    let (question, answers) = states::question();
    assert!(Viewer::ask(&*b.remote, question));
    assert_eq!(b.remote.press(352), Err(NoScreen::ForTheViewer));
    assert_eq!(b.remote.screenshot(Shot { osd: true, ..Shot::default() }), Err(NoScreen::ForTheViewer));
    for (tool, input) in [
        ("tv_key", json!({"key": "ok"})),
        ("tv_select", json!({"choice": "yes"})),
        ("tv_input", json!({"text": "yes"})),
    ] {
        assert!(b.bad(tool, input).contains("a question for the viewer"));
    }
    assert!(!b.good("tv_screen", json!({})).contains("1234"));
    assert!(lock(&answers).is_empty());
}

#[test]
fn zapping_tells_how_it_went() {
    let Some(b) = bench("zap") else { return };
    let said = b.good("tv_zap", json!({"channel": "three"}));
    assert!(said.contains("Three") && said.contains("Morning"), "{said}");
    b.good("tv_zap", json!({"channel": "three"}));
    assert!(b.bad("tv_zap", json!({"channel": "nothing"})).contains("\"nothing\""));
    b.bad("tv_zap", json!({}));

    b.is_silent.store(true, Ordering::Relaxed);
    let failed = b.jobs.clone();
    let lost = std::thread::spawn(move || {
        std::thread::sleep(SECOND / 2);
        failed.send(Box::new(|host| drop(host.state().not_found()))).unwrap();
    });
    assert!(b.bad("tv_zap", json!({"channel": "3"})).starts_with("the channel did not come"));
    lost.join().unwrap();
    let input = json!({"channel": "1"}).as_object().unwrap().clone();
    assert!(b.remote.run_tool("tv_zap", &input, SECOND / 2).is_err());
}

#[test]
fn channels_and_guide_in_words() {
    let Some(b) = bench("guide") else { return };
    assert_eq!(b.good("tv_channels", json!({})).lines().count(), 3);
    assert!(b.good("tv_channels", json!({"query": "thr"})).ends_with("  Three\n"));
    let list = b.good("tv_epg", json!({"channel": "Three", "details": true}));
    assert!(
        list.starts_with("Three\n") && list.contains("  Morning\n") && list.contains("\n    About a hill\n"),
        "{list}"
    );
    assert_eq!(b.good("tv_epg", json!({"channel": "Three", "limit": 1})).lines().count(), 2);
    assert_eq!(b.bad("tv_epg", json!({"from": "noon"})), "from: expected YYYY-MM-DD HH:MM");
    let found = b.good("tv_epg_search", json!({"query": "hill"}));
    assert!(found.starts_with("Three: ") && found.lines().count() == 1, "{found}");
    assert_eq!(b.bad("tv_epg_search", json!({})), "query is empty");
    assert!(!b.good("tv_epg_search", json!({"query": "hill", "past": true})).contains("Hill"));
}

#[test]
fn media_libraries_need_a_programme() {
    let Some(b) = bench("library") else { return };
    assert!(b.bad("tv_library", json!({"channel": "three", "action": "delete"})).starts_with("action: "));
    assert!(b.bad("tv_library", json!({"channel": "three", "start": "2001-01-01 10:00"})).contains("no programme"));
    assert!(b.bad("tv_library", json!({"channel": "one"})).contains("no programme"));
    b.recording("Walk");
    b.good("tv_recording_play", json!({"recording": "1"}));
    assert!(b.bad("tv_library", json!({"channel": "three", "action": "play"})).contains("plays something already"));
}

#[test]
fn the_mode_and_the_small_picture() {
    let Some(b) = bench("mode") else { return };
    b.bad("tv_zap", json!({"radio": true}));
    assert!(b.good("tv_zap", json!({"radio": false})).starts_with("switched"));
    assert!(b.bad("tv_zap", json!({"pip": false})).contains("no small picture"));
    assert!(b.bad("tv_zap", json!({"pip": true})).contains("live TV of a tuner only"));
    b.remote.ask(|host| host.state().set_can_pip(true));
    assert!(b.good("tv_zap", json!({"pip": true, "channel": "three"})).starts_with("Three"));
    assert!(b.did("Pip(Some("));
    b.good("tv_zap", json!({"pip": false}));
    assert!(b.did("Pip(None)"));
}

#[test]
fn other_lists_while_clients_ask() {
    let Some(b) = bench("lists") else { return };
    assert!(b.remote.reload_channels(true) && b.did("lists"));
    let before = b.remote.channels();
    b.remote.fixed.shown.set(&Lists::default(), None, HashMap::new());
    assert_eq!((before.all.len(), b.remote.channels().all.len()), (3, 0));
    b.bad("tv_zap", json!({"channel": "three"}));
}

#[test]
fn series_timers() {
    let Some(b) = bench("series") else { return };
    let said = b.good("tv_series_timer_add", json!({"title": "the hill: part one (3)"}));
    assert!(said.contains("Three") && said.ends_with("timers set now: 1"), "{said}");
    let rules = b.remote.series();
    assert!(
        b.bad("tv_series_timer_add", json!({"title": "The Hill: Part One", "channel": "Three"})).contains(&rules[0].id)
    );
    assert!(b.good("tv_series_timers", json!({})).contains("the hill"));
    b.bad("tv_series_timer_add", json!({"title": "Nowhere"}));
    b.good("tv_series_timer_remove", json!({"id": rules[0].id}));
    b.bad("tv_series_timer_remove", json!({"id": rules[0].id}));
    assert!(b.remote.timers().is_empty());
}

#[test]
fn timers_by_title_and_time() {
    let Some(b) = bench("timers") else { return };
    let said = b.good("tv_timer_add", json!({"kind": "record", "title": "the hill"}));
    assert!(said.starts_with("Timer ") && said.contains("Three") && said.contains("The Hill"), "{said}");
    let timers = b.remote.timers();
    assert_eq!((timers.len(), timers[0].target().unwrap().channel), (1, b.remote.known().watchable[1]));
    assert!(b.good("tv_timers", json!({})).contains("The Hill"));
    b.good("tv_timer_remove", json!({"id": timers[0].id}));
    b.bad("tv_timer_remove", json!({"id": timers[0].id}));
    assert!(b.remote.timers().is_empty());

    let start = crate::state::remote::day_and_time(tomorrow());
    b.good("tv_timer_add", json!({"kind": "zap", "channel": "Three", "start": start}));
    b.bad("tv_timer_add", json!({"kind": "record", "channel": "One", "start": start}));
    b.bad("tv_timer_add", json!({"kind": "zap", "channel": "Three", "start": "2001-01-01 10:00"}));
    b.bad("tv_timer_add", json!({"kind": "other"}));
    let over = json!({"kind": "record", "channel": "Three", "start": "2001-01-01 10:00", "stop": "2001-01-01 11:00"});
    assert!(b.bad("tv_timer_add", over).contains("tv_library"));
    assert!(b.bad("tv_timer_remove", json!({"load": 1})).contains("no Load 1"));
    assert_eq!(b.remote.timers().len(), 1);
}

#[test]
fn recordings_by_tools() {
    let Some(b) = bench("recordings") else { return };
    assert!(b.good("tv_recordings", json!({})).starts_with("There are no recordings"));
    let path = b.recording("Walk");
    assert!(b.good("tv_recordings", json!({})).starts_with("1. Walk"));
    assert!(b.good("tv_recordings", json!({"recording": "walk"})).contains("file: Walk.ts\n"));
    assert!(b.bad("tv_recording_play", json!({"recording": "2"})).contains("1 entries"));
    b.bad("tv_recording_rename", json!({"recording": "1", "title": " "}));
    assert!(b.good("tv_recording_play", json!({"recording": "1"})).starts_with("plays Walk"));
    assert!(b.did("Film(") && b.remote.is_playing());
    assert_eq!(b.bad("tv_recording_rename", json!({"recording": "1", "title": "Run"})), "the recording is on");
    b.bad("tv_recording_play", json!({"recording": "1"}));
    assert!(path.exists());
    // a zap ends it, also to the channel that was on
    b.good("tv_zap", json!({"channel": "1"}));
    assert!(!b.remote.is_playing());
}

#[test]
fn renaming_a_recording() {
    let Some(b) = bench("rename") else { return };
    let path = b.recording("Walk");
    assert!(b.good("tv_recording_rename", json!({"recording": "1", "title": "Run"})).contains("Run"));
    assert!(!path.exists());
}

#[test]
fn keys_and_choices() {
    let Some(b) = bench("keys") else { return };
    assert!(b.bad("tv_key", json!({"key": "ok", "on": "Menu: "})).starts_with("not pressed"));
    assert!(!b.did("Draw"));
    assert!(b.good("tv_key", json!({"key": "ok", "on": "live"})).contains("\n\nList: "));
    assert!(b.good("tv_key", json!({"key": "down", "times": 2, "on": "list"})).contains("> 3. "));
    // the list closes with the first one
    let said = b.good("tv_key", json!({"key": "exit", "times": 3}));
    assert!(said.starts_with("pressed 1 of 3 times, then the screen changed"), "{said}");
    b.good("tv_key", json!({"key": "ok"}));
    assert!(b.bad("tv_select", json!({"choice": "Three", "on": "Menu: "})).starts_with("not pressed"));
    assert!(b.good("tv_select", json!({"choice": "Three", "on": "list"})).starts_with("done\n\n"));
    assert_eq!(b.remote.current(), Some(b.remote.known().watchable[1]));
    b.bad("tv_input", json!({"text": "a"}));
    assert_eq!(b.bad("tv_key", json!({"key": "power"})), "no key \"power\"");
    let one = lock(&b.remote.pressing);
    assert_eq!(b.bad("tv_key", json!({"key": "ok"})), "another client presses keys");
    drop(one);
    for tool in ["tv_media", "tv_media_play", "tv_nothing"] {
        b.bad(tool, json!({}));
    }
    assert!(b.bad("tv_standby", json!({"on": false})).contains("not in standby"));
    b.good("tv_standby", json!({}));
    b.good("tv_standby", json!({"on": false}));
    assert!(b.remote.mode() == Mode::Tv);
    b.good("tv_standby", json!({}));
    assert_eq!(b.good("tv_screen", json!({})), "the box is in standby\n");
    assert_eq!(b.bad("tv_select", json!({"choice": "1"})), "the box is in standby");
    // a channel wakes it
    assert!(b.remote.zap(b.remote.known().watchable[1]) && b.remote.mode() == Mode::Tv);
}

#[test]
fn applications_of_the_channel() {
    let Some(b) = bench("hbbtv") else { return };
    assert_eq!(b.bad("tv_hbbtv", json!({})), "this box has no HbbTV");
    let app = |application, autostart, name: &str| nn_dvb::ait::App {
        organisation: 19,
        application,
        autostart,
        name: name.into(),
        url: "http://tv.example/".into(),
    };
    let apps = vec![app(1, false, "Text"), app(2, true, "Start")];
    b.remote.ask(move |host| {
        host.state().set_browser(true);
        host.state().apps_found(apps);
    });
    assert_eq!(b.remote.streams().apps.unwrap().len(), 2);
    assert_eq!(b.bad("tv_hbbtv", json!({"app": "7"})), "no application \"7\"");
    assert_eq!(b.bad("tv_hbbtv", json!({"close": true})), "no HbbTV application is open");
    let jobs = b.jobs.clone();
    std::thread::spawn(move || {
        sleep(Duration::from_millis(300));
        let _ = jobs.send(Box::new(|host| {
            host.state().browser_said(1, "load finished http://tv.example/");
        }));
    });
    let said = b.good("tv_hbbtv", json!({"app": "te"}));
    assert!(said.starts_with("opened\n\nWindow: HbbTV Text\n") && said.contains("\nOne film\n"), "{said}");
    assert!(b.bad("tv_hbbtv", json!({})).contains("is open already"));
    b.good("tv_key", json!({"key": "back", "on": "HbbTV"}));
    assert!(b.did("Browser(Say(\"key 158"));
    assert_eq!(b.bad("tv_select", json!({"choice": "Two"})), "no such entry");
    assert!(b.good("tv_select", json!({"choice": "One"})).contains("One film"));
    let said = b.good("tv_hbbtv", json!({"close": true}));
    assert!(said.contains("live TV.") && said.contains("HbbTV ended: a remote client closed it.\n"), "{said}");
}

#[test]
fn walks_through_the_menus() {
    let Some(b) = bench("walk") else { return };
    // the texts of the bench are their keys
    let audio = ["mainsettings.head", "mainsettings.audio"];
    let step = ["mainsettings.head", "mainsettings.audio", "audiomenu.volume_step"];
    let said = b.good("tv_menu", json!({"path": audio}));
    assert!(said.contains("audiomenu.volume_step: 1 to 25") && said.contains("Menu: mainsettings.audio"), "{said}");
    // not above what the viewer has open, unless it is to be seen
    assert!(b.bad("tv_menu", json!({"path": step, "set": 7})).starts_with("a menu or dialog is open"));
    assert!(b.good("tv_menu", json!({"path": ["audiomenu.volume_step"], "set": 6, "here": true})).contains("live TV"));
    b.did("Draw");

    assert_eq!(b.good("tv_menu", json!({"path": step, "set": "7"})), "audiomenu.volume_step = 7");
    assert!(b.did("SaveSettings"));
    assert!(b.good("tv_screen", json!({})).starts_with("No menu is open"));
    assert!(b.bad("tv_menu", json!({"path": step, "set": "99"})).contains("it takes 1 to 25"));
    let start = ["mainsettings.head", "mainsettings.audio", "audiomenu.volume_start"];
    b.good("tv_menu", json!({"path": start, "set": "audiomenu.volume_last_used"}));

    // unseen, nothing may happen but the change
    assert!(b.bad("tv_menu", json!({"path": ["moviebrowser.head"], "set": "x"})).contains("is no setting"));
    assert!(b.bad("tv_menu", json!({"path": ["moviebrowser.head", "1"], "set": "x"})).contains("is no menu"));
    assert!(b.good("tv_screen", json!({})).starts_with("No menu is open"));
    assert!(b.bad("tv_menu", json!({"path": [step[0], step[1], step[2], "1"]})).starts_with("\"audiomenu"));
    b.bad("tv_menu", json!({}));
    b.bad("tv_menu", json!({"path": ["nothing"]}));
}

#[test]
fn waiting_for_another_screen() {
    let Some(b) = bench("wait") else { return };
    let jobs = b.jobs.clone();
    let opens = std::thread::spawn(move || {
        std::thread::sleep(SECOND / 2);
        jobs.send(Box::new(|host| drop(host.state().act(nn_ui::Action::Confirm)))).unwrap();
    });
    let begun = Instant::now();
    assert!(b.good("tv_screen", json!({"wait": 15})).starts_with("List: "));
    assert!(begun.elapsed() < 5 * SECOND);
    opens.join().unwrap();
}

#[test]
fn settings_are_kept() {
    let Some(b) = bench("settings") else { return };
    let new =
        AssistantSettings { enabled: true, token: "invented".into(), public_url: "https://box.example.net".into() };
    assert!(b.remote.set_assistant(new.clone()));
    assert_eq!(b.remote.assistant(), new);
    let mut share = b.remote.shares()[1].clone();
    (share.host, share.remote_dir) = ("192.0.2.1".into(), "films".into());
    assert!(b.remote.set_share(1, &share, Some("hidden")) && b.remote.has_password(1));
    assert!(!b.remote.set_share(99, &share, None));
    assert_eq!(b.remote.shares()[1].host, "192.0.2.1");
    assert!(b.remote.set_record_dir(&b.dir));
    assert_eq!(b.remote.record_dir(), b.dir);
    // others may write them, too
    let file = b.dir.join("neutrino.conf");
    let text = fs::read_to_string(&file).unwrap().replace("box.example.net", "box.example.org");
    fs::write(&file, text).unwrap();
    assert!(b.remote.reload_settings());
    let url = b.remote.ask(|host| host.settings().get(table::ASSISTANT_BOX_SERVER_URL)).unwrap();
    assert_eq!(url, "https://box.example.org");
    // no secret is in the settings
    let text = fs::read_to_string(b.dir.join("neutrino.conf")).unwrap();
    assert!(text.contains("box.example.org") && !text.contains("invented") && !text.contains("hidden"));
}

#[test]
fn languages() {
    let none = Path::new("/nonexistent");
    assert_eq!((language_code(none, "deutsch"), language_code(none, "unknown")), ("de".into(), "en".into()));
    let table = std::env::temp_dir().join(format!("nn-iso-{}", std::process::id()));
    fs::write(&table, "# comment\nfin\tfin\tfi\tFinnish\n").unwrap();
    assert_eq!(language_code(&table, "finnish"), "fi");
    fs::remove_file(table).unwrap();
}

/// From a client in the network to the state and back.
#[test]
fn over_the_network() {
    let Some(b) = bench("network") else { return };
    let run = b.dir.join("run");
    let jobs = b.jobs.clone();
    let settings = Settings::load(b.dir.join("neutrino.conf")).unwrap();
    // another one for the same main loop, as the site takes it
    let fixed = Fixed {
        shown: b.remote.fixed.shown.clone(),
        texts: b.remote.fixed.texts.clone(),
        programmes: b.remote.fixed.programmes.clone(),
        theme: Default::default(),
        logo_dirs: Vec::new(),
        channel_dir: b.dir.clone(),
        languages: b.dir.join("none"),
    };
    let remote = Remote::new(fixed, &settings, secrets_in(&b.dir), move |job| jobs.send(job).is_ok());
    let places = Places { config: &b.dir, data: &b.dir, run: &run };
    // the system chooses the port
    let config = Config { host: "127.0.0.1".into(), port: 0, https: false, ..config(&places).unwrap() };
    let servers = start(remote, &config, &places).unwrap();
    let port = servers.site.ports().http;
    let token = fs::read_to_string(run.join("api-token")).unwrap();
    let ask = |method: &str, path: &str, body: &str| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let request = format!(
            "{method} /api/v1/{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            token.trim(),
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        (head[9..12].to_owned(), body.to_owned())
    };
    let (status, channels) = ask("GET", "channels", "");
    assert_eq!(status, "200", "{channels}");
    assert!(channels.contains("\"Two\""));
    let two = b.remote.known().watchable[1];
    let (status, answer) = ask("POST", "zap", &json!({"channel_id": two.to_string()}).to_string());
    assert!(status.starts_with('2'), "{status} {answer}");
    assert_eq!(b.remote.current(), Some(two));
    let (status, answer) = ask("POST", "system/standby", "{\"on\": true}");
    assert_eq!(status, "202", "{answer}");
    assert_eq!(b.remote.mode(), Mode::Standby);
    drop(servers);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

fn secrets_in(dir: &Path) -> Arc<Mutex<Secrets>> {
    let sealed = nn_secrets::SealedFile::new(dir.join("secrets.conf"), dir.join("secrets.key"));
    Arc::new(Mutex::new(Secrets::new(vec![Box::new(sealed)])))
}

#[test]
fn the_assistant_on_the_box_uses_the_same_tools() {
    use nn_assistant::Tv;
    let Some(b) = bench("assistant") else { return };
    let tools: Vec<_> = b.remote.tools().into_iter().map(|tool| tool.name).collect();
    assert!(tools.iter().any(|name| name == "tv_zap") && !tools.iter().any(|name| name == "tv_key"));
    let run = |tool: &str| Tv::run(&*b.remote, tool, &Map::new());
    assert!(run("tv_status").0);
    assert!(!run("tv_key").0);
    let known = b.remote.known();
    let channel = known.of_mode(false).next().unwrap();
    assert!(b.remote.has_channel(&channel.display_name().to_lowercase()) && b.remote.has_channel("1"));
    assert!(!b.remote.has_channel("") && !b.remote.has_channel("no such channel"));
    assert!(Tv::context(&*b.remote).starts_with("local time "));
    // the window goes for what is to be shown, and comes back if there is nothing
    b.remote.act(|state| ((), state.return_to_assistant()));
    assert!(!run("tv_plugin_start").0);
    assert!(b.remote.leave_assistant() && !b.remote.leave_assistant());
}

#[test]
fn media_folders() {
    let Some(b) = bench("media") else { return };
    let dir = b.dir.join("music");
    fs::create_dir_all(dir.join("album")).unwrap();
    for name in ["a.mp3", ".hidden.mp3", "list.m3u", "notes.txt", "album/b.flac", "album/c.jpg"] {
        fs::write(dir.join(name), "x").unwrap();
    }
    fs::write(b.dir.join("outside.mp3"), "x").unwrap();
    std::os::unix::fs::symlink(b.dir.join("outside.mp3"), dir.join("link.mp3")).unwrap();
    let setting = dir.display().to_string();
    b.remote.ask(move |host| host.settings().set(table::NETWORK_NFS_AUDIOPLAYERDIR, setting));
    assert_eq!(b.good("tv_media", json!({"folder": "music"})), "music:\nalbum/\na.mp3\n");
    let album = b.good("tv_media", json!({"folder": "music", "path": "album"}));
    assert_eq!(album, "music/album:\nb.flac\nc.jpg\n");
    for path in ["..", "../outside.mp3", "link.mp3"] {
        assert_eq!(
            b.bad("tv_media_play", json!({"folder": "music", "path": path})),
            "that is outside the music folder"
        );
    }
    b.bad("tv_media_play", json!({"folder": "music", "path": "notes.txt"}));
    b.bad("tv_media", json!({"folder": "elsewhere"}));
    assert_eq!(b.good("tv_media_play", json!({"folder": "music", "path": "a.mp3"})), "plays a.mp3");
    assert_eq!(b.good("tv_media_play", json!({"folder": "music", "path": "album/c.jpg"})), "shows c.jpg");
}

#[test]
fn the_server_hears_of_changed_settings() {
    let Some(b) = bench("copies") else { return };
    let copies = b.remote.copies();
    b.remote.ask(move |host| {
        host.settings().set(table::NETWORK_NFS_RECORDINGDIR, "/media/elsewhere".into());
        copies.renew(host.settings());
    });
    assert_eq!(b.remote.kept().record_dir, Path::new("/media/elsewhere"));
}

#[test]
fn a_channel_that_is_on_but_did_not_come() {
    let Some(b) = bench("on") else { return };
    b.remote.ask(|host| drop(host.state().not_found()));
    let two = b.remote.known().watchable[1];
    b.is_silent.store(true, Ordering::Relaxed);
    b.remote.zap(two);
    b.remote.ask(|host| drop(host.state().not_found()));
    assert!(b.bad("tv_zap", json!({"channel": "three"})).starts_with("the channel did not come"));
}

#[test]
fn bouquets_are_changed_at_once() {
    let Some(b) = bench("bouquets") else { return };
    let lists = b.remote.ask(|host| host.state().lists().clone()).unwrap();
    let ids = b.remote.known().watchable.clone();
    // as the program does after it
    let seen = || {
        let files = nn_dvb::edit::Bouquets::load(&b.dir).unwrap();
        b.remote.fixed.shown.set(&lists, Some(&files), HashMap::new());
        let known = b.remote.known();
        known.channels.bouquets.iter().map(|b| (b.name.clone(), b.hidden)).collect::<Vec<_>>()
    };
    assert!(b.remote.edit_bouquets(Edit::Add("New".into())) && b.did("lists"));
    // the channels no bouquet has are the last, and no bouquet to be changed
    assert_eq!(seen()[0], ("New".into(), false));
    let rest = seen().len() - 1;
    assert!(!b.remote.edit_bouquets(Edit::Delete(rest)));
    assert!(b.remote.edit_bouquets(Edit::Channels(0, vec![ids[2], ids[0], ids[2]])));
    let files = nn_dvb::edit::Bouquets::load(&b.dir).unwrap();
    assert_eq!(files.channels(0, &lists, false), [ids[2], ids[0]]);
    assert!(b.remote.edit_bouquets(Edit::Channels(0, vec![ids[1], ids[0]])));
    assert!(b.remote.edit_bouquets(Edit::Add("Second".into())));
    seen();
    assert!(b.remote.edit_bouquets(Edit::Move(1, 0)) && b.remote.edit_bouquets(Edit::Hide(0, true)));
    assert_eq!(seen()[..2], [("Second".into(), false), ("New".into(), true)]);
    assert_eq!(b.remote.known().channels.bouquets[1].tv, [ids[1], ids[0]]);
    assert!(b.remote.edit_bouquets(Edit::Rename(0, "Other".into())) && b.remote.save_bouquets());
    assert_eq!(seen()[0].0, "Other");
}
