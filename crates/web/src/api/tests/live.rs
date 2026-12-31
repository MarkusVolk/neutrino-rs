//! Channels, the guide, timers and the box.

use crate::fake::{FIRST, NOW, RADIO, SECOND, Test, WEB_TV, WEB_TV_2, code, entry, is, value};
use crate::tv::{App, Broadcast, Mode, NoScreen, Sound, Streams};
use nn_dvb::ChannelId;
use nn_timer::{Action, NewTimer, Target};
use serde_json::{Value, json};
use std::sync::Arc;

/// One member of all items.
fn each(answer: &Value, name: &str) -> Vec<Value> {
    answer["items"].as_array().unwrap().iter().map(|item| item[name].clone()).collect()
}

fn numbers(test: &Test, uri: &str) -> Vec<Value> {
    each(&value(&test.get(uri)), "number")
}

#[test]
fn a_channel() {
    let test = Test::new();
    let answer = test.get("/api/v1/channels/b35803f300012b67");
    assert_eq!(
        answer.text(),
        r#"{"epg_id":"b35803f300012b67","freq_id":11494,"id":"b35803f300012b67","kind":"tv","locked":false,"name":"Second \"HD\"","number":2,"original_network_id":1,"satellite_position":192,"scrambled":false,"service_id":11111,"transport_stream_id":1011,"url":""}"#
    );
    let web = value(&test.get(&format!("/api/v1/channels/0x{WEB_TV_2:X}")));
    assert_eq!((&web["epg_id"], &web["kind"]), (&"b35803f300012b66".into(), &"webtv".into()));
    assert_eq!((&web["url"], &web["service_id"]), (&"http://stream.example/4".into(), &0.into()));
    assert_eq!(code(&test.get("/api/v1/channels/xyz")), is(400, "bad-int"));
    assert_eq!(code(&test.get("/api/v1/channels/12345678901234567")), is(400, "bad-int"));
    assert_eq!(code(&test.get("/api/v1/channels/1")), is(404, "no-such-channel"));
}

#[test]
fn lists_of_channels() {
    let test = Test::new();
    assert_eq!(numbers(&test, "/api/v1/channels"), [1, 2, 3, 4]);
    assert_eq!(numbers(&test, "/api/v1/channels?mode=radio"), [1]);
    assert_eq!(numbers(&test, "/api/v1/channels?bouquet=1"), [2, 1]);
    assert_eq!(numbers(&test, "/api/v1/channels?bouquet=2&mode=radio"), [1]);
    // the web channels have the place behind the bouquets; those with a guide go first, but not in pages
    assert_eq!(numbers(&test, "/api/v1/channels?bouquet=webtv"), [3, 4]);
    test.tv.state().guide = vec![entry(1, 60, 3600, "Now")];
    assert_eq!(numbers(&test, "/api/v1/channels?bouquet=webtv"), [4, 3]);
    assert_eq!(numbers(&test, "/api/v1/channels?bouquet=3"), [4, 3]);
    assert_eq!(numbers(&test, "/api/v1/channels?bouquet=3&limit=5"), [3, 4]);

    let page = value(&test.get("/api/v1/channels?limit=2"));
    assert_eq!((each(&page, "number"), &page["next_cursor"]), (vec![1.into(), 2.into()], &json!("b35803f300012b67")));
    let page = value(&test.get("/api/v1/channels?limit=2&cursor=b35803f300012b67"));
    assert_eq!((each(&page, "number"), page.get("next_cursor")), (vec![3.into(), 4.into()], None));

    for (query, status, wanted) in [
        ("mode=x", 400, "not-a-listed-value"),
        ("limit=0", 400, "bad-int"),
        ("limit=501", 400, "bad-int"),
        ("cursor=1", 400, "no-such-channel"),
        ("cursor=x", 400, "no-such-channel"),
        ("bouquet=0", 400, "bad-int"),
        ("bouquet=x", 400, "bad-int"),
        ("bouquet=99999999999999999999", 400, "bad-int"),
        ("bouquet=9", 404, "no-such-bouquet"),
        ("bouquet=webradio", 404, "no-such-bouquet"),
        ("bouquet=webradio&mode=radio", 404, "no-such-bouquet"),
    ] {
        assert_eq!(code(&test.get(&format!("/api/v1/channels?{query}"))), is(status, wanted), "{query}");
    }
}

