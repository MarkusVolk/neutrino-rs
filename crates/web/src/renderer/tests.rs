use super::events::Callback;
use super::*;
use crate::fake::{Test, request};
use crate::tv::Casting;
use std::io::{Read, Write as _};
use std::net::TcpListener;
use std::sync::Arc;

const ABOUT: &str = r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"><item id="1"><dc:title>Rain &amp; sun</dc:title><dc:creator>She</dc:creator>
 <upnp:class>object.item.audioItem.musicTrack</upnp:class><upnp:albumArtURI>http://192.168.0.9/c.jpg</upnp:albumArtURI>
 <res protocolInfo="http-get:*:audio/mpeg:*" duration="0:03:05.000">http://192.168.0.9/a.mp3</res></item></DIDL-Lite>"#;

fn soap(service: &str, action: &str, arguments: &str) -> Request {
    let body = format!(
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>\
         <u:{action} xmlns:u=\"x\"><InstanceID>0</InstanceID>{arguments}</u:{action}></s:Body></s:Envelope>"
    );
    request("POST", &format!("{PATH}{service}/control")).header("SOAPAction", &format!("\"x#{action}\"")).content(body)
}

fn does(test: &Test, service: &str, action: &str, arguments: &str) -> (u16, String) {
    let answer = test.ask(soap(service, action, arguments));
    (answer.status, answer.text().to_owned())
}

fn load(test: &Test, address: &str, about: &str) -> u16 {
    let arguments = format!(
        "<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>",
        escaped(address),
        escaped(about)
    );
    does(test, "transport", "SetAVTransportURI", &arguments).0
}

fn state(test: &Test) -> String {
    let (_, text) = does(test, "transport", "GetTransportInfo", "");
    text.split("<CurrentTransportState>").nth(1).unwrap().split('<').next().unwrap().to_owned()
}

#[test]
fn a_song_from_a_phone() {
    let test = Test::new();
    assert_eq!(state(&test), "NO_MEDIA_PRESENT");
    assert_eq!(does(&test, "transport", "Play", "").0, 500);
    assert_eq!(load(&test, "http://192.168.0.9/a.mp3", ABOUT), 200);
    assert_eq!((state(&test), test.tv.did()), ("STOPPED".into(), vec![]));
    assert_eq!(does(&test, "transport", "Play", "<Speed>1</Speed>").0, 200);
    let cast = test.tv.state().cast.clone().unwrap();
    assert_eq!(
        (cast.kind, cast.title.as_str(), cast.by.as_str(), cast.cover.as_str(), cast.length.as_secs()),
        (Some(CastKind::Music), "Rain & sun", "She", "http://192.168.0.9/c.jpg", 185)
    );
    test.tv.did();
    test.tv.state().casting = Casting { stage: Stage::Plays, at: Duration::from_secs(65), length: Duration::ZERO };
    let (_, place) = does(&test, "transport", "GetPositionInfo", "");
    assert!(place.contains("<RelTime>0:01:05</RelTime>") && place.contains("<TrackDuration>0:03:05</TrackDuration>"));
    // it plays already
    does(&test, "transport", "Play", "");
    assert!(test.tv.did().is_empty());
    does(&test, "transport", "Pause", "");
    test.tv.state().casting.stage = Stage::Stands;
    assert_eq!(state(&test), "PAUSED_PLAYBACK");
    does(&test, "transport", "Play", "");
    does(&test, "transport", "Seek", "<Unit>REL_TIME</Unit><Target>00:01:30</Target>");
    does(&test, "transport", "Stop", "");
    assert_eq!(test.tv.did(), ["hold true", "hold false", "seek 90", "stop cast"]);
    assert!(does(&test, "transport", "Seek", "<Unit>TRACK_NR</Unit><Target>1</Target>").1.contains("710"));
}

#[test]
fn the_next_one_takes_the_place_of_what_plays() {
    let test = Test::new();
    load(&test, "http://a/1.jpg", "");
    does(&test, "transport", "Play", "");
    test.tv.state().casting.stage = Stage::Plays;
    load(&test, "http://a/2.jpg", "");
    assert_eq!(test.tv.did(), ["cast http://a/1.jpg", "cast http://a/2.jpg"]);
    does(&test, "transport", "Play", "");
    assert!(test.tv.did().is_empty());
}

#[test]
fn what_it_does_not_take() {
    let test = Test::new();
    for address in ["file:///etc/passwd", "/etc/passwd", "rtsp://a/b", "http://a/b c", "http://a/\nb"] {
        assert_eq!(load(&test, address, ""), 500, "{address}");
    }
    load(&test, "http://a/b.mp4", "no page at all");
    test.tv.state().refuses = true;
    assert!(does(&test, "transport", "Play", "").1.contains("<errorCode>705</errorCode>"));
    assert!(does(&test, "transport", "Dance", "").1.contains("<errorCode>401</errorCode>"));
    let other = soap("transport", "Stop", "").body;
    let other = String::from_utf8(other).unwrap().replace(">0<", ">7<");
    assert!(test.ask(soap("transport", "Stop", "").content(other)).text().contains("718"));
    assert_eq!(test.ask(soap("transport", "Stop", "").content("nonsense")).status, 400);
}

