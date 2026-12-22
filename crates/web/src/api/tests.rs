mod drives;
mod files;
mod live;

use super::*;
use crate::access::Level::Read;
use crate::fake::{Test, code, is, request, value};

const LOGIN: &str = "/api/v1/login";
const RIGHT: &str = r#"{"user":"root","password":"right"}"#;

/// The part of an answer's cookie that goes back.
fn cookie(answer: &Response) -> String {
    answer.header("Set-Cookie").unwrap().split(';').next().unwrap().to_owned()
}

#[test]
fn form_of_the_answers() {
    let test = Test::new();
    let answer = test.get("/api/v1/nothing");
    assert_eq!(
        answer.text(),
        r#"{"detail":"no route /api/v1/nothing","status":404,"title":"Not found","type":"/errors/no-such-route"}"#
    );
    for (name, value) in [
        ("Content-Type", "application/problem+json"),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Vary", "Cookie, Authorization"),
        ("Server", SERVER),
    ] {
        assert_eq!(answer.header(name), Some(value));
    }
    assert_eq!(code(&test.get("/api")), is(404, "no-such-route"));
    assert_eq!(code(&test.get(LOGIN)), is(405, "method-not-allowed"));
    assert_eq!(code(&test.ask(request("BREW", LOGIN))), is(405, "method-not-allowed"));
    // slashes that say nothing are left out
    assert_eq!(test.ask(request("HEAD", "//api/v1//session/")).status, 404);
    assert_eq!(test.ask(request("HEAD", "/api/v1//session/")).status, 200);
    let mut large = request("POST", LOGIN);
    large.too_large = true;
    assert_eq!(code(&test.ask(large)), is(413, "body-too-large"));
}

#[test]
fn a_word_goes_before_a_placeholder() {
    let path = |method, path| find(method, path).map(|(route, args)| (route.path, args)).unwrap();
    assert_eq!(path("GET", "/api/v1/pair/devices"), ("pair/devices", vec![]));
    assert_eq!(path("DELETE", "/api/v1/pair/devices/ab"), ("pair/devices/{}", vec!["ab".into()]));
    assert_eq!(find("GET", "/api/v1/pair/devices/ab").err(), Some(true));
    assert_eq!(find("GET", "/api/v2/session").err(), Some(false));
}

#[test]
fn what_each_level_opens() {
    let tokens = ["read", "write", "system"].map(|level| format!("{level}:{level:-<32}"));
    let test = Test::with(|config, _| (config.authenticate, config.tokens) = (true, tokens.join(",")));
    for route in ROUTES {
        let uri = format!("/api/v1/{}", route.path.replace("{}", "x"));
        for level in [Public, Read, Write, System].into_iter().filter(|level| *level < route.level) {
            let mut request = request(route.method, &uri).from("203.0.113.5");
            if level > Public {
                request = request.header("Authorization", &format!("Bearer {:-<32}", level.name()));
            }
            assert_eq!(code(&test.ask(request)), is(403, "not-permitted"), "{} {uri} {level:?}", route.method);
        }
    }
    assert!(test.tv.did().is_empty());
}

#[test]
fn other_pages_get_nothing() {
    let test = Test::new();
    for request in [
        request("GET", "/api/v1/session").header("Host", "evil.example"),
        request("GET", "/api/v1/session").header("Sec-Fetch-Site", "cross-site"),
        request("POST", "/api/v1/logout").header("Origin", "http://evil.example"),
    ] {
        assert_eq!(code(&test.ask(request)), is(403, "not-permitted"));
    }
    // through a tunnel there is not even the interface
    let answer = test.ask(request("GET", "/api/v1/session").header("X-Forwarded-For", "192.168.0.9"));
    assert_eq!((answer.status, answer.header("Content-Type"), answer.text()), (403, Some("text/html"), ""));
}

