//! The server for assistants (Model Context Protocol). Contract: docs/contracts/mcp.md.

mod clients;
mod sign_in;

pub use clients::{Client, Clients};

use crate::access::{Level, bearer};
use crate::http::{Params, Request, Response, SERVER};
use crate::json;
use crate::site::{Site, error};
use crate::text::same_secret;
use crate::tv::Shot;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Map, Value, json as value};
use std::time::Duration;

/// Versions whose requests stand for themselves, and those that begin with `initialize`.
const STATELESS: [&str; 1] = ["2026-07-28"];
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// Offered to a client that asks for another one.
const USUAL: &str = "2025-06-18";

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

const TOOL_TIME: Duration = Duration::from_secs(20);
/// How long a client may keep the list of the tools, in milliseconds; it only changes with the program.
const KEEP: u32 = 3_600_000;

const INSTRUCTIONS: &str = "The tools operate a Neutrino set-top box: what is on, the channel list, \
    switching channels, the programme guide, timers for recordings, volume and standby, \
    its menus and the HbbTV applications of the channels. \
    Times are the local time of the box.\n\
    A tool that operates the box answers once the action is through, with the screen it \
    left; do not call tv_screen after it and do not wait. \
    Somebody may be watching: a key does what the screen makes of it, so give tv_key the \
    screen it is meant for with on, a part of the first line tv_screen shows (live, a \
    menu's title, HbbTV). Prefer tv_menu, tv_select and tv_zap to keys. \
    What is over in the guide, tv_library plays or records from the media library of the broadcaster. \
    HbbTV: tv_hbbtv opens the application of the channel that is on, tv_plugin_start a media library \
    of any broadcaster (tv_plugins, kind media); each answers with its page, tv_key operates it, \
    tv_hbbtv with close ends it. A page may fill in after the answer; tv_screen with wait \
    answers when the screen has changed. Where a page lists entries, \
    open them with tv_select and search with tv_input instead of keys. \
    Consent to cookies or measuring is the viewer's: tell the user, and press it only if they say so. \
    tv_screenshot shows what words do not. \
    A question for the viewer at the TV, such as a pairing code, can neither be read nor \
    answered; tell the user to answer it there.";

pub struct Tool {
    pub name: String,
    pub description: String,
    /// Of its arguments, as JSON Schema.
    pub schema: Value,
    /// What `/api/v1` asks for. A client that signed in here may use all.
    pub level: Level,
}

pub fn tools() -> Vec<Tool> {
    let Some(Value::Array(list)) = json::parse(include_bytes!("tools.json")) else { return Vec::new() };
    let tools = list.into_iter().map(|mut tool| Tool {
        name: json::text(&tool, "name"),
        description: json::text(&tool, "description"),
        level: Level::from_name(&json::text(&tool, "level")).unwrap_or(Level::System),
        schema: tool["schema"].take(),
    });
    tools.collect()
}

/// Texts, numbers and booleans, and a list of them for the path of `tv_menu`.
fn are_plain(name: &str, arguments: &Map<String, Value>) -> bool {
    arguments.iter().all(|(argument, value)| match value {
        Value::Object(_) => false,
        Value::Array(list) => {
            name == "tv_menu" && argument == "path" && !list.iter().any(|value| value.is_object() || value.is_array())
        }
        _ => true,
    })
}

/// Runs a tool there is. The answer says whether it worked, an error why there is no answer.
pub(crate) fn run(site: &Site, name: &str, arguments: &Map<String, Value>) -> Result<(bool, String), String> {
    if !are_plain(name, arguments) {
        return Ok((false, "an argument is not of the type the schema of the tool names".into()));
    }
    if name == "tv_screenshot" {
        // a client of this server gets the picture itself
        return Ok((true, "GET /api/v1/osd/screenshot?format=jpeg is the picture".into()));
    }
    site.tv.run_tool(name, arguments, TOOL_TIME)
}

pub(crate) fn handles(path: &str) -> bool {
    path == "/mcp" || sign_in::PATHS.contains(&path)
}

pub(crate) fn answer(site: &Site, request: &Request, path: &str, params: &Params) -> Response {
    let settings = site.tv.assistant();
    if !settings.enabled {
        return error(404);
    }
    if path != "/mcp" {
        return sign_in::answer(site, request, path, params);
    }
    let headers = &request.headers;
    // a page must not reach the box under a name that somebody pointed to it
    let origin = headers.get("Origin");
    let origin = origin.split_once("://").map_or(origin, |(_, host)| host);
    if !origin.is_empty() && origin != headers.get("Host") {
        return error(403);
    }
    let is_token = |given: &str| !settings.token.is_empty() && same_secret(given, &settings.token);
    if !bearer(headers).is_some_and(|given| is_token(given) || site.clients.is_token(given)) {
        let about = format!("{}/.well-known/oauth-protected-resource", site.access.base_url(request));
        return error(401).with("WWW-Authenticate", format!("Bearer resource_metadata=\"{about}\""));
    }
    // there is no stream of events to open and no session to end
    if request.method != "POST" {
        return error(405);
    }
    let Some(message) = json::parse(&request.body) else {
        return Failure::new(-32700, "not JSON").status(400).answer(&Value::Null);
    };
    if !message.is_object() || json::text(&message, "jsonrpc") != "2.0" {
        let failure = Failure::new(-32600, "one JSON-RPC 2.0 message per request");
        return failure.status(400).answer(&Value::Null);
    }
    let Some(id) = message.get("id").filter(|_| message.get("method").is_some()) else {
        // nobody waits for an answer to this
        return reply(202, String::new());
    };
    match call(site, request, &message) {
        Ok(result) => reply(200, value!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()),
        Err(failure) => failure.answer(id),
    }
}

