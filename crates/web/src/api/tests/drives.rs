//! Drives and shares.

use crate::fake::{Test, code, is, value};
use crate::tv::{Drive, Mount, NoMount};
use serde_json::{Value, json};
use std::path::PathBuf;

fn drive(name: &str, point: &str) -> Drive {
    let points = if point.is_empty() { vec![] } else { vec![PathBuf::from("/mnt/other"), point.into()] };
    Drive { name: name.into(), mounted: !point.is_empty(), points, ..Drive::default() }
}

fn mount(device: &str, point: impl Into<PathBuf>, kind: &str) -> Mount {
    Mount { device: device.into(), point: point.into(), kind: kind.into(), is_known: false }
}

fn nas() -> Value {
    json!({"type": "smb", "host": " nas ", "share": "//films", "local_dir": "/mnt/films", "username": "me",
        "password": "secret"})
}

fn post(test: &Test, uri: &str, body: &Value) -> crate::http::Response {
    test.post(&format!("/api/v1/mounts/{uri}"), &body.to_string())
}

#[test]
fn shares() {
    let test = Test::new();
    let answer = post(&test, "shares", &nas());
    assert_eq!(answer.status, 201);
    let mut share = json!({"nr": 0, "type": "smb", "host": "nas", "share": "films", "local_dir": "/mnt/films",
        "automount": true, "username": "me", "has_password": true, "options": "rw", "mounted": false,
        "managed": true, "writable": false});
    assert_eq!(value(&answer), share);
    // the password never comes back
    assert!(!test.get("/api/v1/mounts").text().contains("secret"));

    let mut change = nas();
    change.as_object_mut().unwrap().remove("password");
    change["options"] = "ro,vers=3".into();
    let answer = post(&test, "shares/0", &change);
    share["options"] = "ro,vers=3".into();
    assert_eq!((answer.status, value(&answer)), (200, share));
    assert_eq!(test.tv.state().passwords[&0], "secret");
    change["username"] = "".into();
    post(&test, "shares/0", &change);
    assert!(test.tv.state().passwords.is_empty());

    for nr in ["1", "9", "00", "x", "-1"] {
        assert_eq!(code(&post(&test, &format!("shares/{nr}"), &nas())), is(404, "no-such-share"), "{nr}");
    }
    for slot in 1..8 {
        let mut more = nas();
        more["local_dir"] = format!("/mnt/{slot}").into();
        assert_eq!(value(&post(&test, "shares", &more))["nr"], slot);
    }
    assert_eq!(code(&post(&test, "shares", &nas())), is(409, "no-free-entry"));
    assert_eq!(test.delete("/api/v1/mounts/shares/3").status, 204);
    assert_eq!(value(&post(&test, "shares", &nas()))["nr"], 3);
}

#[test]
fn shares_that_are_refused() {
    let test = Test::new();
    for (name, bad, wanted) in [
        ("type", json!("ftp"), "not-a-listed-value"),
        ("host", json!(""), "bad-string"),
        ("host", json!("a,b"), "bad-string"),
        ("host", json!("a/b"), "bad-string"),
        ("share", json!("///"), "bad-string"),
        ("local_dir", json!("films"), "bad-string"),
        ("local_dir", json!("/mnt/../etc"), "bad-string"),
        ("local_dir", json!("/"), "bad-string"),
        ("more", json!(1), "no-such-parameter"),
    ] {
        let mut body = nas();
        body[name] = bad;
        assert_eq!(code(&post(&test, "shares", &body)), is(400, wanted), "{body}");
    }
    let mut body = nas();
    body["type"] = "nfs".into();
    body["share"] = "films".into();
    assert_eq!(code(&post(&test, "shares", &body)), is(400, "bad-string"));

    test.tv.state().mounts = vec![mount("x", "/mnt/films", "ext4")];
    assert_eq!(code(&post(&test, "shares", &nas())), is(409, "in-use"));
    test.tv.state().mounts.clear();
    post(&test, "shares", &nas());
    test.tv.state().mounts = vec![mount("//nas/films", "/mnt/films", "cifs")];
    assert_eq!(code(&post(&test, "shares/0", &nas())), is(409, "mounted"));
}

#[test]
fn a_desktop_mounts_by_itself() {
    let test = Test::new();
    test.tv.state().desktop = true;
    let body = nas();
    for uri in [
        "shares",
        "shares/0",
        "shares/0/mount",
        "shares/0/umount",
        "drives/sda1/mount",
        "drives/sda1/umount",
        "scan",
        "browse",
    ] {
        assert_eq!(code(&post(&test, uri, &body)), is(403, "not-permitted"), "{uri}");
    }
    assert_eq!(code(&test.delete("/api/v1/mounts/shares/0")), is(403, "not-permitted"));
    test.tv.state().mounts = vec![
        mount("//nas/films/sub", "/none/a", "cifs"),
        mount("nas:/films", "/none/b", "nfs4"),
        mount("x", "/", "ext4"),
    ];
    test.tv.state().drives = vec![drive("sda1", "/run/media/me/stick"), drive("sdb1", "")];
    let answer = value(&test.get("/api/v1/mounts"));
    assert_eq!(
        answer["shares"],
        json!([
            {"nr": -1, "type": "smb", "host": "nas", "share": "films/sub", "local_dir": "/none/a", "mounted": true,
                "managed": false, "writable": false},
            {"nr": -1, "type": "nfs", "host": "nas", "share": "/films", "local_dir": "/none/b", "mounted": true,
                "managed": false, "writable": false}
        ])
    );
    assert_eq!((answer["drives"].as_array().unwrap().len(), &answer["can_mount"]), (1, &false.into()));
}

