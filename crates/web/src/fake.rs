//! A box for the tests, and a server that is asked without a network.

use crate::access::Access;
use crate::cert::Certificates;
use crate::config::Config;
use crate::http::{Handler, Headers, Request, Response};
use crate::pairing::{Pairing, Question, Viewer};
use crate::site::{Ports, Site};
use crate::surroundings::fake::Fake;
use crate::testdir::TestDir;
use crate::tv::Look;
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct FakeTv {
    pub questions: Mutex<Vec<Question>>,
    /// What the server had it do.
    pub done: Mutex<Vec<String>>,
}

impl FakeTv {
    /// The viewer answers the question on the screen.
    pub fn say(&self, yes: bool) {
        self.questions.lock().unwrap().pop().unwrap().answer(yes);
    }

    pub fn did(&self) -> Vec<String> {
        std::mem::take(&mut self.done.lock().unwrap())
    }
}

impl Viewer for FakeTv {
    fn ask(&self, question: Question) -> bool {
        self.questions.lock().unwrap().push(question);
        true
    }
}

impl Look for FakeTv {
    fn language(&self) -> String {
        "de".into()
    }
}

pub struct Test {
    pub site: Site,
    pub tv: Arc<FakeTv>,
    pub world: Arc<Fake>,
    pub dir: TestDir,
}

/// A request from 192.168.0.9 over HTTP, unless something else is said.
pub fn request(method: &str, uri: &str) -> Request {
    Request {
        method: method.into(),
        uri: uri.into(),
        headers: Headers::from_iter([("Host", "192.168.0.7")]),
        body: Vec::new(),
        too_large: false,
        client: "192.168.0.9".parse().unwrap(),
        local: "192.168.0.7".parse().unwrap(),
        secure: false,
    }
}

impl Request {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.set(name, value);
        self
    }

    pub fn content(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub fn secure(mut self) -> Self {
        self.secure = true;
        self
    }

    pub fn from(mut self, client: &str) -> Self {
        self.client = client.parse().unwrap();
        self
    }
}

impl Test {
    pub fn new() -> Self {
        Self::with(|_, _| ())
    }

    /// With a password, so that the network at home may only read.
    pub fn protected() -> Self {
        Self::with(|config, _| {
            (config.authenticate, config.user, config.password) = (true, "root".into(), "right".into());
        })
    }

    pub fn with(change: impl FnOnce(&mut Config, &TestDir)) -> Self {
        let (dir, world, tv) = (TestDir::new(), Arc::new(Fake::default()), Arc::new(FakeTv::default()));
        let types = [("html", "text/html"), ("json", "application/json")];
        let mut config = Config {
            own: dir.path().join("www"),
            types: types.map(|(a, b)| (a.into(), b.into())).into(),
            ..Config::default()
        };
        change(&mut config, &dir);
        let pairing = Arc::new(Pairing::new(dir.path().join("web-devices.json"), world.clone()));
        let access = Access::new(&config, world.clone(), pairing);
        let site = Site::new(&config, access, Certificates::new(dir.path().join("https")), tv.clone());
        site.set_ports(Ports { http: 80, https: 8443 });
        Self { site, tv, world, dir }
    }

    pub fn ask(&self, request: Request) -> Response {
        self.site.answer(request)
    }

    pub fn get(&self, uri: &str) -> Response {
        self.ask(request("GET", uri))
    }

    pub fn post(&self, uri: &str, body: &str) -> Response {
        self.ask(request("POST", uri).content(body))
    }
}

/// The body of an answer.
pub fn value(answer: &Response) -> Value {
    serde_json::from_str(answer.text()).unwrap()
}

/// The status and the code of a refusal.
#[track_caller]
pub fn code(answer: &Response) -> (u16, String) {
    assert_eq!(answer.header("Content-Type"), Some("application/problem+json"), "{answer:?}");
    let body = value(answer);
    assert_eq!(body["status"], answer.status);
    let code = body["type"].as_str().unwrap().strip_prefix("/errors/").unwrap();
    (answer.status, code.to_owned())
}

/// The same for comparing.
pub fn is(status: u16, code: &str) -> (u16, String) {
    (status, code.to_owned())
}