#[test]
fn volume() {
    let test = Test::new();
    assert_eq!(
        does(&test, "rendering", "SetVolume", "<Channel>Master</Channel><DesiredVolume>30</DesiredVolume>").0,
        200
    );
    does(&test, "rendering", "SetMute", "<Channel>Master</Channel><DesiredMute>1</DesiredMute>");
    assert!(does(&test, "rendering", "GetMute", "").1.contains("<CurrentMute>1</CurrentMute>"));
    assert!(does(&test, "rendering", "SetVolume", "<DesiredVolume>loud</DesiredVolume>").1.contains("402"));
    assert!(does(&test, "connections", "GetProtocolInfo", "").1.contains("http-get:*:video/mp4:*"));
}

#[test]
fn who_may_play_something() {
    let test = Test::new();
    let device = |test: &Test, from: &str| test.ask(request("GET", "/dlna/device.xml").from(from)).status;
    assert_eq!((device(&test, "192.168.0.9"), device(&test, "203.0.113.5")), (200, 403));
    // a page in a browser at home
    let page = soap("transport", "Stop", "").header("Origin", "http://example.com");
    assert_eq!(test.ask(page).status, 403);
    let simple = request("POST", "/dlna/transport/control").content("x");
    assert_eq!(test.ask(simple).status, 400);
    assert_eq!(test.ask(request("OPTIONS", "/dlna/transport/control")).status, 405);
    test.tv.state().takes_no_casts = true;
    assert_eq!(device(&test, "192.168.0.9"), 404);
    assert_eq!(device(&Test::protected(), "192.168.0.9"), 404);
}

#[test]
fn what_it_says_of_itself() {
    let test = Test::new();
    let answer = test.get("/dlna/device.xml");
    let page = Document::parse(answer.text()).unwrap();
    let all = |name: &str| {
        let nodes = page.descendants().filter(|node| node.tag_name().name() == name);
        nodes.filter_map(|node| node.text()).map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(all("deviceType"), [DEVICE]);
    assert_eq!(all("UDN")[0].len(), "uuid:".len() + 36);
    let urls = all("SCPDURL");
    assert_eq!(urls.len(), 3);
    assert!(urls.iter().all(|url| test.get(url).status == 200));
}

#[test]
fn events_go_only_to_who_asks() {
    let client = "192.168.0.9".parse().unwrap();
    let read = |text: &str| Callback::read(text, client).is_some();
    assert!(read("<http://192.168.0.9:4004/a>") && read("<http://192.168.0.1/><http://192.168.0.9/>"));
    assert!(!read("<http://192.168.0.1:80/a>") && !read("<http://phone/a>") && !read("<http://192.168.0.9/a b>"));
    assert!(!read("http://192.168.0.9/a") && !read(""));
}

#[test]
fn a_phone_learns_of_changes() {
    let mut test = Test::new();
    // so that the test itself counts as a client
    test.site.renderer = Renderer::default();
    let Test { site, tv, dir: _dir, .. } = test;
    let site = Arc::new(site);
    let phone = TcpListener::bind("127.0.0.1:0").unwrap();
    let callback = format!("<http://{}/e>", phone.local_addr().unwrap());
    let wish = |method: &str| request(method, "/dlna/rendering/events").from("127.0.0.1");
    let service = service("rendering").unwrap();
    let subscribers = &site.renderer.subscribers;
    let events = Events::start(site.clone()).unwrap();
    let wished =
        subscribers.subscribe(service, &wish("SUBSCRIBE").header("NT", "upnp:event").header("Callback", &callback));
    let id = wished.header("SID").unwrap().to_owned();
    let hear = || {
        let (mut socket, _) = phone.accept().unwrap();
        let mut text = String::new();
        let mut part = [0; 4096];
        while !text.ends_with("propertyset>") {
            let length = socket.read(&mut part).unwrap();
            text.push_str(std::str::from_utf8(&part[..length]).unwrap());
        }
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
        text
    };
    let first = hear();
    assert!(first.starts_with("NOTIFY /e HTTP/1.1\r\n") && first.contains("SEQ: 0\r\n") && first.contains(&id));
    tv.state().is_muted = true;
    subscribers.look_again();
    let second = hear();
    assert!(second.contains("SEQ: 1\r\n") && second.contains("Mute channel=&quot;Master&quot; val=&quot;1&quot;"));
    assert_eq!(subscribers.subscribe(service, &wish("SUBSCRIBE").header("SID", &id)).status, 200);
    assert_eq!(subscribers.unsubscribe(&wish("UNSUBSCRIBE").header("SID", &id)).status, 200);
    assert_eq!(subscribers.unsubscribe(&wish("UNSUBSCRIBE").header("SID", &id)).status, 412);
    drop(events);
}