#[test]
fn mounting() {
    let test = Test::new();
    post(&test, "shares", &nas());
    assert_eq!(post(&test, "shares/0/mount", &json!({})).status, 200);
    for (why, status, wanted) in [
        (NoMount::AlreadyMounted, 409, "in-use"),
        (NoMount::NotSupported, 501, "not-supported"),
        (NoMount::Timeout, 503, "mount-failed"),
        (NoMount::Failed, 409, "mount-failed"),
    ] {
        test.tv.state().no_mount = Some(why);
        assert_eq!(code(&post(&test, "shares/0/mount", &json!({}))), is(status, wanted));
    }
    test.tv.did();
    assert_eq!(post(&test, "shares/0/umount", &json!({})).status, 204);
    assert!(test.tv.did().is_empty());
    test.tv.state().mounts = vec![mount("//nas/films", "/mnt/films", "cifs")];
    assert_eq!(post(&test, "shares/0/umount", &json!({})).status, 204);
    assert_eq!(test.tv.did(), ["unmount /mnt/films"]);
    test.tv.state().refuses = true;
    assert_eq!(code(&post(&test, "shares/0/umount", &json!({}))), is(409, "busy"));
}

#[test]
fn drives_with_the_recordings() {
    let test = Test::new();
    {
        let mut state = test.tv.state();
        let system = Drive { is_system: true, ..drive("mmcblk0p1", "/boot") };
        state.drives = vec![system, drive("sda1", "/media/a"), drive("sdb1", "/media/b"), drive("sdc1", "")];
        state.record_dir = "/media/a/movies".into();
    }
    let list = value(&test.get("/api/v1/mounts"));
    let points: Vec<_> = list["drives"].as_array().unwrap().iter().map(|drive| &drive["mount_point"]).collect();
    assert_eq!(points, ["/media/a", "/media/b", ""]);

    let unmount = |name: &str| post(&test, &format!("drives/{name}/umount"), &json!({}));
    assert_eq!(code(&unmount("sdx")), is(404, "no-such-drive"));
    assert_eq!(code(&unmount("mmcblk0p1")), is(409, "not-permitted"));
    assert_eq!((unmount("sdc1").status, unmount("sdb1").status), (204, 204));
    assert_eq!(test.tv.did(), ["unmount sdb1"]);
    test.tv.state().recording = true;
    assert_eq!(code(&unmount("sda1")), is(409, "busy"));
    test.tv.state().recording = false;
    // the recordings move to the other drive
    assert_eq!(unmount("sda1").text(), r#"{"record_dir":"/media/b/movies"}"#);
    assert_eq!(test.tv.did(), ["stop timeshift", "unmount sda1", "record dir"]);
    test.tv.state().drives.remove(1);
    assert_eq!(code(&unmount("sdb1")), is(409, "no-other-drive"));

    assert_eq!(post(&test, "drives/sdc1/mount", &json!({})).status, 204);
    test.tv.state().refuses = true;
    assert_eq!(code(&post(&test, "drives/sdc1/mount", &json!({}))), is(409, "mount-failed"));
}

#[test]
fn the_record_directory() {
    let test = Test::new();
    let point = test.dir.path().to_path_buf();
    test.tv.state().mounts = vec![mount("x", "/", "ext4"), mount("//nas/films", &point, "cifs")];
    let set = |path: &str| post(&test, "record", &json!({"path": path}));
    let good = format!("{}/films", point.display());
    assert_eq!(value(&set(&format!(" {good}// "))), json!({"record_dir": good}));
    for bad in ["/etc", "films", &format!("{good}/../../x"), &format!("{}x", point.display())] {
        assert_eq!(code(&set(bad)), is(400, "bad-string"), "{bad}");
    }
    test.tv.state().recording = true;
    assert_eq!(code(&set(&good)), is(409, "busy"));
}

#[test]
fn looking_for_shares() {
    let test = Test::new();
    assert_eq!(
        post(&test, "scan", &json!({})).text(),
        r#"{"items":[{"ip":"192.168.0.20","name":"nas","nfs":false,"smb":true}]}"#
    );
    let mut body = json!({"host": "nas", "type": "smb"});
    let answer = post(&test, "browse", &body);
    assert_eq!((code(&answer), &value(&answer)["detail"]), (is(409, "login-needed"), &"sign in".into()));
    (body["username"], body["password"]) = ("me".into(), "right".into());
    assert_eq!(post(&test, "browse", &body).text(), r#"{"items":[{"comment":"comment","name":"nas false"}]}"#);
    for host in ["-x", "", "a b"] {
        body["host"] = host.into();
        assert_eq!(code(&post(&test, "browse", &body)), is(400, "bad-string"));
    }
}
