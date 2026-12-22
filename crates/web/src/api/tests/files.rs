//! Recordings and extensions.

use crate::access::Level;
use crate::fake::{NOW, Test, bytes, code, is, request, value};
use crate::http::{Handler, Response};
use crate::text::hex;
use nn_record::MovieInfo;
use serde_json::json;
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Sets the time of a file to so many seconds before the time of the test.
fn age(path: &PathBuf, seconds: u64) {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(NOW as u64 - seconds);
    File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
}

fn film(test: &Test, name: &str, title: &str, info: impl FnOnce(&mut MovieInfo)) -> (String, PathBuf) {
    let path = test.dir.write(&format!("record/{name}"), "0123456789");
    age(&path, 100);
    let mut movie = MovieInfo { title: title.into(), channel_name: "First".into(), ..MovieInfo::default() };
    info(&mut movie);
    movie.save(&path).unwrap();
    (format!("/api/v1/recordings/{}", hex(name.as_bytes())), path)
}

#[test]
fn a_list() {
    let test = Test::new();
    film(&test, "sub/film.ts", "Series: One (3)", |movie| {
        (movie.subtitle, movie.minutes, movie.genre, movie.series) = ("Info".into(), 45, 0x15, "Series".into());
    });
    let answer = value(&test.get("/api/v1/recordings"));
    assert_eq!(answer["dir"], test.dir.path().join("record").to_str().unwrap());
    assert_eq!(
        answer["items"],
        json!([{"id": hex(b"sub/film.ts"), "file": "sub/film.ts", "title": "Series: One (3)", "info": "Info",
            "channel": "First", "length": 45, "time": NOW - 100, "size": 10, "cover": false, "busy": false,
            "serie": "Series", "series": "Series", "episode": true, "episode_name": "#3 · One", "genre_class": 1,
            "genre": "genre 10", "genre_detail": "genre 15"}])
    );
    let path = test.dir.path().join("record/sub/film.ts");
    age(&path, 29);
    test.dir.write("record/sub/film.jpg", "no picture");
    let answer = value(&test.get("/api/v1/recordings"));
    let film = &answer["items"][0];
    assert_eq!((&film["busy"], &film["cover"], &film["cover_wide"]), (&true.into(), &true.into(), &false.into()));
}

#[test]
fn the_file_of_one() {
    let test = Test::new();
    let (uri, _) = film(&test, "film.ts", "Film", |_| ());
    let file = |range: &str| {
        let answer = test.ask(request("GET", &format!("{uri}/file")).header("Range", range));
        (answer.status, answer.header("Content-Range").map(str::to_owned), answer)
    };
    let (status, range, answer) = file("");
    assert_eq!((status, range, answer.header("Accept-Ranges")), (200, None, Some("bytes")));
    assert_eq!(answer.header("Content-Type"), Some("video/mp2t"));
    assert_eq!(bytes(answer), b"0123456789");
    for (range, at, wanted) in [
        ("bytes=3-", "bytes 3-9/10", "3456789"),
        ("bytes=3-5", "bytes 3-5/10", "345"),
        ("bytes=3-99", "bytes 3-9/10", "3456789"),
        ("bytes=-4", "bytes 6-9/10", "6789"),
        ("bytes=-99", "bytes 0-9/10", "0123456789"),
    ] {
        let (status, given, answer) = file(range);
        assert_eq!((status, given.as_deref()), (206, Some(at)), "{range}");
        assert_eq!(bytes(answer), wanted.as_bytes());
    }
    let (status, given, answer) = file("bytes=10-");
    assert_eq!((status, given.as_deref(), code(&answer)), (416, Some("bytes */10"), is(416, "out-of-range")));
    assert_eq!(file("lines=1-2").0, 200);
    for id in ["zz", &hex(b"../film.ts"), &hex(b"/etc/passwd"), &hex(b"film.xml"), &hex(b"none.ts")] {
        let answer = test.get(&format!("/api/v1/recordings/x{id}/file"));
        assert_eq!(answer.status, 404, "{id}");
        assert_eq!(test.get(&format!("/api/v1/recordings/{id}/file")).status, 404, "{id}");
    }
}