#[test]
fn bouquets() {
    let test = Test::new();
    let answer = value(&test.get("/api/v1/bouquets"));
    assert_eq!(each(&answer, "id"), [1, 2, 3]);
    assert_eq!(each(&answer, "kind"), ["dvb", "dvb", "webtv"]);
    assert_eq!(
        answer["items"][0],
        json!({"id": 1, "kind": "dvb", "name": "Favourites & more", "hidden": false, "locked": false,
            "user_bouquet": true, "tv_count": 2, "radio_count": 0})
    );
    assert_eq!(answer["items"][2]["name"], "<bouquetname.webtv>");
    let holds = |id: u64| each(&value(&test.get(&format!("/api/v1/bouquets?holds={id:x}"))), "id");
    assert_eq!((holds(FIRST), holds(RADIO), holds(WEB_TV)), (vec![1.into(), 2.into()], vec![2.into()], vec![3.into()]));
    assert_eq!((holds(0).len(), holds(1).len()), (3, 0));
    assert_eq!(code(&test.get("/api/v1/bouquets?holds=x")), is(400, "bad-int"));
}

#[test]
fn the_channel_that_runs() {
    let test = Test::new();
    let sound = Sound { pid: 5102, codec: "ac3", description: "deu".into(), selected: true, describes: true };
    let app = App { app: 1, organisation: 2, name: "App".into(), url: "http://app.example".into(), autostart: true };
    test.tv.state().streams =
        Streams { video: "h264", video_pid: 5101, audio: vec![sound], known: true, apps: Some(vec![app]) };
    let answer = value(&test.get("/api/v1/channels/current"));
    assert_eq!((&answer["name"], &answer["streams_known"]), (&"First".into(), &true.into()));
    assert_eq!(answer["video"], json!({"codec": "h264", "pid": 5101}));
    let sound = json!([{"pid": 5102, "codec": "ac3", "description": "deu", "selected": true,
        "audio_description": true}]);
    assert_eq!(answer["audio"], sound);
    let apps = json!([{"app_id": 1, "org_id": 2, "name": "App", "url": "http://app.example", "autostart": true}]);
    assert_eq!(answer["hbbtv"], apps);
    test.tv.state().streams = Streams::default();
    assert_eq!(value(&test.get("/api/v1/channels/current")).get("hbbtv"), None);
    for mode in [Mode::Standby, Mode::Playback] {
        test.tv.state().mode = mode;
        assert_eq!(code(&test.get("/api/v1/channels/current")), is(404, "no-running-channel"));
    }
}

