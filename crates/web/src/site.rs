//! Leads each request to the part that answers it.

use crate::access::Access;
use crate::api;
use crate::cert::Certificates;
use crate::config::Config;
use crate::control;
use crate::http::plain;
use crate::http::{Files, Handler, Headers, Params, Request, Response, SERVER, Url, form_fields};
use crate::mcp::{self, Clients, Tool};
use crate::renderer::{self, Renderer};
use crate::tv::Tv;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The ports the servers have in the end; 0 for one that does not run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ports {
    pub http: u16,
    pub https: u16,
}

pub struct Site {
    pub(crate) access: Access,
    pub(crate) tv: Arc<dyn Tv>,
    pub(crate) certificates: Certificates,
    pub(crate) clients: Arc<Clients>,
    pub(crate) tools: Vec<Tool>,
    /// Held while the picture of the screen is taken.
    pub(crate) capture: Mutex<()>,
    pub(crate) renderer: Renderer,
    settings: Mutex<()>,
    /// Below it are the files of the system that `/control` shows.
    pub(crate) root: PathBuf,
    /// How long a change between TV and radio takes.
    pub(crate) mode_time: Duration,
    files: Files,
    no_keep_alive: Vec<String>,
    ports: Mutex<Ports>,
}

impl Site {
    pub fn new(
        config: &Config,
        access: Access,
        certificates: Certificates,
        clients: Arc<Clients>,
        tv: Arc<dyn Tv>,
    ) -> Self {
        let no_keep_alive = config.no_keep_alive.clone();
        let (capture, settings, ports) = (Mutex::default(), Mutex::default(), Mutex::default());
        let (root, mode_time) = ("/".into(), control::MODE_TIME);
        let files = config.files();
        Self {
            access,
            tv,
            certificates,
            clients,
            tools: mcp::tools(),
            capture,
            renderer: Renderer::default(),
            settings,
            root,
            mode_time,
            files,
            no_keep_alive,
            ports,
        }
    }

    /// A file of the web interface itself, which nothing replaces.
    pub(crate) fn own_file(&self, name: &str) -> PathBuf {
        self.files.own.join(name)
    }

    /// Held by who looks at the settings and then changes them.
    pub(crate) fn lock_settings(&self) -> MutexGuard<'_, ()> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A file for the pages.
    pub(crate) fn page(&self, url: &Url, headers: &Headers) -> Response {
        self.files.answer(url, headers).unwrap_or_else(|| error(404))
    }

    /// Those that signed in to the server for assistants.
    pub fn clients(&self) -> &Clients {
        &self.clients
    }

    pub fn ports(&self) -> Ports {
        *self.ports.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_ports(&self, ports: Ports) {
        *self.ports.lock().unwrap_or_else(PoisonError::into_inner) = ports;
    }

    /// Where a page goes on that was asked for over HTTP from outside, as signing in needs HTTPS. At home it stays:
    /// the certificate of the box would need an exception in every browser.
    fn over_https(&self, request: &Request, url: &Url) -> Option<String> {
        let port = self.ports().https;
        let is_page = url.path == "/" || url.path.len() > 5 && url.path.ends_with(".html");
        let is_read = request.method == "GET" || request.is_head();
        if port == 0 || request.secure || !is_page || !is_read || self.access.from_home(request) {
            return None;
        }
        let host = request.headers.get("Host");
        let host = match host.strip_prefix('[') {
            Some(rest) => &host[..rest.find(']')? + 2],
            None => host.split(':').next().unwrap_or_default(),
        };
        if host.is_empty() || host.contains(['/', '?', '#', '@', ' ']) {
            return None;
        }
        let port = if port == 443 { String::new() } else { format!(":{port}") };
        Some(format!("https://{host}{port}{}", request.uri))
    }
}

/// Those of the address and of a form.
fn params(request: &Request, url: &Url) -> Params {
    let mut params = url.params();
    let kind = request.headers.get("Content-Type");
    if request.method == "POST" && kind.starts_with("multipart/form-data") {
        form_fields(kind, &request.body, &mut params);
    } else if request.method == "POST" && kind.starts_with("application/x-www-form-urlencoded") {
        params.parse(&String::from_utf8_lossy(&request.body));
    }
    params
}

/// An answer without a text.
pub(crate) fn error(status: u16) -> Response {
    plain(status, "text/html")
}

impl Handler for Site {
    fn body_limit(&self, head: &Request) -> usize {
        let url = Url::new(&head.uri);
        if api::handles(&url.path) { api::body_limit(self, head, &url) } else { api::MOST_BODY }
    }

    fn answer(&self, request: Request) -> Response {
        let url = Url::new(&request.uri);
        if self.access.from_internet(&request.headers) && !mcp::handles(&url.path) {
            return error(403);
        }
        if api::handles(&url.path) {
            return api::answer(self, &request, &url);
        }
        if renderer::handles(&url.path) {
            return renderer::answer(self, &request, &url);
        }
        if !["GET", "HEAD", "POST", "PUT", "DELETE", "TRACE"].contains(&request.method.as_str()) {
            return error(501);
        }
        if let Some(address) = self.over_https(&request, &url) {
            return Response::new(302).with("Location", address).with("Server", SERVER);
        }
        if request.too_large {
            return error(413);
        }
        // the only part a tunnel or a proxy may reach
        if mcp::handles(&url.path) {
            return mcp::answer(self, &request, &url.path, &params(&request, &url));
        }
        if control::handles(&url.path) {
            return control::answer(self, &request, &url, &params(&request, &url));
        }
        self.page(&url, &request.headers)
    }

    fn keep_alive(&self, client: IpAddr) -> bool {
        !self.no_keep_alive.contains(&client.to_string())
    }
}

#[cfg(test)]
mod tests {
    use crate::fake::{Test, request};
    use crate::site::Ports;

    #[test]
    fn pages_and_what_is_none() {
        let test = Test::new();
        test.dir.write("www/index.html", "page");
        assert_eq!(test.get("/").status, 200);
        assert_eq!(test.get("/none.html").status, 404);
        assert_eq!(test.ask(request("BREW", "/")).status, 501);
        let mut large = request("POST", "/");
        large.too_large = true;
        assert_eq!(test.ask(large).status, 413);
        // the files are open to everybody at home, but not to a tunnel
        assert_eq!(test.ask(request("GET", "/").header("Cf-Ray", "x")).status, 403);
    }

    #[test]
    fn pages_go_to_https_from_outside() {
        let test = Test::new();
        let to = |uri: &str, host: &str| {
            let answer = test.ask(request("GET", uri).from("203.0.113.5").header("Host", host));
            answer.header("Location").map(str::to_owned)
        };
        assert_eq!(to("/?a=%20", "box:80").as_deref(), Some("https://box:8443/?a=%20"));
        assert_eq!(to("/a.html", "[2001:db8::7]:80").as_deref(), Some("https://[2001:db8::7]:8443/a.html"));
        for (uri, host) in [("/a.js", "box"), ("/", ""), ("/", "a@b"), ("/", "[::1")] {
            assert_eq!(to(uri, host), None, "{uri} {host}");
        }
        test.site.set_ports(Ports { http: 80, https: 443 });
        assert_eq!(to("/", "box").as_deref(), Some("https://box/"));
        assert_eq!(test.ask(request("GET", "/").header("Host", "box")).status, 404);
        assert_eq!(test.ask(request("GET", "/").from("203.0.113.5").secure()).status, 404);
        test.site.set_ports(Ports { http: 80, https: 0 });
        assert_eq!(to("/", "box"), None);
    }
}