fn reply(status: u16, body: String) -> Response {
    Response::new(status).with("Content-Type", "application/json").with("Server", SERVER).body(body)
}

struct Failure {
    status: u16,
    code: i32,
    message: String,
    data: Option<Value>,
}

impl Failure {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self { status: 200, code, message: message.into(), data: None }
    }

    fn status(self, status: u16) -> Self {
        Self { status, ..self }
    }

    fn answer(self, id: &Value) -> Response {
        let mut error = value!({"code": self.code, "message": self.message});
        if let Some(data) = self.data {
            error["data"] = data;
        }
        reply(self.status, value!({"jsonrpc": "2.0", "id": id, "error": error}).to_string())
    }
}

fn call(site: &Site, request: &Request, message: &Value) -> Result<Value, Failure> {
    let method = json::text(message, "method");
    let params = &message["params"];
    // clients since 2025-06-18 name the version in the header, but only those since 2026-07-28 in the message
    let said = request.headers.get("Mcp-Protocol-Version");
    let is_named = params["_meta"].get(META_VERSION).is_some() || !said.is_empty() && !VERSIONS.contains(&said);
    let is_stateless = method != "initialize" && is_named;
    if is_stateless {
        check(request, &method, params)?;
    }
    let capabilities = value!({"tools": {"listChanged": false}});
    let mut result = match (method.as_str(), is_stateless) {
        ("initialize", _) => {
            let asked = json::text(params, "protocolVersion");
            value!({
                "protocolVersion": if VERSIONS.contains(&asked.as_str()) { &asked } else { USUAL },
                "capabilities": capabilities,
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            })
        }
        ("ping", false) => value!({}),
        ("server/discover", true) => value!({
            "supportedVersions": all_versions(),
            "capabilities": capabilities,
            "instructions": INSTRUCTIONS,
        }),
        ("tools/list", _) => {
            let tools = site.tools.iter().map(|tool| {
                value!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.schema,
                    "annotations": {"readOnlyHint": tool.level == Level::Read},
                })
            });
            value!({"tools": tools.collect::<Vec<_>>()})
        }
        ("tools/call", _) => call_tool(site, params)?,
        _ => {
            let failure = Failure::new(-32601, format!("no method {method}"));
            return Err(if is_stateless { failure.status(404) } else { failure });
        }
    };
    if is_stateless {
        result["resultType"] = "complete".into();
        result["_meta"] = value!({META_SERVER: server_info()});
        if method != "tools/call" {
            result["ttlMs"] = KEEP.into();
            result["cacheScope"] = "public".into();
        }
    }
    Ok(result)
}

fn server_info() -> Value {
    value!({"name": "neutrino", "version": env!("CARGO_PKG_VERSION")})
}

fn all_versions() -> Vec<&'static str> {
    [&STATELESS[..], &VERSIONS].concat()
}

/// A message that stands for itself is of a version known here, and the headers say the same as it does, for whoever
/// goes by them on the way.
fn check(request: &Request, method: &str, params: &Value) -> Result<(), Failure> {
    let meta = &params["_meta"];
    let version = json::text(meta, META_VERSION);
    if version.is_empty() || !meta[META_CLIENT].is_object() {
        let failure = Failure::new(-32602, format!("_meta needs {META_VERSION} and {META_CLIENT}"));
        return Err(failure.status(400));
    }
    if !STATELESS.contains(&version.as_str()) {
        let data = Some(value!({"supported": all_versions(), "requested": version}));
        return Err(Failure { data, ..Failure::new(-32022, "Unsupported protocol version").status(400) });
    }
    // what is not plain ASCII comes wrapped
    let header = |name: &str| {
        let value = request.headers.get(name);
        match value.strip_prefix("=?base64?").and_then(|value| value.strip_suffix("?=")) {
            Some(value) => BASE64.decode(value).ok().and_then(|value| String::from_utf8(value).ok()),
            None => Some(value.to_owned()),
        }
    };
    let is = |name: &str, wanted: &str| header(name).is_some_and(|value| value == wanted);
    let differs = if !is("Mcp-Protocol-Version", &version) {
        "MCP-Protocol-Version"
    } else if !is("Mcp-Method", method) {
        "Mcp-Method"
    } else if method == "tools/call" && !is("Mcp-Name", &json::text(params, "name")) {
        "Mcp-Name"
    } else {
        return Ok(());
    };
    Err(Failure::new(-32020, format!("Header mismatch: {differs} does not match the body")).status(400))
}

fn call_tool(site: &Site, params: &Value) -> Result<Value, Failure> {
    let name = json::text(params, "name");
    if !site.tools.iter().any(|tool| tool.name == name) {
        return Err(Failure::new(-32602, format!("unknown tool {name}")));
    }
    let answer = |is_error: bool, content: Value| Ok(value!({"content": [content], "isError": is_error}));
    if name == "tv_screenshot" {
        // a capture takes seconds and much memory
        let one = site.capture.try_lock();
        let shot = Shot { osd: true, video: true, crop: false, jpeg: true };
        let is_free = !matches!(one, Err(std::sync::TryLockError::WouldBlock));
        return match is_free.then(|| site.tv.screenshot(shot)) {
            Some(Ok(picture)) => {
                answer(false, value!({"type": "image", "mimeType": "image/jpeg", "data": BASE64.encode(picture)}))
            }
            _ => {
                let text = "the screen could not be captured; read it with tv_screen";
                answer(true, value!({"type": "text", "text": text}))
            }
        };
    }
    let none = Map::new();
    let arguments = params["arguments"].as_object().unwrap_or(&none);
    let (ok, text) = run(site, &name, arguments).map_err(|why| Failure::new(-32603, why))?;
    answer(!ok, value!({"type": "text", "text": text}))
}

#[cfg(test)]
mod tests;
