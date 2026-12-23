//! Language models: the Claude API and servers that speak the chat completions protocol of OpenAI.

use crate::http::{Body, Cancel, Request, refusal};
use crate::{Tool, ToolCall};
use serde_json::{Map, Value, json};

const CLAUDE: &str = "https://api.anthropic.com";
const CLAUDE_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Their safeguards can decline a request, and the server can ask another model then.
const WITH_FALLBACK: [&str; 4] = ["claude-opus-5", "claude-fable-5", "claude-sonnet-5-5", "claude-sonnet-5-6"];
const MAX_TOKENS: u32 = 16_000;
/// A long answer takes its time.
const PATIENCE: u32 = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Claude,
    OpenAi,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub kind: Kind,
    /// Empty for that of Claude.
    pub url: String,
    pub key: String,
    pub model: String,
    /// Empty for what the model does by itself.
    pub effort: String,
}

impl Config {
    /// Without a model only the sentences the assistant knows are understood.
    pub fn is_complete(&self) -> bool {
        match self.kind {
            Kind::Claude => !self.key.is_empty(),
            Kind::OpenAi => !self.url.is_empty(),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub text: String,
    pub calls: Vec<ToolCall>,
}

/// A conversation with one. What was said is only added to, never changed, as the model checks that.
pub struct Model {
    config: Config,
    system: String,
    tools: Vec<Tool>,
    messages: Vec<Value>,
    /// Those of all calls of an answer go back together.
    results: Vec<Value>,
    /// Where the turn began that is under way.
    turn: usize,
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl Model {
    pub fn new(config: Config, system: &str, tools: Vec<Tool>) -> Self {
        Self { config, system: system.to_owned(), tools, messages: Vec::new(), results: Vec::new(), turn: 0 }
    }

    pub fn ask(&mut self, text: &str) {
        self.turn = self.messages.len();
        self.results.clear();
        self.messages.push(json!({"role": "user", "content": text}));
    }

    pub fn add_result(&mut self, call: &ToolCall, text: &str, is_good: bool) {
        match self.config.kind {
            Kind::Claude => {
                let mut result = json!({"type": "tool_result", "tool_use_id": call.id, "content": text});
                if !is_good {
                    result["is_error"] = true.into();
                }
                self.results.push(result);
            }
            Kind::OpenAi => {
                let text = if is_good { text.to_owned() } else { format!("Error: {text}") };
                self.messages.push(json!({"role": "tool", "tool_call_id": call.id, "content": text}));
            }
        }
    }

    /// As if the question had not been asked.
    pub fn forget_turn(&mut self) {
        self.messages.truncate(self.turn);
        self.results.clear();
    }

    pub fn answer(&mut self, cancel: &Cancel) -> Result<Answer, String> {
        match self.config.kind {
            Kind::Claude => self.answer_of_claude(cancel),
            Kind::OpenAi => self.answer_of_other(cancel),
        }
    }

    fn post(url: &str, headers: Vec<String>, body: &Value, cancel: &Cancel) -> Result<Value, String> {
        let text = body.to_string();
        let body = Some(Body::Json(&text));
        let reply = Request { method: "POST", url, headers, body, seconds: PATIENCE }.send(cancel)?;
        if reply.status != 200 {
            return Err(refusal(&reply));
        }
        serde_json::from_slice(&reply.body).map_err(|_| "unexpected reply".into())
    }

    fn answer_of_claude(&mut self, cancel: &Cancel) -> Result<Answer, String> {
        if !self.results.is_empty() {
            let results = std::mem::take(&mut self.results);
            self.messages.push(json!({"role": "user", "content": results}));
        }
        let config = &self.config;
        let mut headers = vec![
            "Content-Type: application/json".to_owned(),
            format!("x-api-key: {}", config.key),
            format!("anthropic-version: {CLAUDE_VERSION}"),
        ];
        let mut body = json!({
            "model": config.model,
            "max_tokens": MAX_TOKENS,
            "system": self.system,
            "cache_control": {"type": "ephemeral"},
            "messages": self.messages,
        });
        if !config.effort.is_empty() {
            body["output_config"] = json!({"effort": config.effort});
        }
        if !self.tools.is_empty() {
            let tool = |t: &Tool| json!({"name": t.name, "description": t.description, "input_schema": t.schema});
            body["tools"] = self.tools.iter().map(tool).collect();
        }
        if WITH_FALLBACK.iter().any(|start| config.model.starts_with(start)) {
            body["fallbacks"] = "default".into();
            headers.push(format!("anthropic-beta: {FALLBACK_BETA}"));
        }
        let base = if config.url.is_empty() { CLAUDE } else { config.url.trim_end_matches('/') };
        let root = Self::post(&format!("{base}/v1/messages"), headers, &body, cancel)?;
        let stop = text_of(&root["stop_reason"]);
        if stop == "refusal" {
            return Err("the model declined the request".into());
        }
        let content = root["content"].clone();
        let Some(blocks) = content.as_array() else { return Err("unexpected reply".into()) };
        let mut answer = Answer::default();
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => answer.text += block["text"].as_str().unwrap_or_default(),
                Some("tool_use") => answer.calls.push(ToolCall {
                    id: text_of(&block["id"]),
                    name: text_of(&block["name"]),
                    input: block["input"].as_object().cloned().unwrap_or_default(),
                }),
                _ => {}
            }
        }
        // a call that was cut off must not run
        if stop != "tool_use" && !answer.calls.is_empty() {
            return Err("the reply was cut off".into());
        }
        // it goes back as it came, with the blocks that are not read here
        self.messages.push(json!({"role": "assistant", "content": content}));
        Ok(answer)
    }

    fn answer_of_other(&mut self, cancel: &Cancel) -> Result<Answer, String> {
        let config = &self.config;
        let mut headers = vec!["Content-Type: application/json".to_owned()];
        if !config.key.is_empty() {
            headers.push(format!("Authorization: Bearer {}", config.key));
        }
        let system = json!({"role": "system", "content": self.system});
        let messages: Vec<&Value> = std::iter::once(&system).chain(&self.messages).collect();
        let mut body = json!({"model": config.model, "messages": messages});
        if !self.tools.is_empty() {
            let tool = |t: &Tool| {
                let function = json!({"name": t.name, "description": t.description, "parameters": t.schema});
                json!({"type": "function", "function": function})
            };
            body["tools"] = self.tools.iter().map(tool).collect();
        }
        let url = format!("{}/chat/completions", config.url.trim_end_matches('/'));
        let root = Self::post(&url, headers, &body, cancel)?;
        let choice = &root["choices"][0];
        let message = choice["message"].clone();
        if !message.is_object() {
            return Err("unexpected reply".into());
        }
        let calls = message["tool_calls"].as_array().into_iter().flatten().map(|call| {
            let function = &call["function"];
            // as a text by the protocol, but some give the object itself
            let input = match &function["arguments"] {
                Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
                input => input.clone(),
            };
            let input = if let Value::Object(input) = input { input } else { Map::new() };
            ToolCall { id: text_of(&call["id"]), name: text_of(&function["name"]), input }
        });
        let answer = Answer { text: text_of(&message["content"]), calls: calls.collect() };
        if choice["finish_reason"] == "length" && !answer.calls.is_empty() {
            return Err("the reply was cut off".into());
        }
        self.messages.push(message);
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::server;

    fn tools() -> Vec<Tool> {
        vec![Tool { name: "tv_zap".into(), description: "Switches".into(), schema: json!({"type": "object"}) }]
    }

    fn said(asked: &std::sync::mpsc::Receiver<(String, String)>) -> (String, Value) {
        let (head, body) = asked.recv().unwrap();
        (head, serde_json::from_str(&body).unwrap())
    }

    #[test]
    fn claude_calls_a_tool_and_gets_its_blocks_back_as_they_were() {
        let first = json!({"stop_reason": "tool_use", "content": [
            {"type": "thinking", "thinking": "", "signature": "abc"},
            {"type": "text", "text": "One moment."},
            {"type": "tool_use", "id": "t1", "name": "tv_zap", "input": {"channel": "ZDF"}},
            {"type": "tool_use", "id": "t2", "name": "tv_zap", "input": {}},
        ]});
        let second = json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "Done."}]});
        let refused = json!({"stop_reason": "refusal", "content": []});
        let cut = json!({"stop_reason": "max_tokens", "content": [{"type": "tool_use", "id": "t3", "name": "x", "input": {}}]});
        let answers = [&first, &second, &refused, &cut].map(|body| ("200 OK", body.to_string()));
        let (url, asked) = server(answers.into());
        let config = Config {
            url,
            key: "secret".into(),
            model: "claude-opus-5-6".into(),
            effort: "low".into(),
            ..Config::default()
        };
        assert!(config.is_complete() && !Config::default().is_complete());
        let mut model = Model::new(config, "Be brief.", tools());
        let cancel = Cancel::default();
        model.ask("ZDF please");
        let answer = model.answer(&cancel).unwrap();
        assert_eq!((&*answer.text, answer.calls.len()), ("One moment.", 2));
        assert_eq!(answer.calls[0].input["channel"], "ZDF");
        let (head, body) = said(&asked);
        assert!(head.starts_with("POST /v1/messages ") && head.contains("x-api-key: secret\r\n"));
        assert!(head.contains("anthropic-beta: server-side-fallback") && body["fallbacks"] == "default");
        assert_eq!((&body["output_config"]["effort"], &body["tools"][0]["name"]), (&json!("low"), &json!("tv_zap")));

        model.add_result(&answer.calls[0], "switched", true);
        model.add_result(&answer.calls[1], "no channel", false);
        assert_eq!(model.answer(&cancel).unwrap().text, "Done.");
        let messages = said(&asked).1["messages"].take();
        assert_eq!(messages[1]["content"], first["content"]);
        assert_eq!(messages[2]["content"].as_array().unwrap().len(), 2);
        assert_eq!(messages[2]["content"][1]["is_error"], true);

        for _ in 0..2 {
            model.ask("Something else");
            assert!(model.answer(&cancel).is_err());
            model.forget_turn();
            assert_eq!(model.messages.len(), 4);
        }
    }

    #[test]
    fn a_server_of_the_other_kind() {
        let call = json!({"id": "c1", "function": {"name": "tv_zap", "arguments": "{\"channel\":\"ZDF\"}"}});
        let first = json!({"choices": [{"finish_reason": "tool_calls",
            "message": {"role": "assistant", "content": null, "tool_calls": [call]}}]});
        let second =
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "Done."}}]});
        let (url, asked) = server(vec![
            ("200 OK", first.to_string()),
            ("200 OK", second.to_string()),
            ("401 Unauthorized", r#"{"error":"bad key"}"#.into()),
            ("200 OK", "[]".into()),
        ]);
        let config = Config { kind: Kind::OpenAi, url: format!("{url}/v1/"), model: "m".into(), ..Config::default() };
        assert!(config.is_complete());
        let mut model = Model::new(config, "Be brief.", tools());
        let cancel = Cancel::default();
        model.ask("ZDF please");
        let answer = model.answer(&cancel).unwrap();
        assert_eq!((&*answer.text, &answer.calls[0].input["channel"]), ("", &json!("ZDF")));
        let (head, body) = said(&asked);
        assert!(head.starts_with("POST /v1/chat/completions ") && !head.contains("Authorization"));
        assert_eq!((&body["messages"][0]["role"], &body["tools"][0]["type"]), (&json!("system"), &json!("function")));
        model.add_result(&answer.calls[0], "nothing", false);
        assert_eq!(model.answer(&cancel).unwrap().text, "Done.");
        assert_eq!(said(&asked).1["messages"][3]["content"], "Error: nothing");
        model.ask("More");
        assert_eq!(model.answer(&cancel), Err("bad key".into()));
        assert_eq!(model.answer(&cancel), Err("unexpected reply".into()));
    }
}
