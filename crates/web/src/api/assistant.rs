//! The server for assistants: its settings and clients, and its tools for other programs.

use super::{Answer, Call, json, problem};
use crate::access::host_of;
use crate::http::Response;
use crate::mcp;
use crate::random;
use crate::text::trim;
use serde_json::{Map, Value, json as value};

/// The token is shown shortened, as without a password everybody at home may see this.
fn shortened(token: &str) -> String {
    let len = token.chars().count();
    if len <= 8 {
        return if token.is_empty() { "" } else { "…" }.into();
    }
    let (start, end) = (token.chars().take(4), token.chars().skip(len - 4));
    start.chain(['…']).chain(end).collect()
}

fn current(call: &Call) -> Value {
    let settings = call.site.tv.assistant();
    let host = call.request.headers.get("Host");
    let scheme = if call.request.secure { "https" } else { "http" };
    let clients = call.site.clients.list().into_iter().map(|client| {
        value!({
            "id": client.id,
            "name": client.name,
            "host": client.redirects.first().map_or("", |address| host_of(address)),
            "created": client.created,
            "signed_in_until": client.signed_in_until,
        })
    });
    value!({
        "available": true,
        "enabled": settings.enabled,
        "token": shortened(&settings.token),
        "address": if host.is_empty() { String::new() } else { format!("{scheme}://{host}/mcp") },
        "public_url": settings.public_url,
        "clients": clients.collect::<Vec<_>>(),
    })
}

pub fn state(call: &Call) -> Answer {
    Ok(json(200, &current(call)))
}

pub fn set(call: &Call) -> Answer {
    let body = call.body(&["enabled", "public_url", "new_token"], &[])?;
    let enabled = body.flag("enabled", false)?;
    let url = body.text("public_url", 256)?;
    let new_token = body.flag("new_token", false)?;
    let url = trim(&url);
    if !url.is_empty() && !url.starts_with("https://") {
        return Err(problem(400, "bad-string", "public_url is empty or an https:// address"));
    }
    let mut made = None;
    {
        let _one = call.site.lock_settings();
        let mut settings = call.site.tv.assistant();
        if new_token || enabled && settings.token.is_empty() {
            let token = random::hex::<16>();
            let token = token.map_err(|_| problem(500, "no-token", "no random numbers for a token"))?;
            settings.token.clone_from(&token);
            made = Some(token);
        }
        if body.has("enabled") {
            settings.enabled = enabled;
        }
        if body.has("public_url") {
            settings.public_url = url.into();
        }
        if !call.site.tv.set_assistant(settings) {
            return Err(problem(503, "busy", "the box did not take the change in time"));
        }
    }
    let mut state = current(call);
    if let Some(token) = made {
        // only this once in full
        state["new_token"] = token.into();
    }
    Ok(json(200, &state))
}

pub fn remove_client(call: &Call) -> Answer {
    if !call.site.clients.remove(call.arg()) {
        return Err(problem(404, "no-such-client", "no such client"));
    }
    Ok(Response::new(204))
}

pub fn remove_clients(call: &Call) -> Answer {
    call.site.clients.remove_all();
    Ok(Response::new(204))
}

pub fn tools(call: &Call) -> Answer {
    let tools = call.site.tools.iter().map(|tool| {
        value!({
            "name": tool.name,
            "description": tool.description,
            "schema": tool.schema,
            "level": tool.level.name(),
        })
    });
    Ok(json(200, &tools.collect()))
}

pub fn run_tool(call: &Call) -> Answer {
    let name = call.arg();
    let Some(tool) = call.site.tools.iter().find(|tool| tool.name == name) else {
        return Err(problem(404, "no-such-tool", format!("no tool {name}")));
    };
    if call.level() < tool.level {
        return Err(problem(403, "not-permitted", "this tool is not open to this caller"));
    }
    let body = call.request.body.trim_ascii();
    let arguments = if body.is_empty() { Some(Value::Object(Map::new())) } else { crate::json::parse(body) };
    let Some(Value::Object(arguments)) = arguments else {
        return Err(problem(400, "bad-body", "the body is one object with the arguments of the tool"));
    };
    match mcp::run(call.site, name, &arguments) {
        Ok((ok, text)) => Ok(json(200, &value!({"ok": ok, "text": text}))),
        Err(why) => Err(problem(504, "no-answer", why)),
    }
}
