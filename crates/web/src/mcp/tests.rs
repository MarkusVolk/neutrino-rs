use super::*;
use crate::fake::{Test, bytes, request, value as body};
use crate::pairing::About;
use crate::tv::NoScreen;
use std::fs;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const HOME: &str = "http://192.168.0.7";
const REDIRECT: &str = "https://client.example/back";
/// From RFC 7636.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

fn enabled() -> Test {
    let test = Test::new();
    {
        let mut state = test.tv.state();
        (state.assistant.enabled, state.assistant.token) = (true, TOKEN.into());
    }
    test
}

fn message(content: impl Into<Vec<u8>>) -> Request {
    request("POST", "/mcp").header("Authorization", &format!("Bearer {TOKEN}")).content(content)
}

fn ask(test: &Test, method: &str, params: Value) -> Value {
    let answer = test.ask(message(value!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string()));
    assert_eq!(answer.status, 200, "{method}");
    let answer = body(&answer);
    assert_eq!((&answer["id"], &answer["jsonrpc"]), (&7.into(), &"2.0".into()));
    answer
}

#[test]
fn off_there_is_nothing() {
    let test = Test::new();
    test.tv.state().assistant.token = TOKEN.into();
    assert_eq!(test.ask(message("{}")).status, 404);
    assert!(sign_in::PATHS.iter().all(|path| test.get(path).status == 404));
}