#[test]
fn covers() {
    let test = Test::new();
    let (uri, _) = film(&test, "a.ts", "A", |_| ());
    let (_, running) = film(&test, "b.ts", "B", |_| ());
    age(&running, 1);
    film(&test, "c.ts", "C", |_| ());
    test.dir.write("record/c.jpg", "x");
    assert_eq!(code(&test.get(&format!("{uri}/cover"))), is(404, "no-such-cover"));
    assert_eq!(test.post("/api/v1/recordings/covers", "").text(), r#"{"queued":2}"#);
    let mut did = test.tv.did();
    did.sort();
    assert_eq!(did, ["cover a.ts false", "cover b.ts true"]);
    let answer = test.get(&format!("/api/v1/recordings/{}/cover", hex(b"c.ts")));
    assert_eq!(answer.header("Cache-Control"), Some("private, max-age=2592000, immutable"));
    assert_eq!(answer.headers.iter().filter(|(name, _)| *name == "Cache-Control").count(), 1);
}

#[test]
fn playing_renaming_and_deleting() {
    let test = Test::new();
    let (uri, path) = film(&test, "First_Film_20270101_201500.ts", "Film", |_| ());
    let post = |what: &str, body: &str| test.post(&format!("{uri}/{what}"), body);
    assert_eq!(post("play", "").status, 202);
    assert_eq!(test.tv.did(), ["play First_Film_20270101_201500.ts Film"]);
    test.tv.state().playing = true;
    assert_eq!(code(&post("play", "")), is(409, "busy"));

    assert_eq!(code(&post("rename", r#"{"title":" "}"#)), is(400, "bad-string"));
    age(&path, 5);
    assert_eq!(code(&post("rename", r#"{"title":"New"}"#)), is(409, "busy"));
    assert_eq!(code(&test.delete(&uri)), is(409, "busy"));
    age(&path, 100);
    let other = test.dir.write("record/First_Other_20270101_201500.ts", "");
    assert_eq!(code(&post("rename", r#"{"title":"Other"}"#)), is(409, "exists"));
    fs::remove_file(other).unwrap();
    let answer = value(&post("rename", r#"{"title":" New Title "}"#));
    assert_eq!(
        (&answer["title"], &answer["file"]),
        (&"New Title".into(), &"First_New_Title_20270101_201500.ts".into())
    );
    assert_eq!(code(&test.delete(&uri)), is(404, "no-such-recording"));
    let uri = format!("/api/v1/recordings/{}", answer["id"].as_str().unwrap());
    assert_eq!(test.delete(&uri).status, 204);
    assert_eq!(fs::read_dir(test.dir.path().join("record")).unwrap().count(), 0);
}

fn extension(test: &Test, id: &str, about: serde_json::Value) {
    test.dir.write(&format!("www/ext/{id}/ext.json"), about.to_string());
}

#[test]
fn commands_of_extensions() {
    let tokens = format!("write:{:-<32}", "write");
    let test = Test::with(|config, _| (config.authenticate, config.tokens) = (true, tokens));
    let ask = |method: &str, uri: &str, body: &str| {
        let bearer = format!("Bearer {:-<32}", "write");
        test.ask(request(method, uri).header("Authorization", &bearer).content(body))
    };
    let command = test.dir.write("command", "#!/bin/sh\nprintf '%s|' \"$@\"\nexit 4\n");
    extension(&test, "tool", json!({"title": "Tool", "icon": "i", "command": command, "level": "write"}));
    extension(&test, "root", json!({"command": command}));
    extension(&test, "Bad", json!({}));
    assert_eq!(
        test.get("/api/v1/ext").text(),
        r#"{"items":[{"icon":"","id":"root","level":"system","title":"root"},{"icon":"i","id":"tool","level":"write","title":"Tool"}]}"#
    );
    let run = |body: &str| ask("POST", "/api/v1/ext/tool/run", body);
    assert_eq!(code(&run(r#"{"args":[]}"#)), is(404, "no-command"));
    fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
    // no shell reads the arguments
    assert_eq!(run(r#"{"args":["a b","$HOME; ls",""]}"#).text(), r#"{"output":"a b|$HOME; ls||","status":4}"#);
    let many = json!({"args": vec!["x"; 33]}).to_string();
    for body in
        ["", "[]", r#"{"args":"x"}"#, r#"{"args":[],"more":1}"#, r#"{"args":[1]}"#, r#"{"args":["\u0000"]}"#, &many]
    {
        assert_eq!(code(&run(body)), is(400, "bad-body"), "{body}");
    }
    assert_eq!(code(&ask("POST", "/api/v1/ext/root/run", r#"{"args":[]}"#)), is(403, "not-permitted"));
    assert_eq!(code(&ask("POST", "/api/v1/ext/Bad/run", r#"{"args":[]}"#)), is(404, "no-such-extension"));
    assert_eq!(code(&ask("POST", "/api/v1/ext/%2e%2e/run", r#"{"args":[]}"#)), is(404, "no-such-extension"));
}

#[test]
fn files_for_extensions() {
    let test = Test::new();
    let dir = test.dir.path().join("upload");
    extension(&test, "cloud", json!({"upload": dir}));
    extension(&test, "none", json!({}));
    let put = |query: &str, body: &str| -> Response {
        test.ask(request("PUT", &format!("/api/v1/ext/cloud/upload?{query}")).content(body))
    };
    let first = "name=a/b%20c.txt&offset=0&size=6&modified=1700000000123";
    assert_eq!(code(&put(first, "abc")), is(409, "no-upload-directory"));
    fs::create_dir(&dir).unwrap();
    assert_eq!(put(first, "abc").text(), r#"{"complete":false,"received":3}"#);
    let answer = put(first, "abc");
    assert_eq!((code(&answer), &value(&answer)["received"]), (is(409, "other-offset"), &3.into()));
    let second = first.replace("offset=0", "offset=3");
    assert_eq!(put(&second, "def").text(), r#"{"complete":true,"received":6}"#);
    let file = dir.join("a/b c.txt");
    assert_eq!(fs::read(&file).unwrap(), b"abcdef");
    let at = file.metadata().unwrap().modified().unwrap();
    assert_eq!(at.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis(), 1_700_000_000_123);
    // it is there already
    assert_eq!(put(first, "abc").text(), r#"{"complete":true,"received":6}"#);
    // of another file nothing has come yet
    assert_eq!(value(&put(&second.replace("123", "124"), "def"))["received"], 0);

    std::os::unix::fs::symlink(test.dir.path(), dir.join("link")).unwrap();
    assert_eq!(code(&put("name=link/x&offset=0&size=1&modified=0", "x")), is(500, "not-written"));
    for query in [
        "",
        "name=../x&offset=0&size=1&modified=0",
        "name=.x&offset=0&size=1&modified=0",
        "name=x&offset=0&size=0&modified=0",
        "name=x&offset=1&size=1&modified=0",
        "name=x&offset=2&size=1&modified=0",
        "name=x&offset=0&size=1&modified=-1",
    ] {
        assert_eq!(code(&put(query, "xx")), is(400, "bad-query"), "{query}");
    }
    assert_eq!(code(&put("name=x&offset=0&size=1&modified=0", "")), is(400, "bad-query"));
    let answer = test.ask(request("PUT", "/api/v1/ext/none/upload?name=x").content("x"));
    assert_eq!(code(&answer), is(404, "no-such-extension"));
}

#[test]
fn large_bodies_only_for_those_who_may() {
    let test = Test::protected();
    extension(&test, "cloud", json!({"upload": "/x"}));
    let limit = |request| test.site.body_limit(&request);
    let put = || request("PUT", "/api/v1/ext/cloud/upload?name=x");
    assert_eq!(test.site.access.granted(&put()).level, Level::Read);
    assert_eq!(limit(put()), 256 * 1024);
    let (token, _) = test.site.access.sign_in(put().client, "root", "right").unwrap();
    let signed = || put().header("Cookie", &format!("ni-web-session={token}"));
    assert_eq!(limit(signed()), 4 * 1024 * 1024);
    assert_eq!(limit(signed().header("Origin", "http://evil.example")), 256 * 1024);
    assert_eq!(limit(request("POST", "/api/v1/login")), 256 * 1024);
}
