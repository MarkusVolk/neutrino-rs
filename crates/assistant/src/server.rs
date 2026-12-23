//! Servers in the network with more tools (Model Context Protocol, streamable HTTP).

use crate::Tool;
use crate::http::{Body, Cancel, Reply, Request, refusal};
use serde_json::{Map, Value, json};

const VERSION: &str = "2025-06-18";
const PATIENCE: u32 = 120;
/// A server may hand out its list in pages.
const MAX_PAGES: usize = 20;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    pub url: String,
    pub token: String,
}

pub struct Server {
    pub config: Config,
    /// What the server wants to speak. None before the first contact.
    version: Option<String>,
    session: String,
    last_id: u64,
}

/// The answer to this request out of a stream of events. The data lines of an event make one message.
fn in_events(stream: &str, id: u64) -> Option<Value> {
    let mut data = String::new();
    for line in stream.lines().chain([""]) {
        if let Some(more) = line.strip_prefix("data:") {
            data.push_str(more.strip_prefix(' ').unwrap_or(more));
            data.push('\n');
        } else if line.is_empty() {
            let message: Value = serde_json::from_str(&data).unwrap_or_default();
            if message["id"] == id && (message.get("result").is_some() || message.get("error").is_some()) {
                return Some(message);
            }
            data.clear();
        }
    }
    None
}

impl Server {
    pub fn new(config: Config) -> Self {
        Self { config, version: None, session: String::new(), last_id: 0 }
    }

    fn send(&mut self, method: &str, body: Option<&Value>, cancel: &Cancel) -> Result<Reply, String> {
        let mut headers =
            vec!["Content-Type: application/json".to_owned(), "Accept: application/json, text/event-stream".to_owned()];
        headers.extend(self.version.iter().map(|version| format!("MCP-Protocol-Version: {version}")));
        if !self.session.is_empty() {
            headers.push(format!("Mcp-Session-Id: {}", self.session));
        }
        if !self.config.token.is_empty() {
            headers.push(format!("Authorization: Bearer {}", self.config.token));
        }
        let text = body.map(Value::to_string);
        let body = text.as_deref().map(Body::Json);
        let reply = Request { method, url: &self.config.url, headers, body, seconds: PATIENCE }.send(cancel)?;
        if !(200..300).contains(&reply.status) {
            // the server has forgotten the session
            if reply.status == 404 && !self.session.is_empty() {
                self.session.clear();
                self.version = None;
            }
            return Err(refusal(&reply));
        }
        if !reply.session.is_empty() {
            self.session.clone_from(&reply.session);
        }
        Ok(reply)
    }

    fn call(&mut self, method: &str, params: Value, cancel: &Cancel) -> Result<Value, String> {
        self.last_id += 1;
        let id = self.last_id;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let reply = self.send("POST", Some(&message), cancel)?;
        let text = String::from_utf8_lossy(&reply.body);
        let answer = if reply.content_type.starts_with("text/event-stream") {
            in_events(&text, id)
        } else {
            serde_json::from_str(&text).ok()
        };
        let answer: Value = answer.ok_or("no response")?;
        if let Some(error) = answer.get("error") {
            return Err(error["message"].as_str().unwrap_or("error").to_owned());
        }
        Ok(answer["result"].clone())
    }

    fn connect(&mut self, cancel: &Cancel) -> Result<(), String> {
        if self.version.is_some() {
            return Ok(());
        }
        self.session.clear();
        let client = json!({"name": "neutrino", "version": env!("CARGO_PKG_VERSION")});
        let params = json!({"protocolVersion": VERSION, "capabilities": {}, "clientInfo": client});
        let answer = self.call("initialize", params, cancel)?;
        self.version = Some(answer["protocolVersion"].as_str().unwrap_or(VERSION).to_owned());
        // nobody answers this
        let _ = self.send("POST", Some(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), cancel);
        Ok(())
    }

    pub fn tools(&mut self, cancel: &Cancel) -> Result<Vec<Tool>, String> {
        self.connect(cancel)?;
        let (mut tools, mut params) = (Vec::new(), json!({}));
        for _ in 0..MAX_PAGES {
            let answer = self.call("tools/list", params, cancel)?;
            for tool in answer["tools"].as_array().into_iter().flatten() {
                let Some(name) = tool["name"].as_str().filter(|name| !name.is_empty()) else { continue };
                let schema = &tool["inputSchema"];
                tools.push(Tool {
                    name: name.to_owned(),
                    description: tool["description"].as_str().unwrap_or_default().to_owned(),
                    schema: if schema.is_object() { schema.clone() } else { json!({"type": "object"}) },
                });
            }
            match answer["nextCursor"].as_str() {
                Some(cursor) if !cursor.is_empty() => params = json!({"cursor": cursor}),
                _ => break,
            }
        }
        Ok(tools)
    }