#[test]
fn who_may_ask() {
    let test = enabled();
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    assert_eq!(test.ask(message(ping)).text(), r#"{"id":1,"jsonrpc":"2.0","result":{}}"#);
    assert_eq!(test.ask(message(ping).header("Origin", HOME)).status, 200);
    // a page of another
    assert_eq!(test.ask(message(ping).header("Origin", "http://evil.example")).status, 403);
    assert_eq!(test.ask(message(ping).header("Origin", "null")).status, 403);

    let answer = test.post("/mcp", ping);
    let about = format!("Bearer resource_metadata=\"{HOME}/.well-known/oauth-protected-resource\"");
    assert_eq!((answer.status, answer.header("WWW-Authenticate")), (401, Some(about.as_str())));
    for wrong in ["Bearer ", "Bearer x", "Basic 0123456789abcdef0123456789abcdef", TOKEN] {
        assert_eq!(test.ask(message(ping).header("Authorization", wrong)).status, 401, "{wrong}");
    }
    // an empty token in the settings is none
    test.tv.state().assistant.token.clear();
    assert_eq!(test.ask(message(ping).header("Authorization", "Bearer ")).status, 401);
    // what opens the other interfaces does not count
    let tokens = Test::with(|config, _| config.tokens = format!("system:{TOKEN}"));
    tokens.tv.state().assistant.enabled = true;
    assert_eq!(tokens.ask(message(ping)).status, 401);
}

#[test]
fn form_of_a_message() {
    let test = enabled();
    for method in ["GET", "HEAD", "DELETE"] {
        let mut request = message("");
        request.method = method.into();
        assert_eq!(test.ask(request).status, 405);
    }
    for (content, code) in [
        ("", -32700),
        ("{", -32700),
        ("[]", -32600),
        (r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#, -32600),
        (r#"{"id":1,"method":"ping"}"#, -32600),
    ] {
        let answer = test.ask(message(content));
        assert_eq!((answer.status, &body(&answer)["error"]["code"]), (400, &code.into()), "{content}");
        assert_eq!(body(&answer)["id"], Value::Null);
    }
    for content in
        [r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, r#"{"jsonrpc":"2.0","id":1,"result":{}}"#]
    {
        let answer = test.ask(message(content));
        assert_eq!((answer.status, answer.text()), (202, ""));
    }
    let answer = test.ask(message(r#"{"jsonrpc":"2.0","id":"a","method":"x","params":[1]}"#));
    assert_eq!(answer.text(), r#"{"error":{"code":-32601,"message":"no method x"},"id":"a","jsonrpc":"2.0"}"#);
}

#[test]
fn with_initialize() {
    let test = enabled();
    for (asked, given) in
        [("2025-11-25", "2025-11-25"), ("2025-03-26", "2025-03-26"), ("2024-11-05", USUAL), ("", USUAL)]
    {
        let result = &ask(&test, "initialize", value!({"protocolVersion": asked}))["result"];
        assert_eq!(result["protocolVersion"], given);
        assert_eq!(
            (&result["serverInfo"]["name"], &result["capabilities"]["tools"]["listChanged"]),
            (&"neutrino".into(), &false.into())
        );
        assert!(result["instructions"].as_str().unwrap().contains("Times are the local time of the box.\nA tool that"));
    }
    let list = ask(&test, "tools/list", Value::Null);
    let list = list["result"]["tools"].as_array().unwrap();
    assert_eq!(list.len(), 28);
    assert!(list.iter().all(|tool| tool.as_object().unwrap().len() == 4 && tool["inputSchema"]["type"] == "object"));
    assert_eq!(ask(&test, "server/discover", Value::Null)["error"]["code"], -32601);
}

#[test]
fn requests_for_themselves() {
    let test = enabled();
    let meta = |version: &str| value!({META_VERSION: version, META_CLIENT: {}});
    let ask = |method: &str, params: Value, headers: [&str; 3]| {
        let content = value!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        let request = message(content).header("MCP-Protocol-Version", headers[0]);
        let answer = test.ask(request.header("Mcp-Method", headers[1]).header("Mcp-Name", headers[2]));
        (answer.status, body(&answer))
    };
    let new = STATELESS[0];
    let (status, answer) = ask("server/discover", value!({"_meta": meta(new)}), [new, "server/discover", ""]);
    let result = &answer["result"];
    assert_eq!((status, &result["resultType"], &result["ttlMs"]), (200, &"complete".into(), &3_600_000.into()));
    assert_eq!(result["supportedVersions"], value!(["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"]));
    assert_eq!((&result["cacheScope"], &result["_meta"][META_SERVER]["name"]), (&"public".into(), &"neutrino".into()));

    let call = value!({"_meta": meta(new), "name": "tv_status"});
    for name in ["tv_status", "=?base64?dHZfc3RhdHVz?="] {
        let (status, answer) = ask("tools/call", call.clone(), [new, "tools/call", name]);
        assert_eq!((status, &answer["result"]["ttlMs"]), (200, &Value::Null));
    }
    for (method, params, headers, wanted) in [
        ("ping", value!({"_meta": meta(new)}), [new, "ping", ""], (404, -32601)),
        ("tools/list", value!({}), [new, "tools/list", ""], (400, -32602)),
        ("tools/list", value!({"_meta": {META_VERSION: new}}), [new, "tools/list", ""], (400, -32602)),
        ("tools/list", value!({"_meta": meta("2027-01-01")}), ["2027-01-01", "tools/list", ""], (400, -32022)),
        ("tools/list", value!({"_meta": meta(new)}), ["", "tools/list", ""], (400, -32020)),
        ("tools/list", value!({"_meta": meta(new)}), ["2025-06-18", "tools/list", ""], (400, -32020)),
        ("tools/list", value!({"_meta": meta(new)}), [new, "tools/call", ""], (400, -32020)),
        ("tools/call", call.clone(), [new, "tools/call", "tv_zap"], (400, -32020)),
        ("tools/call", call.clone(), [new, "tools/call", "=?base64?!?="], (400, -32020)),
    ] {
        let (status, answer) = ask(method, params, headers);
        assert_eq!((status, answer["error"]["code"].as_i64().unwrap()), wanted, "{method} {headers:?}");
        if wanted.1 == -32022 {
            assert_eq!(answer["error"]["data"]["requested"], "2027-01-01");
        }
    }
}

#[test]
fn calling_tools() {
    let test = enabled();
    let call = |name: &str, arguments: Value| ask(&test, "tools/call", value!({"name": name, "arguments": arguments}));
    let text = |answer: &Value| (answer["result"]["isError"].clone(), answer["result"]["content"][0]["text"].clone());
    let said = |is_error: bool, text: &str| (is_error.into(), text.into());
    assert_eq!(text(&call("tv_epg", value!({"limit": 3}))), said(false, "done"));
    assert_eq!(text(&call("tv_status", "x".into())), said(false, "done"));
    assert_eq!(text(&call("tv_zap", value!({"channel": 1}))), said(true, "done"));
    assert_eq!(text(&call("tv_menu", value!({"path": ["a", 2]}))), said(false, "done"));
    let did = [r#"tv_epg {"limit":3}"#, "tv_status {}", r#"tv_zap {"channel":1}"#, r#"tv_menu {"path":["a",2]}"#];
    assert_eq!(test.tv.did(), did);

    let odd = said(true, "an argument is not of the type the schema of the tool names");
    assert_eq!(text(&call("tv_epg", value!({"limit": {}}))), odd);
    assert_eq!(text(&call("tv_epg", value!({"path": []}))), odd);
    assert_eq!(text(&call("tv_menu", value!({"path": [[]]}))), odd);
    assert_eq!(text(&call("tv_menu", value!({"set": []}))), odd);
    let answer = call("tv_none", value!({}));
    assert_eq!(answer["error"], value!({"code": -32602, "message": "unknown tool tv_none"}));
    assert!(test.tv.did().is_empty());

    let picture = value!({"type": "image", "mimeType": "image/jpeg", "data": "cGljdHVyZQ=="});
    assert_eq!(call("tv_screenshot", value!({}))["result"], value!({"content": [picture], "isError": false}));
    test.tv.state().no_screen = Some(NoScreen::ForTheViewer);
    assert_eq!(call("tv_screenshot", value!({}))["result"]["isError"], true);
    test.tv.state().is_busy = true;
    assert_eq!(call("tv_status", value!({}))["error"], value!({"code": -32603, "message": "busy"}));
}

#[test]
fn what_a_tunnel_reaches() {
    let test = enabled();
    let from = |method: &str, path: &str| request(method, path).header("X-Forwarded-For", "203.0.113.5");
    for path in
        ["/", "/index.html", "/api/v1/theme", "/control/getmode", "/mcp/", "/mcp/x", "/oauth", "/oauth/x", "//mcp"]
    {
        assert_eq!(test.ask(from("GET", path)).status, 403, "{path}");
    }
    assert_eq!(test.ask(from("POST", "/mcp")).status, 401);
    let base = |request: Request| body(&test.ask(request))["issuer"].clone();
    let about = "/.well-known/oauth-authorization-server";
    assert_eq!(base(request("GET", about)), HOME);
    assert_eq!(base(request("GET", about).secure()), "https://192.168.0.7");
    let asked = from("GET", about).header("X-Forwarded-Host", "box.example");
    assert_eq!(base(asked.header("X-Forwarded-Proto", "http")), "http://box.example");
    assert_eq!(base(from("GET", about)), "https://192.168.0.7");
    *test.world.url.lock().unwrap() = "tv.example/".into();
    assert_eq!(base(from("GET", about)), "https://tv.example");
    assert_eq!(base(request("GET", about).header("Host", "TV.example.:443")), "https://tv.example");
    assert_eq!(test.ask(request("GET", "/").header("Host", "tv.example")).status, 403);
    let resource = body(&test.ask(from("GET", "/.well-known/oauth-protected-resource/mcp")));
    assert_eq!(
        (&resource["resource"], &resource["authorization_servers"][0]),
        (&"https://tv.example/mcp".into(), &"https://tv.example".into())
    );
}

fn register(test: &Test, content: Value) -> (u16, Value) {
    let answer = test.post("/oauth/register", &content.to_string());
    (answer.status, body(&answer))
}

fn client(test: &Test) -> String {
    let (status, answer) = register(test, value!({"redirect_uris": [REDIRECT], "client_name": "Helper"}));
    assert_eq!(status, 201);
    answer["client_id"].as_str().unwrap().to_owned()
}

fn authorize(test: &Test, client: &str) -> Response {
    test.get(&format!(
        "/oauth/authorize?response_type=code&client_id={client}&redirect_uri={REDIRECT}&state=a%20b\
         &code_challenge={CHALLENGE}&code_challenge_method=S256"
    ))
}

/// Where the page goes on.
fn next(answer: &Response) -> String {
    assert_eq!(answer.status, 200);
    let (_, rest) = answer.text().split_once("content=\"2;url=").unwrap();
    rest.split('"').next().unwrap().to_owned()
}

fn token(test: &Test, content: &str) -> (u16, Value) {
    let form = request("POST", "/oauth/token").header("Content-Type", "application/x-www-form-urlencoded");
    let answer = test.ask(form.content(content));
    (answer.status, body(&answer))
}

/// A code the viewer allowed.
fn code(test: &Test, client: &str) -> String {
    let wait = next(&authorize(test, client));
    test.tv.say(true);
    let answer = test.get(&wait);
    let address = answer.header("Location").unwrap();
    let rest = address.strip_prefix("https://client.example/back?code=").unwrap();
    let (code, rest) = rest.split_once('&').unwrap();
    assert_eq!((answer.status, rest), (302, "state=a%20b&iss=http%3A%2F%2F192.168.0.7"));
    code.to_owned()
}

fn with_code(client: &str, code: &str) -> String {
    format!(
        "grant_type=authorization_code&client_id={client}&code={code}&redirect_uri={REDIRECT}&code_verifier={VERIFIER}"
    )
}

#[test]
fn registering() {
    let test = enabled();
    let (status, answer) = register(&test, value!({"redirect_uris": [REDIRECT], "client_name": "A\nb"}));
    assert_eq!((status, &answer["client_name"], &answer["redirect_uris"]), (201, &"A b".into(), &value!([REDIRECT])));
    let named = |name: &str| {
        let (_, answer) = register(&test, value!({"redirect_uris": ["http://localhost:5/x"], "client_name": name}));
        answer["client_name"].as_str().unwrap().to_owned()
    };
    assert_eq!((named(""), named(&"ä".repeat(40)).len()), ("localhost:5".into(), 64));
    for good in ["http://127.0.0.1", "http://[::1]/a", "https://a.example:9/?b"] {
        assert_eq!(register(&test, value!({"redirect_uris": [good]})).0, 201, "{good}");
    }
    for bad in [
        "http://client.example/",
        "http://localhost.example/",
        "http://localhost@evil.example/",
        "https://good.example@evil.example/",
        "https://a.example/\r\nX: y",
        "https://a.example/ b",
        "https://a.example\\b",
        "javascript:alert(1)",
        "app://x",
        "",
    ] {
        let (status, answer) = register(&test, value!({"redirect_uris": [REDIRECT, bad]}));
        assert_eq!((status, &answer["error"]), (400, &"invalid_redirect_uri".into()), "{bad}");
    }
    let long = format!("https://a.example/{}", "a".repeat(2048));
    for bad in [value!([]), value!([long]), value!([1]), value!(REDIRECT), vec![REDIRECT; 9].into()] {
        assert_eq!(register(&test, value!({"redirect_uris": bad})).0, 400);
    }
    assert_eq!(body(&test.post("/oauth/register", "[]"))["error"], "invalid_client_metadata");
    assert_eq!(test.get("/oauth/register").status, 400);
}

#[test]
fn many_clients() {
    let test = enabled();
    let first = client(&test);
    let signed_in = {
        let id = client(&test);
        assert_eq!(token(&test, &with_code(&id, &code(&test, &id))).0, 200);
        id
    };
    (2..32).for_each(|_| drop(client(&test)));
    let (status, answer) = register(&test, value!({"redirect_uris": [REDIRECT]}));
    assert_eq!((status, &answer["error_description"]), (400, &"too many clients are registered".into()));
    // the time a sign-in takes is over
    test.world.pass(720);
    client(&test);
    let ids: Vec<String> = test.site.clients.list().into_iter().map(|client| client.id).collect();
    assert!(ids.len() == 32 && ids.contains(&signed_in));
    // all of the first ones are equally old; the first in the list goes
    assert!(!ids.contains(&first));
}

#[test]
fn signing_in() {
    let test = enabled();
    let id = client(&test);
    let answer = authorize(&test, &id);
    assert!(answer.text().contains("<p>&lt;assistant.consent_wait&gt;</p>"));
    let about = test.tv.state().questions[0].about.clone();
    assert_eq!(about, About::Assistant { name: "Helper".into(), host: "client.example".into() });
    let wait = next(&answer);
    assert_eq!(next(&test.get(&wait)), wait);
    test.tv.say(true);
    let answer = test.get(&wait);
    assert!(answer.status == 302 && test.get(&wait).status == 404);
    let address = answer.header("Location").unwrap();
    let code = address.split_once("?code=").unwrap().1.split('&').next().unwrap();
    let (status, tokens) = token(&test, &with_code(&id, code));
    assert_eq!((status, &tokens["token_type"], &tokens["expires_in"]), (200, &"Bearer".into(), &3600.into()));

    let may = |token: &Value| {
        let bearer = format!("Bearer {}", token.as_str().unwrap());
        let ping = message(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        test.ask(ping.header("Authorization", &bearer)).status
    };
    assert_eq!((may(&tokens["access_token"]), may(&tokens["refresh_token"])), (200, 401));
    // once only
    assert_eq!(token(&test, &with_code(&id, code)).1["error"], "invalid_grant");

    let file = test.dir.path().join("mcp-oauth.json");
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains(tokens["access_token"].as_str().unwrap()));
    assert!(!text.contains(tokens["refresh_token"].as_str().unwrap()));

    let refresh = |token: &Value, client: &str| {
        let token = token.as_str().unwrap();
        self::token(&test, &format!("grant_type=refresh_token&client_id={client}&refresh_token={token}"))
    };
    test.world.pass(3600);
    assert_eq!(may(&tokens["access_token"]), 401);
    assert_eq!(refresh(&tokens["refresh_token"], "other").0, 400);
    let (status, again) = refresh(&tokens["refresh_token"], &id);
    assert_eq!((status, may(&again["access_token"])), (200, 200));
    assert_eq!(refresh(&tokens["refresh_token"], &id).1["error"], "invalid_grant");

    // it outlives a restart
    let kept = Clients::new(&file, test.world.clone());
    assert!(kept.is_token(again["access_token"].as_str().unwrap()));
    assert_eq!(kept.list(), test.site.clients.list());
    assert_eq!(kept.list()[0].signed_in_until, 1_800_003_600 + 90 * 86400);
    assert!(test.site.clients.remove(&id) && !test.site.clients.remove(&id));
    assert_eq!((may(&again["access_token"]), refresh(&again["refresh_token"], &id).0), (401, 400));
}

#[test]
fn codes_that_do_not_fit() {
    let test = enabled();
    let id = client(&test);
    let other = client(&test);
    let try_with = |change: &dyn Fn(String) -> String| {
        test.world.pass(31);
        let code = code(&test, &id);
        let right = with_code(&id, &code);
        let (status, answer) = token(&test, &change(right.clone()));
        assert_eq!((status, &answer["error"]), (400, &"invalid_grant".into()));
        // a wrong try ends the code
        assert_eq!(token(&test, &right).0, 400);
    };
    try_with(&|right| right.replace(VERIFIER, "x"));
    try_with(&|right| right.replace(VERIFIER, ""));
    try_with(&|right| right.replace(REDIRECT, "https://client.example/"));
    try_with(&|right| right.replace(&id, &other));
    try_with(&|right| {
        test.world.pass(600);
        right
    });
    try_with(&|right| {
        test.site.clients.remove(&id);
        right
    });
    assert_eq!(token(&test, "grant_type=password").1["error"], "unsupported_grant_type");
    assert_eq!(body(&test.get("/oauth/token?grant_type=refresh_token"))["error"], "invalid_request");
}

#[test]
fn asking_for_nothing() {
    let test = enabled();
    let id = client(&test);
    let get = |query: String| test.get(&format!("/oauth/authorize?{query}"));
    // nobody is sent to an address that is not registered
    assert_eq!(get(format!("client_id=x&redirect_uri={REDIRECT}")).status, 400);
    let answer = get(format!("client_id={id}&redirect_uri={REDIRECT}/x&response_type=code"));
    assert_eq!((answer.status, answer.header("Location")), (400, None));
    let good = format!(
        "client_id={id}&redirect_uri={REDIRECT}&response_type=code&code_challenge=x&code_challenge_method=S256"
    );
    for (part, other) in [("=code&", "=token&"), ("code_challenge=x", "code_challenge="), ("=S256", "=plain")] {
        let answer = get(good.replace(part, other));
        let address = answer.header("Location").unwrap();
        assert_eq!(address, "https://client.example/back?error=invalid_request&iss=http%3A%2F%2F192.168.0.7");
    }
    assert!(test.tv.state().questions.is_empty());
    assert_eq!(test.get("/oauth/wait?id=x").status, 404);
}

#[test]
fn questions_are_rationed() {
    let test = enabled();
    let (first, second) = (client(&test), client(&test));
    let wait = next(&authorize(&test, &first));
    // one at a time
    assert_eq!((authorize(&test, &first).status, authorize(&test, &second).status), (503, 503));
    test.tv.say(false);
    let answer = test.get(&wait);
    assert!(answer.header("Location").unwrap().contains("?error=access_denied&state=a%20b"));
    // after a no there is quiet for all
    test.world.pass(59);
    assert_eq!(authorize(&test, &second).status, 503);
    test.world.pass(1);
    let wait = next(&authorize(&test, &second));
    test.tv.say(true);
    // the same one only after a while, others at once
    assert_eq!(authorize(&test, &second).status, 503);
    next(&authorize(&test, &first));
    assert_eq!(test.get(&wait).status, 302);

    // nobody answers, not even the TV
    test.world.pass(151);
    let id = client(&test);
    let wait = next(&authorize(&test, &id));
    test.world.pass(150);
    next(&test.get(&wait));
    test.world.pass(1);
    assert!(test.get(&wait).header("Location").unwrap().contains("error=access_denied"));
}

#[test]
fn an_old_file() {
    let dir = crate::testdir::TestDir::new();
    let world = std::sync::Arc::new(crate::surroundings::fake::Fake::default());
    let grant = |client: &str, expires: i64| value!({"client": client, "expires": expires});
    let file = dir.write(
        "mcp-oauth.json",
        value!({
            "clients": {"a": {"name": "A", "created": 5, "redirect_uris": [REDIRECT], "later": 1}, "b": 1},
            "refresh_tokens": {"x": grant("a", 1_800_000_001), "y": grant("a", 1_800_000_000), "z": grant("c", 1_900_000_000)},
            "access_tokens": 5,
            "more": true,
        })
        .to_string(),
    );
    let clients = Clients::new(&file, world.clone());
    assert_eq!(clients.list().len(), 1);
    assert_eq!(clients.list()[0].signed_in_until, 1_800_000_001);
    assert!(clients.register("B", vec![REDIRECT.into()]).is_ok());
    let kept: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!((&kept["clients"]["a"]["later"], &kept["more"]), (&1.into(), &true.into()));
    assert_eq!(kept["refresh_tokens"], value!({"x": grant("a", 1_800_000_001)}));
    clients.remove_all();
    assert!(Clients::new(&file, world).list().is_empty());
}

#[test]
fn settings_in_the_api() {
    let test = Test::new();
    let get = || body(&test.get("/api/v1/mcp"));
    let post = |content: &str| test.post("/api/v1/mcp", content);
    assert_eq!(
        get(),
        value!({"available": true, "enabled": false, "token": "", "address": format!("{HOME}/mcp"), "public_url": "", "clients": []})
    );
    let state = body(&post(r#"{"enabled":true,"public_url":" https://tv.example "}"#));
    let token = state["new_token"].as_str().unwrap().to_owned();
    assert_eq!((token.len(), &state["token"]), (32, &format!("{}…{}", &token[..4], &token[28..]).into()));
    assert_eq!((&state["enabled"], &state["public_url"]), (&true.into(), &"https://tv.example".into()));
    // it is told once and stays
    let state = body(&post(r#"{"enabled":true}"#));
    assert_eq!((&state["new_token"], &test.tv.state().assistant.token), (&Value::Null, &token));
    assert_eq!(state["public_url"], "https://tv.example");
    assert_ne!(body(&post(r#"{"new_token":true}"#))["new_token"], token.as_str());
    assert_eq!(body(&post(r#"{"public_url":"","enabled":false}"#))["enabled"], false);
    test.tv.state().assistant.token = "short".into();
    assert_eq!(get()["token"], "…");
    let refusal = |answer: Response| crate::fake::code(&answer);
    assert_eq!(refusal(post(r#"{"public_url":"http://tv.example"}"#)), (400, "bad-string".into()));
    assert_eq!(refusal(post(r#"{"enabled":1}"#)), (400, "bad-bool".into()));
    test.tv.state().is_busy = true;
    assert_eq!(refusal(post(r#"{"enabled":true}"#)), (503, "busy".into()));
    test.tv.state().is_busy = false;

    test.tv.state().assistant.enabled = true;
    let id = client(&test);
    assert_eq!(
        get()["clients"],
        value!([{"id": id, "name": "Helper", "host": "client.example", "created": 1_800_000_000, "signed_in_until": 0}])
    );
    let remove = |id: &str| test.delete(&format!("/api/v1/mcp/clients/{id}"));
    assert_eq!(refusal(remove("x")), (404, "no-such-client".into()));
    assert_eq!(remove(&id).status, 204);
    client(&test);
    assert_eq!((test.delete("/api/v1/mcp/clients").status, get()["clients"].clone()), (204, value!([])));
}

#[test]
fn tools_in_the_api() {
    let test = Test::with(|config, _| {
        (config.authenticate, config.tokens) = (true, format!("write:{:-<32},system:{:+<32}", "t", "t"));
    });
    let list = body(&test.get("/api/v1/tools"));
    let list = list.as_array().unwrap();
    let count = |level: &str| list.iter().filter(|tool| tool["level"] == level).count();
    assert_eq!((count("read"), count("write"), count("system")), (11, 16, 1));
    let ask = |name: &str, content: &str, fill: Option<char>| {
        let mut request = request("POST", &format!("/api/v1/tools/{name}")).content(content);
        if let Some(fill) = fill {
            request = request.header("Authorization", &format!("Bearer t{}", fill.to_string().repeat(31)));
        }
        test.ask(request)
    };
    let refusal = |answer: Response| crate::fake::code(&answer);
    assert_eq!(bytes(ask("tv_status", "", None)), br#"{"ok":true,"text":"done"}"#);
    assert_eq!(body(&ask("tv_epg", r#"{"limit":[]}"#, None))["ok"], false);
    assert_eq!(refusal(ask("tv_none", "", None)), (404, "no-such-tool".into()));
    for (name, fill) in [("tv_zap", None), ("tv_key", None), ("tv_recording_rename", Some('-'))] {
        assert_eq!(refusal(ask(name, "", fill)), (403, "not-permitted".into()));
    }
    assert_eq!(test.tv.did(), ["tv_status {}"]);
    assert_eq!((ask("tv_zap", "{}", Some('-')).status, ask("tv_recording_rename", "{}", Some('+')).status), (200, 200));
    for bad in ["[]", "{", r#"{"a":1,"a":2}"#] {
        assert_eq!(refusal(ask("tv_epg", bad, None)), (400, "bad-body".into()));
    }
    test.tv.state().is_busy = true;
    assert_eq!(refusal(ask("tv_status", "", None)), (504, "no-answer".into()));
}
