use super::CALLS;
use crate::access::Level;
use crate::fake::{FIRST, NOW, RADIO, SECOND, Test, WEB_TV, entry, request};
use crate::http::Response;
use crate::tv::{Broadcast, Edit, Mode, NoScreen, Pids, Track};
use nn_config::lists::ShareKind;
use nn_dvb::ChannelId;
use serde_json::{Value, json};
use std::fs;
use std::sync::Arc;

fn get(test: &Test, call: &str) -> String {
    let answer = test.get(&format!("/control/{call}"));
    assert_eq!(answer.status, 200, "{call}");
    answer.text().to_owned()
}

/// The data of an answer in JSON.
#[track_caller]
fn data(test: &Test, call: &str) -> Value {
    let text = get(test, &format!("{call}{}format=json", if call.contains('?') { "&" } else { "?" }));
    let mut answer: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert_eq!(answer["success"], "true");
    answer["data"].take()
}

#[test]
fn who_may_call_what() {
    let test = Test::protected();
    let ask = |name: &str, headers: &[(&str, &str)]| {
        let mut request = request("HEAD", &format!("/control/{name}"));
        for (name, value) in headers {
            request.headers.set(name, value);
        }
        let answer = test.ask(request);
        assert!(answer.text().is_empty());
        answer.status
    };
    let basic = [("Authorization", "Basic cm9vdDpyaWdodA==")];
    assert_eq!(test.site.access.control_level(&request("GET", "/")), Level::Read);
    for (name, need, _) in CALLS {
        // the parameter is none that only chooses the form
        let uri = format!("{name}?x");
        let wanted = if *need == super::Need::Read { 200 } else { 401 };
        assert_eq!(ask(&uri, &[]), wanted, "{name}");
        assert_eq!(ask(&uri, &[("Authorization", "Basic cm9vdDp3cm9uZw==")]), if wanted == 200 { 200 } else { 403 });
        test.world.pass(60);
        assert_eq!(ask(&uri, &basic), 200, "{name}");
        // a link or a picture on the page of another
        assert_eq!(ask(&uri, &[("Origin", "http://evil.example")]), 403, "{name}");
    }
    for uri in ["zapto", "zapto?format=json", "zapto?json", "zapto?xml"] {
        assert_eq!(ask(uri, &[]), 200);
    }
    assert_eq!(ask("zapto?json=1", &[]), 401);
    let answer = test.get("/control/standby?on");
    assert_eq!((answer.status, answer.header("WWW-Authenticate")), (401, Some("Basic realm=\"yhttpd\"")));
    assert!(test.tv.did().is_empty());
}

#[test]
fn browsers_that_do_not_say_why() {
    let test = Test::new();
    let ask = |uri: &str| test.ask(request("GET", uri).header("User-Agent", "Mozilla/5.0")).status;
    assert_eq!((ask("/control/standby?on"), ask("/control/standby")), (403, 200));
    assert_eq!(test.get("/control/standby?on").text(), "ok");
}

