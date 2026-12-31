//! `/api/v1`. Contract: docs/contracts/web.md, section 2.

mod assistant;
mod channels;
mod extensions;
mod guide;
mod mounts;
mod recordings;
mod sign_in;
mod system;
mod timers;

use crate::access::{Granted, Level};
use crate::http::{Body, Request, Response, SERVER, Url};
use crate::site::Site;
use crate::text::{decode, same_secret};
use crate::{access, json};
use Level::{Public, Read, System, Write};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// The most a body may have, but for a piece of a file for an extension.
pub(crate) const MOST_BODY: usize = 256 * 1024;
const UPLOAD: &str = "ext/{}/upload";

pub(crate) type Answer = Result<Response, Problem>;

struct Route {
    method: &'static str,
    path: &'static str,
    level: Level,
    answer: fn(&Call) -> Answer,
}

const fn route(method: &'static str, path: &'static str, level: Level, answer: fn(&Call) -> Answer) -> Route {
    Route { method, path, level, answer }
}

/// Each with the level it needs at least. A path with a word goes before one with `{}` in that place.
const ROUTES: &[Route] = &[
    route("GET", "system/info", Read, system::info),
    route("GET", "system/standby", Read, system::standby),
    route("POST", "system/standby", System, system::set_standby),
    route("POST", "system/message", Write, system::message),
    route("POST", "system/power", System, system::power),
    route("GET", "channels", Read, channels::list),
    route("GET", "channels/current", Read, channels::current),
    route("GET", "channels/{}", Read, channels::one),
    route("GET", "channels/{}/logo", Read, channels::logo),
    route("GET", "bouquets", Read, channels::bouquets),
    route("POST", "zap", Write, channels::zap),
    route("GET", "osd/remote/keys", Read, system::keys),
    route("GET", "osd/remote/layout", Read, system::layout),
    route("POST", "osd/remote/key", Write, system::key),
    route("GET", "osd/screenshot", Read, system::screenshot),
    route("GET", "epg/current", Read, guide::current),
    route("GET", "epg/grid", Read, guide::grid),
    route("GET", "epg/events/{}", Read, guide::event),
    route("GET", "epg/library", Read, guide::library),
    route("POST", "epg/library/play", Write, guide::play),
    route("POST", "epg/library/record", Write, guide::record),
    route("GET", "timers", Read, timers::list),
    route("POST", "timers", Write, timers::new),
    route("GET", "timers/series", Read, timers::series),
    route("POST", "timers/series", Write, timers::series_new),
    route("DELETE", "timers/series/{}", Write, timers::series_delete),
    route("DELETE", "timers/{}", Write, timers::delete),
    route("GET", "recordings", Read, recordings::list),
    route("GET", "recordings/{}/file", Read, recordings::file),
    route("GET", "recordings/{}/cover", Read, recordings::cover),
    route("POST", "recordings/covers", System, recordings::covers),
    route("POST", "recordings/{}/play", Write, recordings::play),
    route("POST", "recordings/{}/rename", System, recordings::rename),
    route("DELETE", "recordings/{}", System, recordings::delete),
    route("GET", "mounts", Read, mounts::list),
    route("POST", "mounts/shares", System, mounts::share_new),
    route("POST", "mounts/shares/{}", System, mounts::share_set),
    route("DELETE", "mounts/shares/{}", System, mounts::share_delete),
    route("POST", "mounts/shares/{}/mount", Write, mounts::share_mount),
    route("POST", "mounts/shares/{}/umount", Write, mounts::share_unmount),
    route("POST", "mounts/drives/{}/mount", Write, mounts::drive_mount),
    route("POST", "mounts/drives/{}/umount", Write, mounts::drive_unmount),
    route("POST", "mounts/record", System, mounts::record_dir),
    route("POST", "mounts/scan", System, mounts::scan),
    route("POST", "mounts/browse", System, mounts::browse),
    route("GET", "stream/{}", Read, channels::stream),
    route("POST", "login", Public, sign_in::login),
    route("GET", "session", Public, sign_in::session),
    route("POST", "logout", Write, sign_in::logout),
    route("POST", "pair", Public, sign_in::pair),
    route("POST", "pair/request", Public, sign_in::pair_request),
    route("GET", "pair/wait/{}", Public, sign_in::pair_wait),
    route("POST", "pair/forget", Public, sign_in::pair_forget),
    route("GET", "pair/devices", System, sign_in::devices),
    route("DELETE", "pair/devices/{}", System, sign_in::device_delete),
    route("GET", "system/ca", Public, sign_in::authority),
    route("GET", "theme", Public, system::theme),
    route("GET", "texts", Public, system::texts),
    route("GET", "ext", Read, extensions::list),
    route("POST", "ext/{}/run", Write, extensions::run),
    route("PUT", UPLOAD, Write, extensions::upload),
    route("GET", "mcp", System, assistant::state),
    route("POST", "mcp", System, assistant::set),
    route("DELETE", "mcp/clients", System, assistant::remove_clients),
    route("DELETE", "mcp/clients/{}", System, assistant::remove_client),
    route("GET", "tools", Read, assistant::tools),
    route("POST", "tools/{}", Read, assistant::run_tool),
];

