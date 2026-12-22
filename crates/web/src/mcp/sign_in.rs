//! How a program gets a token: OAuth 2.1 for clients without a secret, with the consent given on the TV.

use super::clients::{ACCESS_LIFETIME, NoClient, NoTokens, Said, Tokens, Wish};
use super::reply;
use crate::access::host_of;
use crate::http::{Params, Request, Response, SERVER};
use crate::json;
use crate::site::Site;
use crate::text::cut;
use serde_json::{Value, json as value};
use std::fmt::Write;

const RESOURCE: &str = "/.well-known/oauth-protected-resource";
const RESOURCE_MCP: &str = "/.well-known/oauth-protected-resource/mcp";
const SERVER_ABOUT: &str = "/.well-known/oauth-authorization-server";
const REGISTER: &str = "/oauth/register";
const AUTHORIZE: &str = "/oauth/authorize";
const WAIT: &str = "/oauth/wait";
const TOKEN: &str = "/oauth/token";
/// A tunnel may reach these, so they are named one by one.
pub(super) const PATHS: [&str; 7] = [RESOURCE, RESOURCE_MCP, SERVER_ABOUT, REGISTER, AUTHORIZE, WAIT, TOKEN];

const MOST_REDIRECTS: usize = 8;
const LONGEST_REDIRECT: usize = 2048;
const NAME: usize = 64;

pub(super) fn answer(site: &Site, request: &Request, path: &str, params: &Params) -> Response {
    let base = site.access.base_url(request);
    match path {
        REGISTER => register(site, request),
        AUTHORIZE => authorize(site, &base, params),
        WAIT => wait(site, &base, params.get("id")),
        TOKEN => token(site, request, params),
        SERVER_ABOUT => json_answer(
            200,
            &value!({
                "issuer": base,
                "authorization_endpoint": format!("{base}{AUTHORIZE}"),
                "token_endpoint": format!("{base}{TOKEN}"),
                "registration_endpoint": format!("{base}{REGISTER}"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": true,
                "token_endpoint_auth_methods_supported": ["none"],
                "scopes_supported": ["mcp"],
            }),
        ),
        _ => json_answer(
            200,
            &value!({
                "resource": format!("{base}/mcp"),
                "authorization_servers": [base],
                "bearer_methods_supported": ["header"],
                "scopes_supported": ["mcp"],
            }),
        ),
    }
}

/// Some of them have secrets, so nobody keeps them.
fn json_answer(status: u16, body: &Value) -> Response {
    reply(status, body.to_string()).with("Cache-Control", "no-store")
}

fn refused(status: u16, error: &str, why: &str) -> Response {
    json_answer(status, &value!({"error": error, "error_description": why}))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A page for the browser of who signs in, which may ask again after two seconds.
fn page(status: u16, text: &str, next: Option<&str>) -> Response {
    let next = next.map(|next| format!("<meta http-equiv=\"refresh\" content=\"2;url={}\">", escaped(next)));
    let page = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         {}<title>Neutrino</title></head><body style=\"font-family:sans-serif;margin:2em\"><h2>Neutrino</h2><p>{}</p>\
         </body></html>",
        next.unwrap_or_default(),
        escaped(text)
    );
    let answer = Response::new(status).with("Content-Type", "text/html; charset=UTF-8").with("Server", SERVER);
    answer.with("Cache-Control", "no-store").body(page)
}

fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte.into()),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// Back to the client, with its state and with who answers, so that it sees that it is the one it asked (RFC 9207).
fn back(base: &str, wish: &Wish, name: &str, value: &str) -> Response {
    let sign = if wish.redirect.contains('?') { '&' } else { '?' };
    let state = if wish.state.is_empty() { String::new() } else { format!("&state={}", encoded(&wish.state)) };
    let address = format!("{}{sign}{name}={}{state}&iss={}", wish.redirect, encoded(value), encoded(base));
    Response::new(302).with("Location", address).with("Server", SERVER)
}

/// A client may come back to an https address, or to the machine it runs on.
fn may_come_back_to(address: &str) -> bool {
    // it becomes a header, and its host is what the viewer is asked about
    let is_odd = |b: u8| b <= b' ' || b == 0x7f || b == b'\\';
    let host = host_of(address);
    if address.len() > LONGEST_REDIRECT || address.bytes().any(is_odd) || host.contains('@') {
        return false;
    }
    if address.starts_with("https://") {
        return true;
    }
    let name = if host.starts_with('[') { host } else { host.rsplit_once(':').map_or(host, |(name, _)| name) };
    address.starts_with("http://") && ["localhost", "127.0.0.1", "[::1]"].contains(&name)
}