#[test]
fn bodies() {
    let test = Test::protected();
    for (body, wanted) in [
        ("[]", "bad-string"),
        ("{", "bad-string"),
        (r#"{"user":["root"],"password":"x"}"#, "bad-string"),
        (r#"{"user":null}"#, "bad-string"),
        (r#"{"user":"root","user":"root","password":"x"}"#, "bad-string"),
        (r#"{"user":"root","password":"x","more":1}"#, "no-such-parameter"),
        ("", "missing-parameter"),
        (r#"{"user":"root"}"#, "missing-parameter"),
        (r#"{"user":1,"password":"x"}"#, "bad-string"),
    ] {
        assert_eq!(code(&test.post(LOGIN, body)), is(400, wanted), "{body}");
    }
    let long = format!(r#"{{"user":"{}","password":"x"}}"#, "x".repeat(257));
    let answer = value(&test.post(LOGIN, &long));
    assert_eq!(answer["detail"], "user is not a string of at most 256 bytes");
}

#[test]
fn signing_in_and_out() {
    let test = Test::protected();
    let answer = test.post(LOGIN, RIGHT);
    let state = value(&answer);
    let csrf = state["csrf"].as_str().unwrap();
    assert_eq!(
        answer.text(),
        format!(
            r#"{{"authenticated":true,"csrf":"{csrf}","csrf_header":"X-CSRF-Token","device":"","expires_in":2592000,"http_port":80,"https_port":8443,"language":"de","level":"system","secure":false,"user":"root"}}"#
        )
    );
    let cookie = cookie(&answer);
    let with = |method: &str, path: &str| request(method, path).header("Cookie", &cookie);
    assert_eq!(value(&test.ask(with("GET", "/api/v1/session")))["authenticated"], true);
    assert_eq!(test.ask(with("GET", "/api/v1/pair/devices")).status, 200);

    // the cookie alone changes nothing, a page elsewhere can have it sent
    assert_eq!(code(&test.ask(with("POST", "/api/v1/logout"))), is(403, "not-permitted"));
    let wrong = with("POST", "/api/v1/logout").header("X-CSRF-Token", "x");
    assert_eq!(code(&test.ask(wrong)), is(403, "not-permitted"));
    let answer = test.ask(with("POST", "/api/v1/logout").header("X-CSRF-Token", csrf));
    assert_eq!((answer.status, answer.text()), (204, ""));
    assert!(answer.header("Set-Cookie").unwrap().ends_with("Max-Age=0"));
    let state = value(&test.ask(with("GET", "/api/v1/session")));
    assert_eq!((&state["authenticated"], &state["level"]), (&false.into(), &"read".into()));
}

#[test]
fn sign_ins_that_fail() {
    assert_eq!(code(&Test::new().post(LOGIN, RIGHT)), is(401, "authentication-off"));
    let none = Test::with(|config, _| config.authenticate = true);
    assert_eq!(code(&none.post(LOGIN, r#"{"user":"","password":""}"#)), is(401, "no-password"));

    let test = Test::protected();
    let wrong = r#"{"user":"root","password":"wrong"}"#;
    let answer = test.post(LOGIN, wrong);
    assert_eq!((code(&answer), answer.header("WWW-Authenticate")), (is(401, "not-permitted"), Some("Bearer")));
    assert!(answer.header("Set-Cookie").is_none());
    test.post(LOGIN, wrong);
    test.post(LOGIN, wrong);
    let answer = test.post(LOGIN, RIGHT);
    assert_eq!((code(&answer), answer.header("Retry-After")), (is(429, "too-many-attempts"), Some("2")));
    // somebody else is not held up
    assert_eq!(test.ask(request("POST", LOGIN).from("192.168.0.10").content(RIGHT)).status, 200);
    test.world.pass(2);
    assert_eq!(test.post(LOGIN, RIGHT).status, 200);
}

#[test]
fn pairing_with_the_code() {
    let test = Test::protected();
    let pairing = test.site.access.pairing.clone();
    let pair = |body: &str| test.ask(request("POST", "/api/v1/pair").secure().content(body));
    let body = format!(r#"{{"code":"{}","name":"phone"}}"#, pairing.new_code().unwrap());
    assert_eq!(code(&test.post("/api/v1/pair", &body)), is(403, "needs-https"));
    assert_eq!(code(&pair("{}")), is(400, "missing-parameter"));
    assert_eq!(code(&pair(r#"{"code":"wrong"}"#)), is(403, "bad-code"));
    let answer = pair(&body);
    let state = value(&answer);
    assert_eq!((&state["level"], &state["device"], &state["secure"]), (&"write".into(), &"phone".into(), &true.into()));
    assert_eq!(state["authenticated"], false);
    assert_eq!(code(&pair(&body)), is(403, "bad-code"));

    let cookie = cookie(&answer);
    let with = |method: &str, path: &str| request(method, path).header("Cookie", &cookie);
    let answer = test.ask(with("GET", "/api/v1/session").secure());
    assert_eq!((&value(&answer)["csrf"], &value(&answer)["level"]), (&state["csrf"], &"write".into()));
    assert!(answer.header("Set-Cookie").unwrap().starts_with(&cookie));
    // over HTTP the device is nobody
    let answer = test.ask(with("GET", "/api/v1/session"));
    assert_eq!((&value(&answer)["device"], answer.header("Set-Cookie")), (&"".into(), None));

    assert_eq!(code(&test.ask(with("POST", "/api/v1/pair/forget").secure())), is(403, "not-permitted"));
    let forget = || with("POST", "/api/v1/pair/forget").header("X-CSRF-Token", state["csrf"].as_str().unwrap());
    assert_eq!(code(&test.ask(forget())), is(403, "not-paired"));
    let answer = test.ask(forget().secure());
    assert_eq!((answer.status, pairing.devices().len()), (204, 0));
    assert!(answer.header("Set-Cookie").unwrap().starts_with("neutrino-device=; Max-Age=0"));
}

#[test]
fn pairing_with_ok_on_the_tv() {
    let test = Test::protected();
    let ask = || test.ask(request("POST", "/api/v1/pair/request").secure().content(r#"{"name":"phone"}"#));
    let wait = |id: &Value| test.ask(request("GET", &format!("/api/v1/pair/wait/{}", id.as_str().unwrap())).secure());
    assert_eq!(code(&test.post("/api/v1/pair/request", "{}")), is(403, "needs-https"));
    assert_eq!(code(&test.get("/api/v1/pair/wait/x")), is(403, "needs-https"));
    let answer = ask();
    let id = &value(&answer)["id"];
    assert_eq!((answer.status, value(&answer)["digits"].as_str().map(str::len)), (202, Some(4)));
    let busy = ask();
    assert_eq!((code(&busy), busy.header("Retry-After")), (is(429, "busy"), Some("30")));
    let answer = wait(id);
    assert_eq!((answer.status, answer.text()), (202, r#"{"state":"pending"}"#));
    test.tv.say(true);
    let answer = wait(id);
    assert_eq!((answer.status, &value(&answer)["device"]), (200, &"phone".into()));
    assert_eq!(code(&wait(id)), is(404, "no-such-request"));

    let id = &value(&ask())["id"];
    test.tv.say(false);
    assert_eq!(code(&wait(id)), is(403, "refused"));
    assert_eq!(code(&ask()), is(429, "busy"));
}

#[test]
fn the_list_of_devices() {
    let test = Test::new();
    test.site.access.pairing.add("phone").unwrap();
    let id = test.site.access.pairing.devices()[0].id.clone();
    assert_eq!(
        test.get("/api/v1/pair/devices").text(),
        format!(r#"{{"items":[{{"created":1800000000,"id":"{id}","last_used":1800000000,"name":"phone"}}]}}"#)
    );
    let delete = |id: &str| test.ask(request("DELETE", &format!("/api/v1/pair/devices/{id}")));
    assert_eq!(code(&delete("x")), is(404, "no-such-device"));
    assert_eq!(delete(&id).status, 204);
    assert_eq!(test.get("/api/v1/pair/devices").text(), r#"{"items":[]}"#);
}

#[test]
fn the_certificate_of_the_authority() {
    let test = Test::new();
    assert_eq!(code(&test.get("/api/v1/system/ca")), is(404, "no-certificate"));
    test.dir.write("https/ca.crt", "PEM");
    let answer = test.get("/api/v1/system/ca");
    assert_eq!((answer.text(), answer.header("Content-Type")), ("PEM", Some("application/x-x509-ca-cert")));
}