/// Why something was not done, as RFC 9457 has it.
#[derive(Debug)]
pub(crate) struct Problem {
    pub status: u16,
    pub code: &'static str,
    /// In English; the web interface has its own words for the code.
    pub detail: String,
    /// More members for the web interface.
    pub extra: Map<String, Value>,
    pub headers: Vec<(&'static str, String)>,
}

pub(crate) fn problem(status: u16, code: &'static str, detail: impl Into<String>) -> Problem {
    Problem { status, code, detail: detail.into(), extra: Map::new(), headers: Vec::new() }
}

impl Problem {
    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn extra(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.extra.insert(name.into(), value.into());
        self
    }

    fn answer(self) -> Response {
        let mut body = self.extra;
        body.insert("type".into(), format!("/errors/{}", self.code).into());
        body.insert("title".into(), title(self.status).into());
        body.insert("status".into(), self.status.into());
        body.insert("detail".into(), self.detail.into());
        let mut answer = json(self.status, &Value::Object(body));
        answer.headers = vec![("Content-Type", "application/problem+json".into())];
        answer.headers.extend(self.headers);
        answer
    }
}

fn title(status: u16) -> &'static str {
    match status {
        400 => "Bad request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not found",
        405 => "Method not allowed",
        409 => "Conflict",
        413 => "Payload too large",
        429 => "Too many requests",
        500 => "Internal error",
        501 => "Not implemented",
        503 => "Service unavailable",
        507 => "Insufficient storage",
        _ => "Error",
    }
}

pub(crate) fn json(status: u16, body: &Value) -> Response {
    Response::new(status).with("Content-Type", "application/json").body(body.to_string())
}

/// A whole file, None if it is not there.
pub(crate) fn found_file(path: &Path, kind: &str) -> Option<Response> {
    let file = std::fs::File::open(path).ok()?;
    let about = file.metadata().ok().filter(|about| about.is_file())?;
    let mut answer = Response::new(200).with("Content-Type", kind);
    answer.body = Body::File { file, start: 0, len: about.len() };
    Some(answer)
}

/// An identifier in hexadecimal digits, with or without `0x`.
pub(crate) fn parse_hex(text: &str) -> Option<u64> {
    let digits = text.strip_prefix("0x").or(text.strip_prefix("0X")).filter(|digits| !digits.is_empty());
    let digits = digits.unwrap_or(text);
    let is_good = digits.bytes().all(|b| b.is_ascii_hexdigit());
    u64::from_str_radix(digits, 16).ok().filter(|_| is_good && digits.len() <= 16)
}

pub(crate) fn parse_uint(text: &str) -> Option<u64> {
    text.parse().ok().filter(|_| text.len() <= 19 && text.bytes().all(|b| b.is_ascii_digit()))
}

/// `{"items": [...]}`
pub(crate) fn items(items: impl IntoIterator<Item = Value>) -> Value {
    Value::Object(Map::from_iter([("items".into(), items.into_iter().collect())]))
}

/// A request that may be answered, with what its handler needs.
pub(crate) struct Call<'a> {
    pub site: &'a Site,
    pub request: &'a Request,
    pub granted: Granted,
    /// What stands for the `{}` of the path.
    args: Vec<String>,
    query: BTreeMap<String, String>,
}

impl Call<'_> {
    pub fn level(&self) -> Level {
        self.granted.level
    }

    pub fn arg(&self) -> &str {
        self.args.first().map_or("", String::as_str)
    }

    pub fn query(&self, name: &str) -> Option<&str> {
        self.query.get(name).map(String::as_str)
    }

    pub fn query_flag(&self, name: &str, default: bool) -> Result<bool, Problem> {
        match self.query(name) {
            None => Ok(default),
            Some("true" | "1" | "") => Ok(true),
            Some("false" | "0") => Ok(false),
            _ => Err(problem(400, "bad-bool", format!("parameter {name} is not true or false"))),
        }
    }

    /// The body as one flat object that has no other members than these; those of `needed` have to be there.
    pub fn body(&self, members: &[&str], needed: &'static [&'static str]) -> Result<Fields, Problem> {
        let bad = || problem(400, "bad-string", "the body is not one flat object of strings, numbers and booleans");
        let body = &self.request.body;
        if body.trim_ascii().is_empty() {
            return Ok(Fields { map: Map::new(), needed });
        }
        let Some(Value::Object(map)) = json::parse(body) else { return Err(bad()) };
        for (name, value) in &map {
            if matches!(value, Value::Object(_) | Value::Array(_) | Value::Null) {
                return Err(bad());
            }
            if !members.contains(&name.as_str()) {
                let detail = format!("the body has a member this route does not take: {name}");
                return Err(problem(400, "no-such-parameter", detail));
            }
        }
        Ok(Fields { map, needed })
    }
}

pub(crate) struct Fields {
    map: Map<String, Value>,
    needed: &'static [&'static str],
}