fn register(site: &Site, request: &Request) -> Response {
    let body = json::parse(&request.body).filter(|body| request.method == "POST" && body.is_object());
    let Some(body) = body else { return refused(400, "invalid_client_metadata", "a JSON object is needed") };
    let addresses = body["redirect_uris"].as_array().filter(|list| (1..=MOST_REDIRECTS).contains(&list.len()));
    let Some(addresses) = addresses else {
        return refused(400, "invalid_redirect_uri", "redirect_uris is needed");
    };
    let good = addresses.iter().map(|address| address.as_str().filter(|address| may_come_back_to(address)));
    let Some(redirects) = good.map(|address| address.map(str::to_owned)).collect::<Option<Vec<String>>>() else {
        return refused(400, "invalid_redirect_uri", "only https, or http on localhost");
    };
    let name = json::text(&body, "client_name");
    // on the TV a line break could make a text look like one of the box
    let name: String = cut(&name, NAME).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let host = redirects.first().map_or("", |address| host_of(address));
    let name = if name.is_empty() { host.to_owned() } else { name };
    match site.clients.register(&name, redirects) {
        Ok((id, created)) => json_answer(
            201,
            &value!({
                "client_id": id,
                "client_id_issued_at": created,
                "client_name": name,
                "redirect_uris": addresses,
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
            }),
        ),
        Err(NoClient::TooMany) => refused(400, "invalid_client_metadata", "too many clients are registered"),
        Err(NoClient::Failed) => refused(500, "server_error", "no random numbers for a client id"),
    }
}

fn authorize(site: &Site, base: &str, params: &Params) -> Response {
    let get = |name| params.get(name).to_owned();
    let wish = Wish {
        client: get("client_id"),
        redirect: get("redirect_uri"),
        state: get("state"),
        challenge: get("code_challenge"),
    };
    // to an address that is not known nobody is sent
    let Some(known) = site.clients.redirects(&wish.client) else { return page(400, "Unknown client.", None) };
    if !known.contains(&wish.redirect) {
        return page(400, "The return address is not registered for this client.", None);
    }
    let is_code = params.get("response_type") == "code" && params.get("code_challenge_method") == "S256";
    if !is_code || wish.challenge.is_empty() {
        return back(base, &wish, "error", "invalid_request");
    }
    let host = host_of(&wish.redirect).to_owned();
    match site.clients.ask(wish, &host, &*site.tv) {
        Some(id) => waiting(site, &id),
        None => page(503, &site.tv.text("assistant.consent_busy"), None),
    }
}

fn waiting(site: &Site, id: &str) -> Response {
    page(200, &site.tv.text("assistant.consent_wait"), Some(&format!("{WAIT}?id={id}")))
}

fn wait(site: &Site, base: &str, id: &str) -> Response {
    match site.clients.answer(id) {
        Said::Unknown => page(404, "Unknown request.", None),
        Said::Pending => waiting(site, id),
        Said::Yes(wish, Some(code)) => back(base, &wish, "code", &code),
        Said::Yes(wish, None) => back(base, &wish, "error", "server_error"),
        Said::No(wish) => back(base, &wish, "error", "access_denied"),
    }
}

fn token(site: &Site, request: &Request, params: &Params) -> Response {
    if request.method != "POST" {
        return refused(400, "invalid_request", "POST is needed");
    }
    let client = params.get("client_id");
    let tokens = match params.get("grant_type") {
        "authorization_code" => {
            let (code, redirect) = (params.get("code"), params.get("redirect_uri"));
            site.clients.tokens_for_code(client, code, redirect, params.get("code_verifier"))
        }
        "refresh_token" => site.clients.next_tokens(client, params.get("refresh_token")),
        other => return refused(400, "unsupported_grant_type", other),
    };
    match tokens {
        Ok(Tokens { access, refresh }) => json_answer(
            200,
            &value!({
                "access_token": access,
                "token_type": "Bearer",
                "expires_in": ACCESS_LIFETIME,
                "refresh_token": refresh,
                "scope": "mcp",
            }),
        ),
        Err(NoTokens::Refused(why)) => refused(400, "invalid_grant", why),
        Err(NoTokens::Failed) => refused(500, "server_error", "no random numbers for a token"),
    }
}