#[test]
fn zapping() {
    let test = Test::new();
    let zap = |body: &str| test.post("/api/v1/zap", body);
    assert_eq!(zap(r#"{"channel_id":"b35803f300012b67"}"#).status, 202);
    assert_eq!(test.tv.did(), ["zap b35803f300012b67"]);
    assert_eq!(code(&zap("{}")), is(400, "missing-parameter"));
    assert_eq!(code(&zap(r#"{"channel_id":5}"#)), is(400, "bad-int"));
    assert_eq!(code(&zap(r#"{"channel_id":"5"}"#)), is(404, "no-such-channel"));
    assert_eq!(code(&zap(r#"{"channel_id":"b35803f300012b67","wake":1}"#)), is(400, "bad-bool"));
    let set = |mode, no_tuner| {
        let mut state = test.tv.state();
        (state.mode, state.no_tuner) = (mode, no_tuner);
    };
    let plain = r#"{"channel_id":"b35803f300012b67"}"#;
    set(Mode::Tv, true);
    assert_eq!(code(&zap(plain)), is(409, "recording-running"));
    set(Mode::Standby, false);
    assert_eq!(code(&zap(plain)), is(409, "box-in-standby"));
    assert_eq!(zap(r#"{"channel_id":"b35803f300012b67","wake":true}"#).status, 202);
    set(Mode::Playback, false);
    assert_eq!(code(&zap(plain)), is(409, "playback-running"));
    assert_eq!(test.tv.did().len(), 1);
    let ending = r#"{"channel_id":"b35803f300012b67","stop_playback":true}"#;
    assert_eq!(zap(ending).status, 202);
    test.tv.state().refuses = true;
    assert_eq!(code(&zap(ending)), is(503, "busy"));
}

#[test]
fn what_the_box_cannot_do() {
    let test = Test::new();
    let standby = || test.post("/api/v1/system/standby", r#"{"on":true}"#);
    let reboot = || test.post("/api/v1/system/power", r#"{"action":"reboot"}"#);
    assert_eq!((standby().status, reboot().status), (202, 202));
    test.tv.state().refuses = true;
    assert_eq!(code(&standby()), is(501, "not-possible"));
    assert_eq!(code(&reboot()), is(501, "not-possible"));
    assert_eq!(test.get("/control/standby?on").text(), "error");
}

#[test]
fn streams() {
    let test = Test::new();
    let from = |host: &str, id: u64| {
        value(&test.ask(crate::fake::request("GET", &format!("/api/v1/stream/{id:x}")).header("Host", host)))
    };
    let answer = from("192.168.0.7:8080", FIRST);
    assert_eq!(answer, json!({"url": "http://192.168.0.7:31339/id=b35803f300012b66", "name": "First", "port": 31339}));
    assert_eq!(from("[fd00::7]:80", FIRST)["url"], "http://[fd00::7]:31339/id=b35803f300012b66");
    assert_eq!(from("box", WEB_TV)["url"], "http://stream.example/3");
    let answer = test.ask(crate::fake::request("GET", "/api/v1/stream/b35803f300012b66").header("Host", ""));
    assert_eq!(code(&answer), is(400, "no-authority"));
}

#[test]
fn logos() {
    let test = Test::new();
    let uri = "/api/v1/channels/b35803f300012b66/logo";
    assert_eq!(code(&test.get(uri)), is(404, "no-such-logo"));
    let file = test.dir.write("logo.SVG", "<svg/>");
    test.tv.state().logo = Some(file);
    let answer = test.get(uri);
    assert_eq!(answer.header("Content-Type"), Some("image/svg+xml"));
    assert_eq!(crate::fake::bytes(answer), b"<svg/>");
}

#[test]
fn the_guide() {
    let test = Test::new();
    test.tv.state().guide = vec![entry(1, 600, 1200, "Now"), entry(2, -600, 600, "Next"), entry(3, -1200, 60, "Last")];
    let current = |id: u64| test.get(&format!("/api/v1/epg/current?channel={id:x}"));
    assert_eq!(
        value(&current(FIRST)),
        json!({"id": "3f300012b660001", "channel_id": "b35803f300012b66", "title": "Now",
            "description": "about Now", "start": NOW - 600, "duration": 1200})
    );
    // the guide of another channel, but its own id
    let answer = value(&current(WEB_TV_2));
    assert_eq!((&answer["title"], &answer["channel_id"]), (&"Now".into(), &"ffffffff00000002".into()));
    assert_eq!(code(&current(SECOND)), is(404, "no-current-event"));
    assert_eq!(code(&test.get("/api/v1/epg/current")), is(400, "missing-parameter"));

    let grid = |query: &str| test.get(&format!("/api/v1/epg/grid?{query}"));
    let window = format!("from={NOW}&to={}", NOW + 1200);
    let answer = value(&grid(&format!("{window}&channels={FIRST:x},{SECOND:x}")));
    assert_eq!(answer["items"][0]["events"].as_array().unwrap().len(), 2);
    assert_eq!(answer["items"][0]["until"], NOW + 1260);
    assert_eq!(
        answer["items"][1],
        json!({"channel_id": "b35803f300012b67", "events": [], "truncated": false,
        "since": 0, "until": 0})
    );
    let answer = value(&grid(&format!("{window}&bouquet=2&limit=1")));
    assert_eq!((answer["items"].as_array().unwrap().len(), &answer["next_cursor"]), (1, &"b35803f300012b66".into()));
    let answer = value(&grid(&format!("{window}&bouquet=2&cursor=b35803f300012b66")));
    assert_eq!(answer["items"][0]["channel_id"], "b35803f300012b68");
    let many = vec![format!("{FIRST:x}"); 201].join(",");
    for (query, wanted) in [
        ("from=5&to=5&bouquet=1".to_owned(), "bad-int"),
        ("bouquet=1".into(), "bad-int"),
        (window.clone(), "missing-parameter"),
        (format!("{window}&bouquet=1&channels={FIRST:x}"), "missing-parameter"),
        (format!("{window}&bouquet=1&limit=101"), "bad-int"),
        (format!("{window}&channels=x"), "bad-int"),
        (format!("{window}&channels={many}"), "too-many-channels"),
    ] {
        assert_eq!(code(&grid(&query)), is(400, wanted), "{query}");
    }

    let library = |query: &str| test.get(&format!("/api/v1/epg/library?{query}"));
    let start = answer_start(&test);
    let found = value(&library(&format!("channel={FIRST:x}&start={start}")));
    assert_eq!((&found["sure"]["url"], found["items"].as_array().unwrap().len()), (&"https://a/b".into(), 1));
    assert_eq!(code(&library(&format!("channel={FIRST:x}&start=1"))), is(404, "no-such-event"));
    assert_eq!(code(&library(&format!("channel={FIRST:x}"))), is(400, "bad-int"));
    let play = |url: &str| test.post("/api/v1/epg/library/play", &json!({"url": url, "title": "T"}).to_string());
    assert_eq!(play("https://a/b").status, 202);
    assert_eq!(code(&play("/etc/passwd")), is(400, "bad-string"));
    assert_eq!(code(&play("https://a/b --x")), is(400, "bad-string"));
    test.tv.state().playing = true;
    assert_eq!(code(&play("https://a/b")), is(409, "busy"));
    let record = |start: i64, url: &str| {
        let body = json!({"channel": format!("{FIRST:x}"), "start": start, "url": url});
        test.post("/api/v1/epg/library/record", &body.to_string())
    };
    assert_eq!(record(start, "https://a/b").status, 202);
    assert_eq!(code(&record(start, "https://a/c")), is(404, "not-found"));
    assert_eq!(code(&record(1, "https://a/b")), is(404, "no-such-event"));
    assert_eq!(code(&record(-1, "https://a/b")), is(400, "bad-int"));

    let broadcast = |start| Broadcast { id: 0x10, start, duration: 60, info2: "long".into(), ..Broadcast::default() };
    test.tv.state().broadcasts = vec![broadcast(100), broadcast(200)];
    assert_eq!(value(&test.get("/api/v1/epg/events/10"))["start"], 100);
    let answer = value(&test.get("/api/v1/epg/events/10?start=200"));
    assert_eq!(answer, json!({"id": "10", "title": "", "info1": "", "info2": "long", "start": 200, "duration": 60}));
    assert_eq!(code(&test.get("/api/v1/epg/events/0")), is(400, "bad-int"));
    assert_eq!(code(&test.get("/api/v1/epg/events/10?start=x")), is(400, "bad-int"));
    assert_eq!(code(&test.get("/api/v1/epg/events/11")), is(404, "no-such-event"));
}

/// When the first programme of the first channel begins.
fn answer_start(test: &Test) -> i64 {
    test.tv.state().guide[0].start
}

fn new_timer(test: &Test, body: Value) -> crate::http::Response {
    test.post("/api/v1/timers", &body.to_string())
}

#[test]
fn setting_timers() {
    let test = Test::new();
    let (start, stop) = (NOW + 1000, NOW + 2000);
    let answer = new_timer(
        &test,
        json!({"kind": "record", "start": start, "stop": stop, "channel_id": "b35803f300012b66", "epg_id": "ff",
            "epg_start": start, "recording_dir": "/media/x", "auto_adjust": true, "repeat": 2, "repeat_count": 5}),
    );
    assert_eq!((answer.status, answer.text()), (201, r#"{"id":"1"}"#));
    assert_eq!(answer.header("Location"), Some("/api/v1/timers/1"));
    let answer = test.get("/api/v1/timers");
    assert_eq!(
        value(&answer)["items"][0],
        json!({"id": 1, "kind": "record", "channel_id": "b35803f300012b66", "start": start, "stop": stop, "title": "",
            "repeat": 2, "repeat_count": 5, "state": 0, "announce": start, "epg_id": "ff", "epg_start": start,
            "standby_on": false, "recording_dir": "/media/x"})
    );
    new_timer(&test, json!({"kind": "standby", "start": NOW + 5, "standby_on": true}));
    new_timer(&test, json!({"kind": "remind", "start": NOW + 6, "title": "Tea", "announce": NOW + 1}));
    new_timer(&test, json!({"kind": "zapto", "start": NOW + 7, "channel_id": "b35803f300012b66"}));
    let list = value(&test.get("/api/v1/timers"));
    assert_eq!(each(&list, "kind"), ["standby", "remind", "zapto", "record"]);
    assert_eq!((&list["items"][0]["standby_on"], &list["items"][1]["title"]), (&true.into(), &"Tea".into()));

    // one that runs is recorded from now on, and its own start stays for the guide
    let id = "b35803f300012b66";
    new_timer(&test, json!({"kind": "record", "start": NOW - 500, "stop": NOW + 500, "channel_id": id}));
    let timers = value(&test.get("/api/v1/timers"));
    let running = &timers["items"][0];
    assert_eq!((&running["start"], &running["epg_start"]), (&NOW.into(), &(NOW - 500).into()));
    let now = json!({"kind": "immediate-record", "start": NOW - 5, "stop": NOW + 60, "channel_id": id});
    assert_eq!(new_timer(&test, now).status, 201);

    assert_eq!(test.delete("/api/v1/timers/1").status, 204);
    assert_eq!(code(&test.delete("/api/v1/timers/1")), is(404, "no-such-timer"));
    assert_eq!(code(&test.delete("/api/v1/timers/0")), is(400, "bad-int"));
}

#[test]
fn timers_that_are_refused() {
    let test = Test::new();
    let id = "b35803f300012b66";
    for (body, status, wanted) in [
        (json!({"start": NOW}), 400, "missing-parameter"),
        (json!({"kind": "x", "start": NOW}), 400, "not-a-listed-value"),
        // a plugin would run whatever program somebody left there
        (json!({"kind": "exec-plugin", "start": NOW}), 400, "not-a-listed-value"),
        (json!({"kind": "record", "start": NOW, "stop": NOW + 9}), 400, "timer-without-channel"),
        (json!({"kind": "zapto", "start": NOW}), 400, "timer-without-channel"),
        (json!({"kind": "zapto", "start": NOW, "channel_id": "5"}), 404, "no-such-channel"),
        (json!({"kind": "record", "start": NOW, "stop": NOW, "channel_id": id}), 400, "recording-without-duration"),
        (json!({"kind": "standby", "start": NOW, "stop": NOW + 1}), 400, "no-such-parameter"),
        (json!({"kind": "standby", "start": NOW - 121}), 400, "timer-in-the-past"),
        (json!({"kind": "record", "start": NOW - 9, "stop": NOW - 5, "channel_id": id, "repeat": 0}), 0, ""),
        (json!({"kind": "standby", "start": 1.5}), 400, "bad-int"),
        (json!({"kind": "standby", "start": NOW, "repeat": "1"}), 400, "bad-int"),
    ] {
        let answer = new_timer(&test, body.clone());
        if status == 0 {
            // it is over, but not for long
            assert_eq!(answer.status, 201);
        } else {
            assert_eq!(code(&answer), is(status, wanted), "{body}");
        }
    }
    // the same alarm and action a second time
    let twice = json!({"kind": "zapto", "start": NOW + 50, "channel_id": id});
    assert_eq!(new_timer(&test, twice.clone()).status, 201);
    assert_eq!(code(&new_timer(&test, twice)), is(500, "timer-not-created"));
}

#[test]
fn timers_in_conflict() {
    let test = Test::new();
    let mut action = Target { channel: ChannelId(SECOND), title: "Film".into(), ..Target::default() };
    action.margins = false;
    let film = NewTimer { stop: NOW + 3600, ..NewTimer::once(0, NOW + 60, Action::Record(action)) };
    test.tv.state().timers.0 = nn_timer::Timers::new(None);
    crate::tv::Timers::add_timer(&*test.tv, film).unwrap();
    let mut body = json!({"kind": "record", "start": NOW + 120, "stop": NOW + 600, "channel_id": "b35803f300012b66"});
    let answer = new_timer(&test, body.clone());
    assert_eq!(code(&answer), is(409, "timer-conflict"));
    let answer = value(&answer);
    assert_eq!(answer["detail"], "overlaps with \"Film\" 08:01-09:00");
    assert_eq!(answer["conflicts"], json!([{"title": "Film", "start": NOW + 60, "stop": NOW + 3600}]));
    body["force"] = true.into();
    assert_eq!(new_timer(&test, body).status, 201);
}

#[test]
fn series() {
    let test = Test::new();
    let body = r#"{"title":"Series","channel_id":"b35803f300012b66"}"#;
    let answer = test.post("/api/v1/timers/series", body);
    let rule = value(&answer);
    let id = rule["id"].as_str().unwrap();
    assert_eq!(answer.header("Location"), Some(format!("/api/v1/timers/series/{id}").as_str()));
    assert_eq!(
        rule,
        json!({"id": id, "title": "Series", "channel_id": "b35803f300012b66", "channel": "First", "created": NOW,
            "timers": 0, "conflicts": 0, "added": 3})
    );
    let again = test.post("/api/v1/timers/series", body);
    assert_eq!((code(&again), &value(&again)["id"]), (is(409, "series-rule-exists"), &rule["id"]));
    assert_eq!(each(&value(&test.get("/api/v1/timers/series")), "title"), ["Series"]);
    let empty = test.post("/api/v1/timers/series", r#"{"title":"","channel_id":"b35803f300012b66"}"#);
    assert_eq!(code(&empty), is(500, "series-rule-not-created"));
    let unknown = test.post("/api/v1/timers/series", r#"{"title":"x","channel_id":"1"}"#);
    assert_eq!(code(&unknown), is(404, "no-such-channel"));
    assert_eq!(test.delete(&format!("/api/v1/timers/series/{id}")).status, 204);
    assert_eq!(code(&test.delete(&format!("/api/v1/timers/series/{id}"))), is(404, "no-such-series-rule"));
}

#[test]
fn the_box() {
    let test = Test::new();
    assert_eq!(
        test.get("/api/v1/system/info").text(),
        r#"{"api":{"major":1,"minor":0},"api_doc":false,"chipset":"chip","hostname":"box","image_version":"image","kernel":"7.0","mcp":false,"memory_free":0,"memory_total":0,"model":"Box","root_free":0,"root_total":0,"uptime":5,"vendor":"Vendor"}"#
    );
    assert_eq!(test.get("/api/v1/system/standby").text(), r#"{"on":false}"#);
    assert_eq!(test.post("/api/v1/system/standby", r#"{"on":true}"#).status, 202);
    test.post("/api/v1/system/standby", r#"{"on":false,"cec":false}"#);
    assert_eq!(code(&test.post("/api/v1/system/standby", "")), is(400, "missing-parameter"));
    test.post("/api/v1/system/power", r#"{"action":"reboot"}"#);
    assert_eq!(code(&test.post("/api/v1/system/power", r#"{"action":"x"}"#)), is(400, "bad-string"));
    assert_eq!(test.tv.did(), ["standby true cec true", "standby false cec false", "Reboot"]);

    test.post("/api/v1/system/message", r#"{"text":"Hello","popup":true,"timeout":9}"#);
    assert_eq!(test.tv.did(), [r#"Message { text: "Hello", popup: true, timeout: 9, silent: false }"#]);
    for (body, wanted) in [
        (r#"{"text":" "}"#, "bad-string"),
        (r#"{"text":"x","timeout":3601}"#, "out-of-range"),
        ("{}", "missing-parameter"),
    ] {
        assert_eq!(code(&test.post("/api/v1/system/message", body)), is(400, wanted));
    }
    assert_eq!(
        test.get("/api/v1/theme").text(),
        r##"{"accent":"#0080ff","accent_text":"#010203","language":"de","rounded":true}"##
    );
    assert_eq!(test.get("/api/v1/texts").text(), r#"{"language":"de","texts":{"a":"web.a"}}"#);
}

#[test]
fn the_remote_control() {
    let test = Test::new();
    let keys = value(&test.get("/api/v1/osd/remote/keys"));
    assert_eq!((&keys["items"][0], keys["items"].as_array().unwrap().len()), (&"KEY_0".into(), 104));
    let press = |name: &str| test.post("/api/v1/osd/remote/key", &json!({"name": name}).to_string());
    assert_eq!((press("KEY_OK").status, press("KEY_SETUP").status), (202, 202));
    assert_eq!(test.tv.did(), ["key 352", "key 139"]);
    assert_eq!(code(&press("ok")), is(400, "no-such-key"));
    test.tv.state().no_screen = Some(NoScreen::ForTheViewer);
    assert_eq!(code(&press("KEY_OK")), is(403, "screen-for-the-viewer"));
    test.tv.state().no_screen = Some(NoScreen::Impossible);
    assert_eq!(code(&press("KEY_OK")), is(501, "no-remote-input"));

    assert_eq!(code(&test.get("/api/v1/osd/remote/layout")), is(404, "no-layout"));
    test.dir.write("www/remote-layout.json", "{ }");
    assert_eq!(test.get("/api/v1/osd/remote/layout").text(), "{ }");
}

#[test]
fn pictures_of_the_screen() {
    let test = Test::new();
    let uri = "/api/v1/osd/screenshot";
    let answer = test.get(uri);
    assert_eq!((answer.header("Content-Type"), answer.text()), (Some("image/png"), "picture"));
    assert_eq!(answer.header("X-Application"), None);
    test.tv.state().has_page = true;
    let answer = test.get("/api/v1/osd/screenshot?video=0&crop&format=jpeg");
    assert_eq!(answer.header("Content-Type"), Some("image/jpeg"));
    assert_eq!(answer.header("X-Application"), Some("open"));
    assert_eq!(
        test.tv.did(),
        [
            "Shot { osd: true, video: true, crop: false, jpeg: false }",
            "Shot { osd: true, video: false, crop: true, jpeg: true }"
        ]
    );
    assert_eq!(code(&test.get("/api/v1/osd/screenshot?osd=x")), is(400, "bad-bool"));
    assert_eq!(code(&test.get("/api/v1/osd/screenshot?format=x")), is(400, "not-a-listed-value"));
    {
        let _runs = test.site.capture.lock();
        assert_eq!(code(&test.get(uri)), is(409, "screen-not-captured"));
    }
    test.tv.state().no_screen = Some(NoScreen::ForTheViewer);
    assert_eq!(code(&test.get(uri)), is(403, "screen-for-the-viewer"));
    test.tv.state().no_screen = Some(NoScreen::Impossible);
    assert_eq!(code(&test.get(uri)), is(501, "screen-not-captured"));
}

#[test]
fn a_box_without_channels() {
    let test = Test::new();
    test.tv.state().channels = Arc::default();
    assert_eq!(test.get("/api/v1/channels").text(), r#"{"items":[]}"#);
    assert_eq!(test.get("/api/v1/bouquets").text(), r#"{"items":[]}"#);
    assert_eq!(code(&test.get("/api/v1/channels/current")), is(404, "no-running-channel"));
}