impl Fields {
    pub fn has(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }

    fn get(&self, name: &str) -> Result<Option<&Value>, Problem> {
        match self.map.get(name) {
            None if self.needed.contains(&name) => {
                Err(problem(400, "missing-parameter", format!("the body needs {name}")))
            }
            value => Ok(value),
        }
    }

    /// Empty without one.
    pub fn text(&self, name: &str, most: usize) -> Result<String, Problem> {
        match self.get(name)? {
            None => Ok(String::new()),
            Some(Value::String(text)) if text.len() <= most => Ok(text.clone()),
            Some(_) => Err(problem(400, "bad-string", format!("{name} is not a string of at most {most} bytes"))),
        }
    }

    pub fn flag(&self, name: &str, default: bool) -> Result<bool, Problem> {
        let bad = || problem(400, "bad-bool", format!("{name} is not true or false"));
        self.get(name)?.map_or(Ok(default), |value| value.as_bool().ok_or_else(bad))
    }

    /// 0 without one.
    pub fn int(&self, name: &str) -> Result<i64, Problem> {
        let bad = || problem(400, "bad-int", format!("{name} is not a whole number"));
        self.get(name)?.map_or(Ok(0), |value| json::whole(value).ok_or_else(bad))
    }

    /// 0 without one.
    pub fn hex(&self, name: &str) -> Result<u64, Problem> {
        let bad = || problem(400, "bad-int", format!("parameter {name} is not a hexadecimal identifier"));
        self.get(name)?.map_or(Ok(0), |value| value.as_str().and_then(parse_hex).ok_or_else(bad))
    }
}

fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|part| !part.is_empty())
}

fn arguments(route: &Route, path: &[&str]) -> Option<Vec<String>> {
    let pattern: Vec<&str> = ["api", "v1"].into_iter().chain(parts(route.path)).collect();
    let fits = pattern.len() == path.len() && pattern.iter().zip(path).all(|(a, b)| *a == "{}" || a == b);
    fits.then(|| pattern.iter().zip(path).filter(|(a, _)| **a == "{}").map(|(_, b)| (*b).to_owned()).collect())
}

/// The route and its arguments, or whether the path has other methods.
fn find(method: &str, path: &str) -> Result<(&'static Route, Vec<String>), bool> {
    let method = if method == "HEAD" { "GET" } else { method };
    let path: Vec<&str> = parts(path).collect();
    let fitting = || ROUTES.iter().filter_map(|route| Some((route, arguments(route, &path)?)));
    let best = fitting().filter(|(route, _)| route.method == method).min_by_key(|(_, args)| args.len());
    best.ok_or_else(|| fitting().next().is_some())
}

/// Whether the path belongs to the interface.
pub(crate) fn handles(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// A large body is only read for a caller who may send one.
pub(crate) fn body_limit(site: &Site, head: &Request, url: &Url) -> usize {
    let Ok((route, args)) = find(&head.method, &url.path) else { return MOST_BODY };
    let is_upload = route.path == UPLOAD && !site.access.is_foreign_page(&head.headers);
    match is_upload && extensions::takes_pieces(site, &args[0], site.access.granted(head).level) {
        true => extensions::MOST_PIECE,
        false => MOST_BODY,
    }
}

pub(crate) fn answer(site: &Site, request: &Request, url: &Url) -> Response {
    let answer = dispatch(site, request, url).unwrap_or_else(Problem::answer);
    let own = |name| answer.header(name).is_some();
    let common = [
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Vary", "Cookie, Authorization"),
        ("Server", SERVER),
    ];
    let missing: Vec<_> = common.into_iter().filter(|(name, _)| !own(name)).collect();
    missing.into_iter().fold(answer, |answer, (name, value)| answer.with(name, value))
}

fn dispatch(site: &Site, request: &Request, url: &Url) -> Answer {
    let method = &request.method;
    let (route, args) = find(method, &url.path).map_err(|is_known| match is_known {
        true => problem(405, "method-not-allowed", format!("this path does not take {method}")),
        false => problem(404, "no-such-route", format!("no route {}", url.path)),
    })?;
    if request.too_large {
        return Err(problem(413, "body-too-large", "the body is larger than this server takes"));
    }
    let refused = |detail: &str| Err(problem(403, "not-permitted", detail));
    if site.access.is_foreign_page(&request.headers) {
        return refused("the page of another site cannot use this API");
    }
    let granted = site.access.granted(request);
    if granted.level < route.level {
        return refused("this endpoint is not open to this caller");
    }
    let changes = !["GET", "HEAD", "OPTIONS"].contains(&method.as_str());
    if let Some(token) = granted.csrf().filter(|_| changes)
        && (token.is_empty() || !same_secret(request.headers.get(access::CSRF_HEADER), &token))
    {
        return refused("this request changes something and carries no matching token");
    }
    let query = url.query.split('&').filter(|part| !part.is_empty()).map(|part| {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        (decode(name), decode(value))
    });
    (route.answer)(&Call { site, request, granted, args, query: query.collect() })
}

#[cfg(test)]
mod tests;
