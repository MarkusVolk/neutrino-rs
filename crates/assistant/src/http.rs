//! Requests that can be given up. They are made by curl, which gets everything over its input, as others on the box
//! can read what is on a command line.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Gives up what is under way.
#[derive(Default)]
pub struct Cancel {
    given_up: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.given_up.store(true, Ordering::Relaxed);
        if let Some(child) = &mut *self.child() {
            let _ = child.kill();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.given_up.load(Ordering::Relaxed)
    }

    fn child(&self) -> MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub enum Body<'a> {
    Json(&'a str),
    /// The fields of a form and one file: its name, its type and where it is.
    Form(&'a [(&'a str, &'a str)], &'a str, &'a str, &'a std::path::Path),
}

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<String>,
    pub body: Option<Body<'a>>,
    pub seconds: u32,
}

#[derive(Debug, Default)]
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    /// The session of an MCP server.
    pub session: String,
    pub body: Vec<u8>,
}

/// After the answer, where the errors of curl are otherwise.
const SAYS: &str = r"%{stderr}%{http_code}\n%{content_type}\n%header{mcp-session-id}\n";

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // nothing that has a place in a request
            '\0' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Request<'_> {
    fn config(&self) -> String {
        let mut config = format!("request = {}\nurl = {}\n", quoted(self.method), quoted(self.url));
        for header in &self.headers {
            // a line of its own would be another header
            config += &format!("header = {}\n", quoted(&header.replace(['\n', '\r'], "")));
        }
        match self.body {
            Some(Body::Json(text)) => config += &format!("data-raw = {}\n", quoted(text)),
            Some(Body::Form(fields, name, kind, path)) => {
                for (field, value) in fields {
                    config += &format!("form-string = {}\n", quoted(&format!("{field}={value}")));
                }
                let file = format!("file=@{};filename={name};type={kind}", path.display());
                config += &format!("form = {}\n", quoted(&file));
            }
            None => {}
        }
        config
    }

    /// Any answer of the server is one; the error says why there is none.
    pub fn send(&self, cancel: &Cancel) -> Result<Reply, String> {
        // no redirects, as the key would go with them
        let mut command = Command::new("curl");
        command.args(["-qsSg", "--compressed", "--proto", "=http,https", "--connect-timeout", "20"]);
        command.args(["--max-time", &self.seconds.to_string(), "--max-filesize", "16M", "-A", "neutrino-rs"]);
        command.args(["-w", SAYS, "-K", "-"]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("curl: {e}"))?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        *cancel.child() = Some(child);
        if cancel.is_cancelled() {
            cancel.cancel();
        }
        let (Some(mut input), Some(mut output), Some(mut errors)) = pipes else { unreachable!("all are piped") };
        // it reads all of it before it does anything
        let _ = input.write_all(self.config().as_bytes());
        drop(input);
        let (mut body, mut said) = (Vec::new(), String::new());
        let read = output.read_to_end(&mut body).and_then(|_| errors.read_to_string(&mut said));
        let child = cancel.child().take();
        let status = child.map(|mut child| child.wait());
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        let is_good = read.is_ok() && matches!(status, Some(Ok(status)) if status.success());
        if !is_good {
            let line = said.lines().find(|line| line.starts_with("curl: ")).unwrap_or("no answer");
            // the number means nothing to the viewer
            return Err(line.split_once(") ").map_or(line, |(_, why)| why).to_owned());
        }
        let mut said = said.lines();
        let mut next = || said.next().unwrap_or_default().to_owned();
        Ok(Reply { status: next().parse().unwrap_or(0), content_type: next(), session: next(), body })
    }
}

/// What a server says about a request it refused, or the status if it says nothing that is known.
pub fn refusal(reply: &Reply) -> String {
    let root: serde_json::Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let error = &root["error"];
    let said = error["message"].as_str().or(error.as_str());
    said.map_or_else(|| format!("HTTP {}", reply.status), str::to_owned)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    /// What a server was asked: the head and the body.
    pub type Asked = (String, String);

    /// Answers one request after the other with these: headers after the status, and the body.
    pub fn server(answers: Vec<(&str, String)>) -> (String, Receiver<Asked>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers: Vec<_> = answers.into_iter().map(|(head, body)| (head.to_owned(), body)).collect();
        let (tell, asked) = channel();
        std::thread::spawn(move || {
            for (head, body) in answers {
                let mut stream = listener.accept().unwrap().0;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") && reader.read_line(&mut request).unwrap() > 0 {}
                let length =
                    request.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok());
                if request.to_lowercase().contains("expect: 100-continue") {
                    stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                }
                let mut sent = vec![0; length.unwrap_or(0)];
                reader.read_exact(&mut sent).unwrap();
                let _ = tell.send((request, String::from_utf8_lossy(&sent).into_owned()));
                let head = format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all((head + &body).as_bytes()).unwrap();
            }
        });
        (address, asked)
    }

    fn post<'a>(url: &'a str, body: &'a str) -> Request<'a> {
        let headers = vec!["Content-Type: application/json".into(), "x-key: a\"b\\c".into()];
        Request { method: "POST", url, headers, body: Some(Body::Json(body)), seconds: 5 }
    }

    #[test]
    fn a_request_arrives_as_it_is_and_nothing_of_it_is_on_the_command_line() {
        let head = "200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: s1";
        let (url, asked) =
            server(vec![(head, "{}".into()), ("400 Bad", r#"{"error":{"message":"no such model"}}"#.into())]);
        let body = "{\"a\":\"\\\"quoted\\\" \\n @file ü\"}";
        let reply = post(&url, body).send(&Cancel::default()).unwrap();
        assert_eq!((reply.status, &*reply.content_type, &*reply.session), (200, "application/json", "s1"));
        assert_eq!(reply.body, b"{}");
        let (head, sent) = asked.recv().unwrap();
        assert!(head.starts_with("POST / HTTP") && head.contains("x-key: a\"b\\c\r\n"), "{head}");
        assert_eq!(sent, body);
        let reply = post(&url, "@/etc/passwd").send(&Cancel::default()).unwrap();
        assert_eq!((reply.status, refusal(&reply)), (400, "no such model".into()));
        assert_eq!(asked.recv().unwrap().1, "@/etc/passwd");
        assert_eq!(refusal(&Reply { status: 502, ..Reply::default() }), "HTTP 502");
    }

    #[test]
    fn a_request_can_be_given_up_and_says_why_it_failed() {
        // takes the connection and never answers
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let cancel = Cancel::default();
        let begun = Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                cancel.cancel();
            });
            assert!(post(&url, "{}").send(&cancel).is_err());
        });
        assert!(begun.elapsed() < Duration::from_secs(3));
        // and nothing begins any more
        assert!(post(&url, "{}").send(&cancel).is_err());
        drop(listener);
        let why = post(&url, "{}").send(&Cancel::default()).unwrap_err();
        assert!(!why.starts_with("curl") && why.to_lowercase().contains("connect"), "{why}");
    }
}