    /// Whether it worked, and what the tool says.
    pub fn run(&mut self, tool: &str, input: &Map<String, Value>, cancel: &Cancel) -> Result<(bool, String), String> {
        let had_session = self.version.is_some();
        self.connect(cancel)?;
        let params = json!({"name": tool, "arguments": input});
        let answer = match self.call("tools/call", params.clone(), cancel) {
            // once more with a new session, as the old one was gone
            Err(_) if had_session && self.version.is_none() => {
                self.connect(cancel)?;
                self.call("tools/call", params, cancel)?
            }
            answer => answer?,
        };
        let part =
            |part: &Value| match (part["type"].as_str(), part["text"].as_str(), part["resource"]["text"].as_str()) {
                (Some("text"), Some(text), _) | (Some("resource"), _, Some(text)) => text.to_owned(),
                (kind, ..) => format!("[{}]", kind.unwrap_or_default()),
            };
        let mut text: Vec<String> = answer["content"].as_array().into_iter().flatten().map(part).collect();
        if text.is_empty() && !answer["structuredContent"].is_null() {
            text.push(answer["structuredContent"].to_string());
        }
        Ok((answer["isError"] != true, text.join("\n")))
    }

    /// The server need not keep the session any longer.
    pub fn leave(&mut self) {
        if !self.session.is_empty() {
            let _ = self.send("DELETE", None, &Cancel::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::server;

    fn answer(id: u64, result: Value) -> String {
        json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
    }

    #[test]
    fn finds_the_answer_in_a_stream() {
        let stream = "event: message\r\ndata: {\"id\":3,\"method\":\"ping\"}\r\n\r\ndata: {\"id\":3,\r\ndata: \"result\":{\"a\":1}}\r\n\r\n";
        assert_eq!(in_events(stream, 3).unwrap()["result"]["a"], 1);
        assert_eq!(in_events(stream, 4), None);
        // the last event may not be ended
        assert!(in_events("data:{\"id\":1,\"error\":{}}", 1).is_some());
    }

    #[test]
    fn lists_and_runs_the_tools_and_signs_in_again() {
        let session = "200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: s1";
        let plain = "200 OK\r\nContent-Type: application/json";
        let hello = |id| answer(id, json!({"protocolVersion": "2025-03-26"}));
        let tool = json!({"name": "light", "description": "Switches a lamp"});
        let content = json!([{"type": "text", "text": "on"}, {"type": "image"}]);
        let (url, asked) = server(vec![
            (session, hello(1)),
            ("202 Accepted", String::new()),
            (plain, answer(2, json!({"tools": [tool], "nextCursor": "2"}))),
            (plain, answer(3, json!({"tools": [{"name": "door", "inputSchema": {"type": "object", "x": 1}}]}))),
            ("404 Not Found", String::new()),
            (plain, hello(5)),
            ("202 Accepted", String::new()),
            (plain, answer(6, json!({"content": content, "isError": true}))),
        ]);
        let mut server = Server::new(Config { name: "home".into(), url, token: "t".into() });
        let cancel = Cancel::default();
        let tools = server.tools(&cancel).unwrap();
        assert_eq!(tools.iter().map(|t| &*t.name).collect::<Vec<_>>(), ["light", "door"]);
        assert_eq!((&tools[0].schema["type"], &tools[1].schema["x"]), (&json!("object"), &json!(1)));
        assert_eq!(server.run("light", &Map::new(), &cancel), Ok((false, "on\n[image]".into())));
        let asked: Vec<_> = asked.iter().take(8).collect();
        assert!(!asked[0].0.contains("Mcp-Session-Id") && asked[0].0.contains("Authorization: Bearer t\r\n"));
        assert!(
            asked[2].0.contains("Mcp-Session-Id: s1\r\n") && asked[2].0.contains("MCP-Protocol-Version: 2025-03-26")
        );
        assert!(asked[3].1.contains("\"cursor\":\"2\"") && asked[7].1.contains("\"name\":\"light\""));
    }
}