#[test]
fn names_of_calls() {
    let test = Test::new();
    assert_eq!(test.get("/cgi-bin/GetMode").text(), "tv\n");
    assert_eq!((test.get("/control/none").status, test.get("/control/").status), (501, 501));
    assert_eq!(test.get("/control/a/getmode").status, 404);
    // the parameters may come in a form
    let form = request("POST", "/control/message").header("Content-Type", "application/x-www-form-urlencoded");
    assert_eq!(test.ask(form.content("nmsg=a+b&timeout=5")).text(), "ok");
    assert_eq!(test.tv.did(), [r#"Message { text: "a b", popup: false, timeout: 5, silent: false }"#]);
}

#[test]
fn modes() {
    let test = Test::new();
    assert_eq!(
        get(&test, "getmode?format=json"),
        "{\"success\": \"true\", \"data\":{\"getmode\": {\"mode\": \"tv\"\n}\n}}\n"
    );
    assert_eq!(get(&test, "getmode?format=xml"), "<getmode>\n<mode>tv</mode>\n</getmode>\n\n");
    assert_eq!((get(&test, "setmode?radio"), get(&test, "getmode")), ("ok".into(), "radio\n".into()));
    test.tv.state().mode = Mode::Playback;
    assert_eq!((get(&test, "getmode"), get(&test, "getmode?channelsmode")), ("ts\n".into(), "tv\n".into()));
    assert_eq!((get(&test, "setmode"), get(&test, "setmode?status")), ("error".into(), "off\n".into()));
    assert_eq!((get(&test, "setmode?record=start"), get(&test, "setmode?record=stop")), ("ok".into(), "ok".into()));
    assert_eq!(test.tv.did(), ["record true", "record false"]);
}

#[test]
fn zapping() {
    let test = Test::new();
    assert_eq!(get(&test, "zapto"), "b35803f300012b66\n");
    assert_eq!(get(&test, "zapto?b35803f300012b67"), "ok");
    assert_eq!(get(&test, "zapto?name=none,FIRST"), "ok");
    assert_eq!(test.tv.did(), ["zap b35803f300012b67", "zap b35803f300012b66"]);
    // a wrong id is none
    assert_eq!((get(&test, "zapto?xyz"), get(&test, "zapto?1")), ("ok".into(), "ok".into()));
    assert_eq!((get(&test, "zapto?name=none"), get(&test, "zapto?subchannel=5")), ("error".into(), "error".into()));
    assert!(test.tv.did().is_empty());
    test.tv.state().sub_channels = vec![(ChannelId(0xab), "Camera".into())];
    assert_eq!(get(&test, "zapto?getallsubchannels"), "ab Camera\n");
    get(&test, "zapto?subchannel=ab");
    get(&test, "zapto?stopplayback");
    assert_eq!(get(&test, "zapto?statusplayback"), "0");
    assert_eq!(test.tv.did(), ["zap sub ab", "guide false"]);
    assert_eq!(get(&test, "zapto?statussectionsd"), "1");
}

#[test]
fn pids() {
    let test = Test::new();
    assert_eq!((get(&test, "zapto?getpids"), get(&test, "zapto?getallpids")), ("0\n0\n".into(), "00000\n0\n".into()));
    let track = |pid, ac3| Track { pid, language: "German".into(), ac3, ..Track::default() };
    test.tv.state().pids =
        Pids { video: 101, audio: vec![track(102, false), track(103, true)], teletext: 104, pmt: 100, pcr: 101 };
    assert_eq!(
        get(&test, "zapto?getallpids"),
        "00101\n00102 German German\n00103 German  (AC3)\n00104 vtxt\n00100 pmt\n00101 pcr\n"
    );
    test.tv.state().pids.audio[1].component = Some("\u{5}Dolby".into());
    assert!(get(&test, "zapto?getallpids").starts_with("00101\n00103 Dolby\n00104"));
}

#[test]
fn the_box() {
    let test = Test::new();
    for (call, answer) in [
        ("standby", "off\n"),
        ("standby?x", "error"),
        ("volume", "35"),
        ("volume?101", "error"),
        ("volume?-1", "error"),
        ("volume?1x", "error"),
        ("volume?mute", "ok"),
        ("volume?status", "1"),
        ("rc", "on\n"),
        ("rc?lock", "ok"),
        ("rc?status", "off\n"),
        ("rc?x", "error"),
        ("signal", "SIG:  80\nSNR: 100\nBER:   5\n"),
        ("signal?snr", "100\n"),
        ("aspectratio", "16:9"),
        ("videoformat?5:4", "error"),
        ("audio", "MPEG stereo (48000)"),
        ("crypt", "Irdeto:601\nIrdeto:602\nNagra:1843\n"),
        ("system", "error"),
        ("lcd", "ok"),
        ("getdate", "15.01.2027\n"),
        ("getdate?x", "error"),
        ("gettime", "08:00:00\n"),
        ("gettime?rawtime", "1800000000\n"),
        ("info?streaminfo", "1920x1080\n16:9\n50fps\nMPEG stereo (48000)\n"),
        ("info?httpdversion", "3"),
        ("info?nhttpd_version", "3.6.5\n"),
        ("info?hwinfo", "Vendor Box (chip)\nMAC:02:00:00:aa:bb:cc\n"),
        ("info?x", "error"),
        ("boxinfo", "vendor=Vendor\nboxname=Box\nboxarch=chip\n"),
        ("osinfo", "error"),
        ("message", "error"),
        ("reboot?x", "error"),
        ("startplugin", "error"),
        ("wol?02:00:00:00:00", "error"),
        ("wol?02:00:00:00:00:0;", "error"),
        ("rcem", "error"),
        ("rcem?KEY_NONE", "error"),
    ] {
        assert_eq!(get(&test, call), answer, "{call}");
    }
    assert!(test.tv.did().is_empty());
    for call in [
        "standby?on",
        "standby?off&cec=off",
        "volume?20",
        "videoformat?4:3",
        "reboot",
        "startplugin?name=game",
        "wol?02:00:00:00:00:01",
        "wol?mac=02:00:00:00:00:02",
        "reloadsetup",
        "reloadplugins",
        "reloadchannels",
        "reloadchannels?hardreload=1",
        "rcem?KEY_OK",
        "message?popup=Hi&nobutton=1",
    ] {
        assert_eq!(get(&test, call), "ok", "{call}");
    }
    assert_eq!(
        test.tv.did(),
        [
            "standby true cec true",
            "standby false cec false",
            "volume 20",
            "format 4:3",
            "Reboot",
            "plugin game",
            "wake 02:00:00:00:00:01",
            "wake 02:00:00:00:00:02",
            "reload settings",
            "reload plugins",
            "reload channels false",
            "reload channels true",
            "key 352",
            r#"Message { text: "Hi", popup: true, timeout: 0, silent: true }"#,
        ]
    );
    test.tv.state().no_signal = true;
    test.tv.state().no_screen = Some(NoScreen::ForTheViewer);
    assert_eq!((get(&test, "signal"), get(&test, "rcem?KEY_OK")), ("error".into(), "error".into()));
    assert_eq!(get(&test, "screenshot"), "error");
}

#[test]
fn files_of_the_system() {
    let test = Test::new();
    assert_eq!((test.get("/control/version").status, test.get("/control/getservicesxml").status), (404, 404));
    test.dir.write(".version", "version=1\n");
    test.dir.write("etc/os-release", "A=1\n\nB=2\n");
    test.dir.write("zapit/ubouquets.xml", "<x/>");
    let body = |call: &str| crate::fake::bytes(test.get(&format!("/control/{call}")));
    assert_eq!((body("version"), body("info?version")), (b"version=1\n".to_vec(), b"version=1\n".to_vec()));
    assert_eq!((body("getubouquetsxml"), get(&test, "osinfo")), (b"<x/>".to_vec(), "A=1\nB=2\n".into()));

    fs::create_dir(test.dir.path().join("tmp")).unwrap();
    assert_eq!(
        (get(&test, "screenshot?name=../x"), get(&test, "screenshot?name=a&format=jpg")),
        ("ok".into(), "ok".into())
    );
    assert_eq!(fs::read(test.dir.path().join("tmp/screenshot.png")).unwrap(), b"picture");
    assert!(test.dir.path().join("tmp/a.jpg").exists());
}

#[test]
fn channels() {
    let test = Test::new();
    // both bouquets have the first one
    assert_eq!(get(&test, "channellist"), "b35803f300012b67 Second \"HD\"\nb35803f300012b66 First\n");
    assert_eq!(get(&test, "currenttpchannels"), get(&test, "channellist"));
    assert_eq!(get(&test, "getonidsid"), "3f300012b66\n");
    assert_eq!(get(&test, "getchannelid"), "id=b35803f300012b66\nshort_id=3f300012b66\n\n");
    assert_eq!(
        data(&test, "getepgid"),
        json!({"epg_id": {"epg_id": "b35803f300012b66", "short_epg_id": "3f300012b66"}})
    );
    assert_eq!(get(&test, "getchannelinfo"), "First\n\n0/0\n\n\n");
    test.tv.state().guide = vec![entry(1, 600, 1200, "Now \"1\""), entry(2, -600, 600, "Next")];
    assert_eq!(get(&test, "getchannelinfo"), "First\nNow \"1\"\n10/20\nNext\n\n");

    let logo = test.dir.write("logo.png", "");
    test.tv.state().logo = Some(logo.clone());
    assert_eq!(get(&test, "get_logo?b35803f300012b66"), logo.to_str().unwrap());
    assert!(get(&test, "logolist").starts_with("b35803f300012b67;Second \"HD\";3f300012b67\n"));
    let list = data(&test, "logolist?files");
    assert_eq!(list["logolist"][1]["logo"], json!({"used": logo, "real": ""}));
    assert_eq!(list["logolist"][1]["id"], json!({"id": "b35803f300012b66", "short_id": "3f300012b66"}));

    assert_eq!(data(&test, "getchannel")["channel"][0]["name"], "First");
    // the transponder has moved
    assert_eq!(data(&test, "getchannel?id=103f300012b67")["channel"][0]["id"], "b35803f300012b67");
    assert_eq!(
        get(&test, "getchannel?id=5&format=json"),
        "{\"success\": \"false\", \"error\":{\"msg\": \"5 seems wrong\"}}"
    );
    assert_eq!(get(&test, "getchannel?id=0"), "error");
}

#[test]
fn a_bouquet() {
    let test = Test::new();
    test.tv.state().guide = vec![entry(1, 600, 1200, "Now"), entry(2, -600, 600, "Next")];
    test.tv.state().broadcasts =
        vec![Broadcast { id: entry(1, 0, 0, "").id.0, info1: "one".into(), ..Broadcast::default() }];
    assert_eq!(get(&test, "getbouquet"), "error=no parameter");
    assert_eq!(get(&test, "getbouquet?actual"), "1");
    assert_eq!(
        get(&test, "getbouquet?bouquet=1&epg=1"),
        "1 b35803f300012b67 Second \"HD\"\n2 b35803f300012b66 First (Now)\n\n"
    );
    // the last one instead of one beyond, and the numbers go on
    assert_eq!(get(&test, "getbouquet?bouquet=9"), "3 b35803f300012b66 First\n\n");
    let all = data(&test, "getbouquet?mode=ALL");
    let numbers: Vec<_> = all["channels"].as_array().unwrap().iter().map(|channel| &channel["number"]).collect();
    assert_eq!(numbers, ["1", "1", "2", "3"]);
    let answer = data(&test, "getbouquet?bouquet=2&epg=1");
    assert_eq!(
        answer["channels"][0],
        json!({"number": "3", "id": "b35803f300012b66", "short_id": "3f300012b66", "epg_id": "b35803f300012b66",
            "short_epg_id": "3f300012b66", "name": "First", "logo": "", "bouquetnr": "1", "isActiveChannel": "true",
            "firstEPG": {"eventid": entry(1, 0, 0, "").id.0.to_string(), "description": "Now", "info1": "one",
                "info2": "", "startTime": "07:50", "timeTotal": "20", "timeElapsed": "10", "percentage": "50"},
            "secondEPG": {"eventid": entry(2, 0, 0, "").id.0.to_string(), "description": "Next",
                "startTime": "08:10", "timeTotal": "10"}})
    );
    test.tv.state().channels = Arc::default();
    assert_eq!(get(&test, "getbouquet?bouquet=1"), "\n");
}

#[test]
fn bouquets() {
    let test = Test::new();
    assert_eq!(get(&test, "getbouquets"), "1 Favourites & more\n2 Provider\n\n");
    assert_eq!(get(&test, "getbouquets?mode=radio"), "2 Provider\n\n");
    assert_eq!(get(&test, "getbouquets?fav=true&encode=true"), "1 Favourites&#32;&#38;&#32;more\n\n");
    assert_eq!(
        get(&test, "getbouquets?format=json"),
        "{\"success\": \"true\", \"data\":{\"bouquets\": [{\"number\": \"1\",\n\"name\": \"Favourites & more\"\n},\n\
         {\"number\": \"2\",\n\"name\": \"Provider\"\n}\n]\n}}\n"
    );
    let mut channels = crate::fake::channels();
    channels.bouquets[1].hidden = true;
    test.tv.state().channels = Arc::new(channels);
    assert_eq!(get(&test, "getbouquets?showhidden=false"), "1 Favourites & more\n\n");
}

#[test]
fn changing_bouquets() {
    let test = Test::new();
    for (call, answer, edit) in [
        ("setbouquet?selected=1&action=hide", "ok", Some(Edit::Hide(0, true))),
        ("setbouquet?selected=2&action=unlock", "ok", Some(Edit::Lock(1, false))),
        ("setbouquet?action=hide", "error", None),
        ("setbouquet?selected=3&action=hide", "ok", None),
        ("setbouquet?selected=0&action=hide", "ok", None),
        ("movebouquet?selected=2&action=up", "ok", Some(Edit::Move(1, 0))),
        ("movebouquet?selected=1&action=up", "ok", None),
        ("movebouquet?selected=2&action=down", "ok", None),
        ("movebouquet?selected=1", "error", None),
        ("deletebouquet?selected=1", "ok", Some(Edit::Delete(0))),
        ("addbouquet", "", None),
        ("addbouquet?name=Provider", "error", None),
        ("addbouquet?name=New", "ok", Some(Edit::Add("New".into()))),
        ("renamebouquet?selected=1&nameto=Provider", "error", None),
        ("renamebouquet?selected=1&nameto=New", "ok", Some(Edit::Rename(0, "New".into()))),
        ("changebouquet?selected=1&bchannels=1,a,", "ok", Some(Edit::Channels(0, vec![ChannelId(1), ChannelId(10)]))),
        ("changebouquet?selected=1", "ok", Some(Edit::Channels(0, vec![]))),
    ] {
        assert_eq!(get(&test, call), answer, "{call}");
        assert_eq!(test.tv.state().edits.pop(), edit, "{call}");
    }
    get(&test, "savebouquet");
    assert_eq!(test.tv.did(), ["save bouquets"]);
    test.dir.write("www/done.html", "done");
    let answer = test.get("/control/changebouquet?selected=1&redirect=/done.html");
    assert_eq!(crate::fake::bytes(answer), b"done");
}

fn guide(test: &Test) {
    let mut state = test.tv.state();
    state.guide = vec![entry(1, 600, 1200, "Now"), entry(2, -600, 600, "Next"), entry(3, 9000, 60, "Now gone")];
    state.broadcasts = state
        .guide
        .iter()
        .map(|entry| Broadcast {
            id: entry.id.0,
            start: entry.start,
            duration: entry.duration,
            title: entry.title.clone(),
            info1: "one".into(),
            info2: "two".into(),
            content: 0x15,
            age: 12,
        })
        .collect();
}

#[test]
fn the_guide() {
    let test = Test::new();
    guide(&test);
    let id = |event| entry(event, 0, 0, "").id.0;
    let (first, second) = (id(1), id(2));
    let now = NOW - 600;
    // the first channel is in two bouquets
    assert_eq!(get(&test, "epg"), format!("b35803f300012b66 {first} Now\n").repeat(2));
    assert!(get(&test, "epg?ext").starts_with(&format!("b35803f300012b66 {now} 1200 {first} Now\n")));
    assert!(get(&test, "epg?b35803f300012b66").starts_with(&format!("{first} {now} 1200 Now\n{second} ")));
    assert!(
        get(&test, "epg?id=b35803f300012b66").starts_with(&format!("{first} {now} 1200\nNow\none\ntwo\n\n{second}"))
    );
    assert_eq!(get(&test, &format!("epg?eventid={first}")), "Now\none\ntwo\n");
    assert_eq!(get(&test, "epg?eventid=1"), "");
    assert_eq!(get(&test, &format!("epg?eventid2fsk={first}&starttime={now}")), "12\n");
    assert_eq!(get(&test, &format!("epg?eventid2fsk={first}")), "error");

    let list = data(&test, "epg?details=1&max=1");
    assert_eq!(
        list["epglist"],
        json!({"channelData": {"channel_name": "First", "channel_id": "b35803f300012b66",
                "channel_short_id": "3f300012b66", "epg_id": "b35803f300012b66", "short_epg_id": "3f300012b66",
                "bouquetnr": "0"},
            "progData": [{"bouquetnr": "0", "channel_id": "b35803f300012b66", "epg_id": "b35803f300012b66",
                "eventid": first.to_string(), "eventid_hex": format!("{first:x}"), "start_sec": now.to_string(),
                "start_t": "07:50", "date": "15.01.2027", "stop_sec": (now + 1200).to_string(), "stop_t": "08:10",
                "duration_min": "20", "info1": "one", "info2": "two", "description": "Now"}]})
    );
    let all = data(&test, "epg?bouquetnr=all");
    assert_eq!(all["epglist"][1]["channels"][0]["channelData"]["bouquetnr"], "1");
    assert_eq!(all["epglist"][0]["name"], "Favourites&#32;&#38;&#32;more");
    let one = data(&test, &format!("epg?bouquetnr=1&stoptime={NOW}"));
    assert_eq!(one["epglist"][1]["progData"].as_array().unwrap().len(), 1);
    assert_eq!(get(&test, "epg?bouquetnr=3&format=json"), "error");
    assert_eq!(
        data(&test, "epg?channelname=second+%22hd%22")["epglist"]["channelData"]["channel_name"],
        "Second \"HD\""
    );
    assert!(
        get(&test, "epg?channelid=1&format=xml").starts_with("<epglist>\n<channel_name><![CDATA[]]></channel_name>\n")
    );
}

#[test]
fn searching_the_guide() {
    let test = Test::new();
    guide(&test);
    assert_eq!(get(&test, "epgsearch"), "error");
    let answer = data(&test, "epgsearch?search=Now");
    assert_eq!(
        answer["epgsearch"],
        json!([{"channelname": "First", "epgtitle": "Now", "info1": "one", "info2": "two", "fsk": "12",
            "genre": "genre 15", "date": "2027-01-15", "time": "07:50", "duration": "20",
            "channel_id": "b35803f300012b66", "epg_id": "b35803f300012b66",
            "eventid": entry(1, 0, 0, "").id.0.to_string()}])
    );
    let text = get(&test, "epgsearch?Next&epginfo=false");
    assert_eq!(
        text,
        format!(
            "2027-01-15 08:10 <date.Jan> <date.Fri> [10 min]\nFirst\nNext\nfsk:12\ngenre 15\n{}\n\n",
            "-".repeat(58)
        )
    );
    // without what is not asked for, the texts are searched, too
    assert_eq!(get(&test, "epgsearch?about&epginfo=false"), "\n");
    assert!(get(&test, "epgsearch?about&epginfo=search").contains("Next"));
    assert!(get(&test, "epgsearchxml?Now").contains("<epgtitle><![CDATA[Now]]></epgtitle>"));
    test.tv.state().mode = Mode::Radio;
    assert_eq!(get(&test, "epg?search=Now"), "\n");
}

#[test]
fn guides_for_others() {
    let test = Test::new();
    guide(&test);
    let short = ChannelId(ChannelId(FIRST).without_place());
    test.tv.state().guide.iter_mut().for_each(|entry| entry.channel = short);
    let text = get(&test, "xmltv.xml?mode=tv");
    assert!(text.starts_with(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE tv SYSTEM \"xmltv.dtd\">\n\
         <tv generator-info-name=\"Neutrino XMLTV Generator v1.0\">\n\
         <channel id=\"3f300012b67\">\n<display-name>Second &quot;HD&quot;</display-name>\n</channel>\n\
         <channel id=\"3f300012b66\">\n<display-name>First</display-name>\n</channel>\n\
         <programme channel=\"3f300012b66\" start=\"20270115075000 +0000\" stop=\"20270115081000 +0000\" >\n\
         <title lang=\"de\">Now</title>\n<desc lang=\"de\">about Now</desc>\n</programme>\n"
    ));
    assert_eq!(text.matches("<channel id").count(), 2);
}

#[test]
fn playlists() {
    let test = Test::new();
    test.tv.state().logo = Some("/logo.png".into());
    let text = get(&test, "xmltv.m3u?mode=tv&dvb=1&host=box:8080");
    assert!(text.starts_with(
        "#EXTM3U tvg-url=\"http://box:8080/control/xmltv.xml?mode=tv&dvb=1\"\n\
         #EXTINF:-1 tvg-id=\"3f300012b67\" tvg-name=\"Second \"HD\"\" \
         tvg-logo=\"http://box:8080/api/v1/channels/b35803f300012b67/logo\" radio=\"\" group-prefix=\"box\" \
         group-title=\"Favourites & more\",Second \"HD\"\nhttp://box:31339/id=b35803f300012b67\n#EXTINF"
    ));
    let lists = |change: fn(&mut crate::tv::Channels), query: &str| {
        let mut channels = crate::fake::channels();
        change(&mut channels);
        test.tv.state().channels = Arc::new(channels);
        get(&test, &format!("xmltv.m3u{query}")).matches("#EXTINF").count()
    };
    let with_web = |channels: &mut crate::tv::Channels| channels.bouquets[1].web = true;
    assert_eq!((lists(|_| (), ""), lists(with_web, "")), (2, 4));
    assert_eq!(lists(with_web, "?dvb=1"), 2);
    // without a favourite all bouquets count for another box
    assert_eq!(
        (lists(|c| c.bouquets[0].user = false, "?dvb=1"), lists(|c| c.bouquets[0].hidden = true, "?dvb=1")),
        (4, 2)
    );

    assert_eq!(get(&test, "streamurl"), "http://192.168.0.7:31339/id=b35803f300012b66");
    assert_eq!(get(&test, &format!("streamurl?id={WEB_TV:x}")), "http://stream.example/3");
    assert_eq!(get(&test, "streamurl?id=1"), "error");
    let answer = test.ask(request("GET", "/control/streamurl").header("Host", "[fd00::7]:80"));
    assert_eq!(answer.text(), "http://[fd00::7]:31339/id=b35803f300012b66");
    let answer: Response = test.get(&format!("/control/build_playlist?id={SECOND:x}"));
    assert_eq!(answer.header("Content-Type"), Some("audio/x-mpegURL"));
    assert_eq!(answer.text(), "#EXTM3U\n#EXTINF:-1,Second \"HD\"\nhttp://192.168.0.7:31339/id=b35803f300012b67");
    test.tv.state().channels = Arc::new(crate::fake::channels());
    assert_eq!((get(&test, "build_playlist"), get(&test, "build_live_url")), ("error".into(), "error".into()));
    assert!(get(&test, "build_live_url?vlc_link=1").starts_with("#EXTM3U\n#EXTINF:-1,"));

    assert_eq!(
        (get(&test, "xmltvlist"), get(&test, "xmltvlist?webtv=a%0Ab%09%0A&xmltv=")),
        ("error".into(), "ok".into())
    );
    let lists = test.tv.state().web_lists.clone();
    assert_eq!((lists.web_tv, lists.web_radio), (Some(vec!["a".into(), "b".into()]), None));
    assert_eq!(lists.xmltv, Some(vec![]));
}

#[test]
fn timers() {
    let test = Test::new();
    assert_eq!(get(&test, "timer"), "");
    let new = format!("timer?action=new&type=5&alarm={}&stop={}&channel_id=1f300012b66", NOW + 600, NOW + 1200);
    assert_eq!(
        get(&test, &new.replace("1f300012b66", "3f300012b66&apst=on&apac=on&rs=1&start=77&rec_dir=/a%26b&rep=2")),
        "ok"
    );
    get(&test, &format!("timer?action=new&type=3&alarm={}&channel_name=radio&rep=256&wd=X-----X&repcount=3", NOW + 60));
    get(&test, &format!("timer?action=new&type=4&sbon=1&alarm={}", NOW + 61));
    get(&test, &format!("timer?action=new&type=6&msg=a%20message%20of%20some%20length&alarm={}", NOW + 62));
    let at = |by: i64| NOW + by;
    assert_eq!(
        get(&test, "timer"),
        format!(
            "1 5 2 0 {} {} {} First\n2 3 33536 3 {} {} 0 Radio\n3 4 0 0 {} {} 0 Standby: ON\n\
             4 6 0 0 {} {} 0 a message of some leng\n",
            at(120),
            at(300),
            at(1500),
            at(0),
            at(60),
            at(1),
            at(61),
            at(2),
            at(62)
        )
    );
    assert!(get(&test, "timer?format=id").contains(&format!(" 0 {RADIO:x}\n3 4 0 0 {} {} 0 0\n", at(1), at(61))));

    let list = data(&test, "timer");
    let list = &list["timer"][0];
    assert_eq!(list["config"], json!({"pre_delay": "300", "post_delay": "300"}));
    let kinds: Vec<_> = list["timer_list"].as_array().unwrap().iter().map(|timer| &timer["type_number"]).collect();
    assert_eq!(kinds, ["3", "4", "6", "5"]);
    let time = |at: i64, minute: &str| {
        let time = format!("08:0{minute}");
        json!({"text": format!("15.01.2027 {time}"), "date": "15.01.2027", "time": time, "digits": at.to_string(),
            "day": "15", "month": "1", "year": "2027", "hour": "8", "min": minute})
    };
    let record = &list["timer_list"][3];
    assert_eq!(record["alarm"], json!([time(at(300), "5"), time(at(0), "0")]));
    assert_eq!(record["stop"][0]["digits"], at(1500).to_string());
    assert_eq!(record["stop"][1]["digits"], at(1200).to_string());
    assert_eq!(record["start"][0]["digits"], "77");
    assert_eq!(
        record["repeat"],
        json!({"count": "&#x221E;", "number": "2", "text": "<timerlist.repeat.weekly>", "weekdays": "-------"})
    );
    assert_eq!(
        record["audio"],
        json!({"apids_conf": "false", "apids_std": "true", "apids_alt": "false", "apids_ac3": "true"})
    );
    assert_eq!((&record["recording_dir"], &record["type"]), (&"/a&b".into(), &"<timerlist.type.record>".into()));
    let zap = &list["timer_list"][0]["repeat"];
    assert_eq!((&zap["count"], &zap["weekdays"]), (&"3x".into(), &"X-----X".into()));
    assert_eq!(zap["text"], "<timerlist.repeat.monday> <timerlist.repeat.sunday> ");
    assert_eq!(list["timer_list"][2]["message"], "a message of some le");
    let xml = get(&test, "timer?format=xml");
    // texts are protected here, too
    assert!(xml.contains("<recording_dir><![CDATA[/a&b]]></recording_dir>"));

    assert_eq!(
        (get(&test, "timer?action=remove&id=1"), get(&test, "timer?action=remove&id=1")),
        ("ok".into(), "ok".into())
    );
    assert_eq!((get(&test, "timer?get=pre"), get(&test, "timer?get=x")), ("300\n".into(), "error".into()));
    assert_eq!(get(&test, "timer?action=new&type=9"), "error");
}

#[test]
fn times_of_timers() {
    let test = Test::new();
    let set = |query: &str| {
        get(&test, &format!("timer?action=new&type=5&channel_id=3f300012b66&{query}"));
        let timer = test.tv.state().timers.0.list().last().unwrap().clone();
        test.tv.state().timers.0.remove(timer.id);
        (timer.alarm - NOW, timer.stop - NOW)
    };
    assert_eq!(set("alDate=15.01.2027&alTime=09.00&stTime=10.30"), (3600, 9000));
    assert_eq!(set("alDate=15.01.2027&alTime=23.00&stTime=01.00"), (54000, 61200));
    assert_eq!(set("alDate=15.01.2027&alTime=23.00&stTime=01.00&stDate=17.01.2027"), (54000, 147600));
    assert_eq!(set("ad=16&ah=8&ami=0&sh=9"), (86400, 90000));
    // the 31st of a shorter month is in the next one
    assert_eq!(set("ad=31&amo=2&ah=8&ami=0"), (47 * 86400, 47 * 86400));
}

#[test]
fn times_beyond_all_limits() {
    let test = Test::new();
    for time in ["-99999999999999999999", "99999999999999999999", "9223372036854775807", "x"] {
        for call in [
            format!("alarm={time}&stop={time}&announce={time}&start={time}&rep={time}&repcount={time}&type=5"),
            format!("alDate={time}.{time}.{time}&alTime={time}.{time}&stTime={time}&stDate=1.2.{time}"),
            format!("ad={time}&amo={time}&ay={time}&ah={time}&ami={time}&sy={time}&id={time}&update=1&rs=1"),
        ] {
            assert_eq!(get(&test, &format!("timer?action=new&channel_id=3f300012b66&{call}")), "ok");
        }
        data(&test, "timer");
        get(&test, &format!("epg?id=b35803f300012b66&stoptime={time}&max={time}"));
        get(&test, &format!("epg?eventid={time}&bouquetnr={time}"));
        get(&test, &format!("getbouquet?bouquet={time}&epg=1"));
        get(&test, &format!("message?popup=a&timeout={time}"));
    }
}

#[test]
fn changing_timers() {
    let test = Test::new();
    let new = format!("alarm={}&stop={}&channel_id=3f300012b66", NOW + 600, NOW + 1200);
    get(&test, &format!("timer?action=new&{new}"));
    get(&test, &format!("timer?action=modify&id=1&apcf=on&alarm={}&stop={}&rec_dir=/b", NOW + 700, NOW + 1300));
    {
        let state = test.tv.state();
        let timer = &state.timers.0.list()[0];
        assert_eq!((timer.alarm, timer.stop, timer.recording().unwrap().dir.as_str()), (NOW + 700, NOW + 1300, "/b"));
    }
    // without an id it takes the place of the one with this start
    get(&test, &format!("timer?action=new&update=1&type=1&alarm={}", NOW + 700));
    assert_eq!(get(&test, "timer"), format!("2 1 0 0 {} {} 0 \n", NOW + 640, NOW + 700));

    for (call, answer) in [
        ("sendalltimers", ""),
        ("sendalltimers?force=1", "error"),
        ("sendalltimers?name=none&force=1", "error"),
        ("sendalltimers?ip=other", "ok"),
    ] {
        assert_eq!(get(&test, call), answer);
    }
    assert_eq!(test.tv.did(), ["send timers none true true", "send timers other false false"]);
}

/// A program somebody left on the box is not started by those who may only write.
#[test]
fn timers_for_plugins() {
    let test = Test::with(|config, _| {
        (config.authenticate, config.tokens) = (true, format!("write:{0:-<32},system:{0:+<32}", "t"));
    });
    let set = |fill: char| {
        let bearer = format!("Bearer t{}", fill.to_string().repeat(31));
        let uri = format!("/control/timer?action=new&type=8&PluginName=game&alarm={NOW}");
        let answer = test.ask(request("GET", &uri).header("Authorization", &bearer));
        (answer.status, answer.text().to_owned(), test.tv.state().timers.0.list().len())
    };
    assert_eq!(set('-'), (200, String::new(), 0));
    assert_eq!(set('+'), (200, "ok".into(), 1));
}

#[test]
fn directories() {
    let test = Test::new();
    test.dir.write("record/a.ts", "123");
    test.dir.write("record/sub/b.ts", "");
    test.dir.write("record/.hidden/c.ts", "");
    test.dir.write("other/d.ts", "");
    let below = |name: &str| test.dir.path().join(name).to_str().unwrap().to_owned();
    test.tv.state().movie_dirs = vec![below("other").into()];
    assert_eq!(get(&test, "getdir?dir=recordingdir"), below("record") + "\n\n");
    let answer = data(&test, "getdir?dir=allmoviedirs&subdirs=true");
    assert_eq!(
        answer["dirs"],
        json!([{"dir": below("other")}, {"dir": below("record")}, {"dir": below("record/sub")}])
    );
    let answer = data(&test, "getmovies?dir=recordingdir");
    let film = |name: &str, size: &str| json!({"title": name.rsplit('/').next(), "path": below(name), "size": size});
    assert_eq!(answer["movies"], json!([film("record/a.ts", "3"), film("record/sub/b.ts", "0")]));
    let count = |call: String| data(&test, &call)["movies"].as_array().unwrap().len();
    assert_eq!(count("getmovies?dir=recordingdir&subdirs=false".into()), 1);
    assert_eq!(count(format!("getmovies?dir={}", below("record/sub"))), 1);
    // not everything on the box is open
    assert_eq!(count(format!("getmovies?dir={}", below("other"))), 0);
    assert_eq!(count(format!("getmovies?dir={}/../other", below("record"))), 0);

    let space = data(&test, "statfs");
    let names: Vec<_> = space["statfs"].as_object().unwrap().keys().collect();
    assert_eq!((names.len(), &space["statfs"]["path"]), (11, &"/".into()));
    assert_eq!(get(&test, "statfs?path=/none"), "error=statfs failed");
}

#[test]
fn shares() {
    let test = Test::new();
    let empty = get(&test, "netmount");
    assert_eq!(empty.lines().count(), 8);
    let set = "netmount?action=set&nr=1&type=cifs&ip=nas&dir=films&local_dir=/mnt/films&automount=1&username=me\
               &password=secret&options1=rw&mac=";
    assert_eq!(get(&test, set), "ok\n");
    let line = "1\tcifs\tnas\tfilms\t/mnt/films\t1\t0\tme\trw\t\t";
    assert_eq!(get(&test, "netmount").lines().nth(1), Some(line));
    assert_eq!(test.tv.state().shares[1].kind, ShareKind::Cifs);
    get(&test, &set.replace("secret", ""));
    assert_eq!(test.tv.state().passwords[&1], "secret");
    get(&test, &set.replace("secret", "").replace("=me", "="));
    assert!(test.tv.state().passwords.is_empty());
    for (call, answer) in [
        ("netmount?action=mount&nr=0", "The entry has no server or no local directory.\n"),
        ("netmount?action=mount&nr=1", "ok\n"),
        ("netmount?action=umount&nr=1", "ok\n"),
        ("netmount?action=mount&nr=8", "error"),
        ("netmount?action=mount&nr=-1", "error"),
        ("netmount?action=mount", "error"),
        ("netmount?action=x&nr=1", "error"),
        ("netmount?action=set&nr=1&ip=a%0Ab", "error"),
    ] {
        assert_eq!(get(&test, call), answer, "{call}");
    }
    assert_eq!(test.tv.did(), ["mount share 1", "unmount /mnt/films"]);
}
