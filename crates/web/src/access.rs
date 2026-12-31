//! Who may do what: levels, tokens, signing in, and pages of others that use the browser of somebody at home.

use crate::config::{Config, list};
use crate::http::{Headers, Request};
use crate::pairing::{Device, Pairing, csrf_of};
use crate::random;
use crate::surroundings::Surroundings;
use crate::text::{same_secret, trim};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use std::collections::HashMap;
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Result, Write};
use std::net::{IpAddr, Ipv6Addr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const SESSION_COOKIE: &str = "ni-web-session";
/// Where a request with a cookie has the token that shows where it comes from.
pub(crate) const CSRF_HEADER: &str = "X-Csrf-Token";
const DEVICE_COOKIE: &str = "neutrino-device";
const SESSION_LIFETIME: i64 = 30 * 24 * 3600;
/// As long as browsers let a cookie live.
const DEVICE_LIFETIME: i64 = 34_560_000;
/// Shorter secrets of the settings are not taken.
const SHORTEST_TOKEN: usize = 32;
const FREE_TRIES: u32 = 2;
const LONGEST_WAIT: i64 = 60;
const MOST_ATTEMPTS: usize = 512;
const ATTEMPTS_LIFETIME: i64 = 600;

/// Headers a tunnel or a proxy adds and no browser at home sends.
const PROXY_HEADERS: [&str; 8] = [
    "Tailscale-Funnel-Request",
    "Forwarded",
    "X-Forwarded-For",
    "X-Forwarded-Host",
    "X-Forwarded-Proto",
    "X-Real-Ip",
    "Cf-Connecting-Ip",
    "Cf-Ray",
];

/// Domains nobody outside can have.
const HOME_DOMAINS: [&str; 11] = [
    ".local",
    ".localhost",
    ".lan",
    ".home",
    ".home.arpa",
    ".internal",
    ".localdomain",
    ".intranet",
    ".private",
    ".fritz.box",
    ".speedport.ip",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[default]
    Public,
    Read,
    Write,
    System,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Read => "read",
            Self::Write => "write",
            Self::System => "system",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Public, Self::Read, Self::Write, Self::System].into_iter().find(|level| level.name() == name)
    }
}

/// Somebody who signed in with the password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// On the steady clock.
    pub expires: i64,
    pub csrf: String,
    pub user: String,
}

/// What a request may do, and what that comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Granted {
    pub level: Level,
    pub by: By,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    Network,
    Token,
    Session(Session),
    /// The device and its token.
    Device(Device, String),
}

impl Granted {
    /// The token a request with this cookie has to carry when it changes something, as a page of another site can
    /// make a browser send the cookie, but does not know it.
    pub fn csrf(&self) -> Option<String> {
        match &self.by {
            By::Session(session) => Some(session.csrf.clone()),
            By::Device(_, token) => Some(csrf_of(token)),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoSignIn {
    /// Authentication is off, the password is the one that was shipped.
    Off,
    NoPassword,
    /// Too many wrong ones; seconds to wait.
    Wait(i64),
    Wrong,
    /// The box has no random numbers.
    Failed,
}

pub struct Access {
    authenticate: bool,
    user: String,
    password: String,
    trusted: Option<IpAddr>,
    host_names: Vec<String>,
    surroundings: Arc<dyn Surroundings>,
    pub pairing: Arc<Pairing>,
    tokens: Mutex<Vec<(Level, String)>>,
    sessions: Mutex<HashMap<String, Session>>,
    attempts: Mutex<HashMap<IpAddr, Attempts>>,
}

#[derive(Default)]
struct Attempts {
    failed: u32,
    last: i64,
    blocked_until: i64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Access {
    pub fn new(config: &Config, surroundings: Arc<dyn Surroundings>, pairing: Arc<Pairing>) -> Self {
        let tokens = list(&config.tokens).into_iter().filter_map(|entry| {
            let (level, secret) = entry.split_once(':')?;
            let level = Level::from_name(level).filter(|level| *level > Level::Public)?;
            (secret.len() >= SHORTEST_TOKEN).then(|| (level, secret.to_owned()))
        });
        Self {
            authenticate: config.authenticate,
            user: config.user.clone(),
            password: config.password.clone(),
            trusted: config.trusted_client.parse().ok(),
            host_names: list(&config.host_names).iter().map(|name| host_name(name)).collect(),
            tokens: Mutex::new(tokens.collect()),
            sessions: Mutex::default(),
            attempts: Mutex::default(),
            surroundings,
            pairing,
        }
    }

    /// Whoever is at home may operate the box without signing in.
    pub(crate) fn is_open_at_home(&self) -> bool {
        !self.authenticate
    }

    pub fn surroundings(&self) -> &dyn Surroundings {
        &*self.surroundings
    }

    /// Leaves the address of the server and a new token for the programs of the box, in files only its user reads.
    /// Without them those programs get nothing: requests of the box itself count for nothing, see `network_level`.
    pub fn announce(&self, dir: &Path, port: u16) -> Result<()> {
        let token = random::hex::<32>()?;
        match DirBuilder::new().mode(0o700).create(dir) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        for (name, text) in [("api-url", format!("http://127.0.0.1:{port}\n")), ("api-token", format!("{token}\n"))] {
            let path = dir.join(name);
            match fs::remove_file(&path) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            // create_new does not follow a link either
            File::options().write(true).create_new(true).mode(0o600).open(path)?.write_all(text.as_bytes())?;
        }
        lock(&self.tokens).push((Level::System, token));
        Ok(())
    }

    /// Every token is compared, so the time does not tell which one was close.
    fn token_level(&self, given: &str) -> Option<Level> {
        let same = |found: Option<Level>, (level, secret): &(Level, String)| {
            let is_same = same_secret(given, secret);
            found.or(is_same.then_some(*level))
        };
        lock(&self.tokens).iter().fold(None, same)
    }

    /// The level of a token, else of a session, else of a paired device or the network, whichever grants more. The
    /// cookie of a device counts over HTTPS only, where it lives.
    pub fn granted(&self, request: &Request) -> Granted {
        if let Some(level) = bearer(&request.headers).and_then(|token| self.token_level(token)) {
            return Granted { level, by: By::Token };
        }
        if let Some(session) = self.session(request) {
            return Granted { level: Level::System, by: By::Session(session) };
        }
        let level = self.network_level(request);
        match self.device(request) {
            Some((device, token)) => Granted { level: level.max(Level::Write), by: By::Device(device, token) },
            None => Granted { level, by: By::Network },
        }
    }

    /// What a caller of `/control` may do. The cookies of the web interface do not count there, since those calls
    /// carry no token that shows where they come from.
    pub fn control_level(&self, request: &Request) -> Level {
        if let Some(level) = bearer(&request.headers).and_then(|token| self.token_level(token)) {
            return level;
        }
        if self.basic_sign_in(request) { Level::System } else { self.network_level(request) }
    }

    fn basic_sign_in(&self, request: &Request) -> bool {
        let given = scheme(&request.headers, "basic ").and_then(|text| BASE64.decode(text).ok());
        let Some(given) = given.and_then(|bytes| String::from_utf8(bytes).ok()) else { return false };
        given.split_once(':').is_some_and(|(user, password)| self.check(request.client, user, password).is_ok())
    }

    /// The name and the password. Guessing gets slower with every wrong one.
    fn check(&self, client: IpAddr, user: &str, password: &str) -> std::result::Result<(), NoSignIn> {
        // before authentication is on, the password is no secret
        if !self.authenticate {
            return Err(NoSignIn::Off);
        }
        if self.password.is_empty() {
            return Err(NoSignIn::NoPassword);
        }
        let now = self.surroundings.steady();
        let mut attempts = lock(&self.attempts);
        attempts.retain(|_, a| now - a.last <= ATTEMPTS_LIFETIME || a.blocked_until > now);
        while attempts.len() >= MOST_ATTEMPTS && !attempts.contains_key(&client) {
            let oldest = attempts.iter().min_by_key(|(_, a)| a.last).map(|(client, _)| *client);
            oldest.map(|client| attempts.remove(&client));
        }
        if let Some(wait) = attempts.get(&client).map(|a| a.blocked_until - now).filter(|wait| *wait > 0) {
            return Err(NoSignIn::Wait(wait));
        }
        // both are compared in any case
        if same_secret(user, &self.user) & same_secret(password, &self.password) {
            attempts.remove(&client);
            return Ok(());
        }
        let entry = attempts.entry(client).or_default();
        entry.failed = entry.failed.saturating_add(1);
        entry.last = now;
        if entry.failed > FREE_TRIES {
            entry.blocked_until = now + LONGEST_WAIT.min(1 << (entry.failed - FREE_TRIES).min(6));
        }
        Err(NoSignIn::Wrong)
    }

    /// Opens a session; the answer has its token for the cookie.
    pub fn sign_in(
        &self,
        client: IpAddr,
        user: &str,
        password: &str,
    ) -> std::result::Result<(String, Session), NoSignIn> {
        self.check(client, user, password)?;
        let now = self.surroundings.steady();
        let failed = |_| NoSignIn::Failed;
        let (token, csrf) = (random::hex::<32>().map_err(failed)?, random::hex::<16>().map_err(failed)?);
        let session = Session { expires: now + SESSION_LIFETIME, csrf, user: user.into() };
        let mut sessions = lock(&self.sessions);
        sessions.retain(|_, session| session.expires > now);
        sessions.insert(token.clone(), session.clone());
        Ok((token, session))
    }

    pub fn may_sign_in(&self) -> std::result::Result<(), NoSignIn> {
        match (self.authenticate, self.password.is_empty()) {
            (false, _) => Err(NoSignIn::Off),
            (true, true) => Err(NoSignIn::NoPassword),
            _ => Ok(()),
        }
    }

    pub fn session(&self, request: &Request) -> Option<Session> {
        let token = cookie(&request.headers, SESSION_COOKIE);
        lock(&self.sessions).get(token).filter(|session| session.expires > self.surroundings.steady()).cloned()
    }

    /// Seconds a session has left.
    pub fn time_left(&self, session: &Session) -> i64 {
        (session.expires - self.surroundings.steady()).max(0)
    }

    /// Whether there was one.
    pub fn sign_out(&self, request: &Request) -> bool {
        lock(&self.sessions).remove(cookie(&request.headers, SESSION_COOKIE)).is_some()
    }

    /// The paired device that asks, and its token.
    pub fn device(&self, request: &Request) -> Option<(Device, String)> {
        let token = cookie(&request.headers, DEVICE_COOKIE);
        if !request.secure {
            return None;
        }
        self.pairing.device_of(token).map(|device| (device, token.to_owned()))
    }

    /// What the network alone grants. Nothing to what came through a proxy or a tunnel, whatever address that shows,
    /// and nothing to the box itself: what runs on it fetches addresses that others name, as a player does for a page.
    pub fn network_level(&self, request: &Request) -> Level {
        if self.from_internet(&request.headers) || self.is_own_address(request) {
            return Level::Public;
        }
        let is_trusted = self.trusted == Some(request.client);
        match (is_trusted, is_private(request.client), self.authenticate) {
            (true, _, _) | (_, true, false) => Level::System,
            (_, true, true) => Level::Read,
            _ => Level::Public,
        }
    }

    fn is_own_address(&self, request: &Request) -> bool {
        let client = request.client;
        client.is_loopback() || client == request.local || self.surroundings.addresses().contains(&client)
    }

    /// The request came through a tunnel or a proxy, or to the address under which that shows the box.
    pub fn from_internet(&self, headers: &Headers) -> bool {
        // a proxy brings its own port, and a name may end with a dot
        let name = |host: &str| {
            let host = host.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':').to_ascii_lowercase();
            host.strip_suffix('.').unwrap_or(&host).to_owned()
        };
        let asked = name(headers.get("Host"));
        let is_public_name = || !asked.is_empty() && asked == name(host_of(&self.public_url()));
        PROXY_HEADERS.iter().any(|name| !headers.get(name).is_empty()) || is_public_name()
    }

    /// The address on the internet with its scheme and without a slash at the end; empty without one.
    pub fn public_url(&self) -> String {
        let url = self.surroundings.public_url();
        let url = url.trim_matches([' ', '\t']).trim_end_matches('/');
        if url.is_empty() || url.contains("://") { url.into() } else { format!("https://{url}") }
    }

    /// The address the client has the box under, without a path.
    pub fn base_url(&self, request: &Request) -> String {
        let headers = &request.headers;
        if !self.from_internet(headers) {
            return format!("{}://{}", if request.secure { "https" } else { "http" }, headers.get("Host"));
        }
        let url = self.public_url();
        if !url.is_empty() {
            return url;
        }
        // what the proxy was asked for
        let host = [headers.get("X-Forwarded-Host"), headers.get("Host")].into_iter().find(|host| !host.is_empty());
        let scheme = if headers.get("X-Forwarded-Proto") == "http" { "http" } else { "https" };
        format!("{scheme}://{}", host.unwrap_or_default())
    }

    /// From an address at home, and not through a tunnel.
    pub fn from_home(&self, request: &Request) -> bool {
        !self.from_internet(&request.headers) && is_private(request.client)
    }

    /// A browser sent the request for a page of another site or port, or for a page that reached the box under a name
    /// that is not its own (DNS rebinding). A token shows that it was no such page: only a program sets one.
    pub fn is_foreign_page(&self, headers: &Headers) -> bool {
        if bearer(headers).is_some() {
            return false;
        }
        let host = headers.get("Host");
        if !self.is_own_host(host) {
            return true;
        }
        // browsers leave this out over plain HTTP, but send Origin with every POST from elsewhere
        let site = headers.get("Sec-Fetch-Site");
        if !site.is_empty() {
            return site != "same-origin" && site != "none";
        }
        let from = [headers.get("Origin"), headers.get("Referer")].into_iter().find(|from| !from.is_empty());
        from.is_some_and(|from| origin_host(from) != host.to_ascii_lowercase())
    }

    /// A name under which the box is asked for at home. Whoever owns another one can point it at the box, and is then
    /// one origin with it.
    fn is_own_host(&self, host: &str) -> bool {
        let name = host_name(host);
        let is_v6 = || name.split('%').next().is_some_and(|name| name.parse::<Ipv6Addr>().is_ok());
        if !name.contains('.') || name.parse::<std::net::Ipv4Addr>().is_ok() || is_v6() {
            return true;
        }
        let is_below = |domain: &str| name.len() > domain.len() && name.ends_with(domain);
        HOME_DOMAINS.iter().any(|domain| is_below(domain))
            || self.host_names.contains(&name)
            || self.surroundings.domains().iter().any(|domain| is_below(&format!(".{}", host_name(domain))))
    }
}

/// A browser sent the request and does not say for which page.
pub fn is_unknown_page(headers: &Headers) -> bool {
    let says = ["Sec-Fetch-Site", "Origin", "Referer", "Authorization"];
    headers.get("User-Agent").starts_with("Mozilla/") && says.iter().all(|name| headers.get(name).is_empty())
}

/// The value for the header that sets the cookie of a session.
pub fn session_cookie(token: &str, secure: bool) -> String {
    format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/{}", if secure { "; Secure" } else { "" })
}

pub fn no_session_cookie() -> String {
    format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
}

/// The same for a paired device; an empty token takes the cookie away.
pub fn device_cookie(token: &str) -> String {
    let lifetime = if token.is_empty() { 0 } else { DEVICE_LIFETIME };
    format!("{DEVICE_COOKIE}={token}; Max-Age={lifetime}; Path=/; HttpOnly; Secure; SameSite=Strict")
}

/// The token of a program, None without one.
pub(crate) fn bearer(headers: &Headers) -> Option<&str> {
    scheme(headers, "bearer ")
}

fn scheme<'a>(headers: &'a Headers, scheme: &str) -> Option<&'a str> {
    let (start, rest) = headers.get("Authorization").split_at_checked(scheme.len())?;
    Some(trim(rest)).filter(|rest| start.eq_ignore_ascii_case(scheme) && !rest.is_empty())
}

fn cookie<'a>(headers: &'a Headers, wanted: &str) -> &'a str {
    let mut pairs = headers.get("Cookie").split(';').filter_map(|part| trim(part).split_once('='));
    pairs.find(|(name, _)| *name == wanted).map_or("", |(_, value)| value)
}

pub(crate) fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// The name of a `Host` header, without the port and in lower case.
fn host_name(host: &str) -> String {
    if let Some(v6) = host.strip_prefix('[') {
        return v6.split_once(']').map_or(host, |(v6, _)| v6).into();
    }
    let name = host.split(':').next().unwrap_or_default();
    name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase()
}

/// Host and port of an address.
pub(crate) fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// The same in lower case. A page without an origin says `null`, which is no host.
fn origin_host(url: &str) -> String {
    if url.contains("://") { host_of(url).to_ascii_lowercase() } else { url.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surroundings::fake::Fake;
    use crate::testdir::TestDir;
    use std::os::unix::fs::{PermissionsExt, symlink};

    const LONG: &str = "0123456789abcdef0123456789abcdef";

    struct Test {
        access: Access,
        world: Arc<Fake>,
        dir: TestDir,
    }

    fn with(change: impl FnOnce(&mut Config)) -> Test {
        let (dir, world) = (TestDir::new(), Arc::new(Fake::default()));
        let mut config = Config { user: "root".into(), ..Config::default() };
        change(&mut config);
        let pairing = Arc::new(Pairing::new(dir.path().join("devices"), world.clone()));
        Test { access: Access::new(&config, world.clone(), pairing), world, dir }
    }

    fn protected() -> Test {
        with(|config| (config.authenticate, config.password) = (true, "right".into()))
    }

    fn from(client: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".into(),
            uri: "/".into(),
            headers: headers.iter().copied().collect(),
            body: Vec::new(),
            too_large: false,
            client: client.parse().unwrap(),
            local: "192.168.0.7".parse().unwrap(),
            secure: false,
        }
    }

    #[test]
    fn what_the_network_grants() {
        let (open, protected) = (with(|_| ()), protected());
        let level = |test: &Test, client| test.access.granted(&from(client, &[])).level;
        let home = ["10.1.2.3", "172.16.0.1", "172.31.0.1", "192.168.0.9", "169.254.1.1", "fd12::1", "fe80::1"];
        for client in home {
            assert_eq!((level(&open, client), level(&protected, client)), (Level::System, Level::Read), "{client}");
        }
        for client in ["172.32.0.1", "192.169.0.1", "198.51.100.1", "2001:db8::1", "11.0.0.1"] {
            assert_eq!((level(&open, client), level(&protected, client)), (Level::Public, Level::Public), "{client}");
        }
        // the box itself, under any of its addresses
        for client in ["127.0.0.1", "127.1.2.3", "::1", "192.168.0.7", "10.0.0.7", "fd00::7"] {
            assert_eq!(level(&open, client), Level::Public, "{client}");
        }
        let mut other = from("192.168.5.5", &[]);
        other.local = other.client;
        assert_eq!(open.access.granted(&other).level, Level::Public);
    }

    #[test]
    fn the_trusted_client() {
        for authenticate in [false, true] {
            let test = with(|config| {
                (config.authenticate, config.password) = (authenticate, "x".into());
                config.trusted_client = "198.51.100.1".into();
            });
            assert_eq!(test.access.network_level(&from("198.51.100.1", &[])), Level::System);
            assert_eq!(test.access.network_level(&from("198.51.100.2", &[])), Level::Public);
            let proxied = from("198.51.100.1", &[("X-Real-IP", "192.168.0.9")]);
            assert_eq!(test.access.network_level(&proxied), Level::Public);
        }
        let own = with(|config| config.trusted_client = "127.0.0.1".into());
        assert_eq!(own.access.network_level(&from("127.0.0.1", &[])), Level::Public);
    }

    #[test]
    fn through_a_tunnel() {
        let test = with(|_| ());
        for name in PROXY_HEADERS {
            let request = from("192.168.0.9", &[(name, "x")]);
            assert_eq!(test.access.granted(&request).level, Level::Public, "{name}");
            assert!(!test.access.from_home(&request));
        }
        let host = |host| test.access.from_internet(&[("Host", host)].into_iter().collect());
        assert!(!host("box.example.net"));
        for url in ["https://Box.example.net/", " box.example.net ", "https://box.example.net:8443/x"] {
            *test.world.url.lock().unwrap() = url.into();
            for name in ["box.example.net", "BOX.example.net:443", "box.example.net."] {
                assert!(host(name), "{url} {name}");
            }
            assert!(!host("box") && !host("") && !host("xbox.example.net"));
        }
        assert_eq!(test.access.public_url(), "https://box.example.net:8443/x");
    }

    #[test]
    fn tokens() {
        let list = format!(
            "read:{LONG}r, write:{LONG}w,system:{LONG}s,public:{LONG}p,other:{LONG}o,read:short,{LONG}n,write:{LONG}r"
        );
        let test = with(|config| (config.tokens, config.authenticate) = (list, true));
        let level = |text: &str| {
            let granted = test.access.granted(&from("198.51.100.1", &[("Authorization", text)]));
            (granted.level, granted.by == By::Token)
        };
        assert_eq!(level(&format!("Bearer {LONG}r")), (Level::Read, true));
        assert_eq!(level(&format!("bearer  {LONG}w ")), (Level::Write, true));
        assert_eq!(level(&format!("BEARER {LONG}s")), (Level::System, true));
        for bad in [
            format!("Bearer {LONG}p"),
            format!("Bearer {LONG}o"),
            "Bearer short".into(),
            "Bearer ".into(),
            format!("Bearer {LONG}n"),
            format!("Bearer {LONG}"),
            format!("Basic {LONG}s"),
            format!("{LONG}s"),
            "Beärer x".into(),
        ] {
            assert_eq!(level(&bad), (Level::Public, false), "{bad}");
        }
        // a wrong one does not take away what the network grants
        let home = from("192.168.0.9", &[("Authorization", "Bearer wrong")]);
        assert_eq!(test.access.granted(&home).level, Level::Read);
    }

    #[test]
    fn the_programs_of_the_box() {
        let test = protected();
        let dir = test.dir.path().join("run");
        test.access.announce(&dir, 8080).unwrap();
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(read("api-url"), "http://127.0.0.1:8080\n");
        let token = read("api-token");
        assert_eq!(token.len(), 65);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&dir.join("api-token"))), (0o700, 0o600));
        let with_token = from("127.0.0.1", &[("Authorization", &format!("Bearer {}", token.trim()))]);
        assert_eq!(test.access.granted(&with_token).level, Level::System);
        assert_eq!(test.access.control_level(&with_token), Level::System);

        // a link somebody left there is replaced, not followed
        let target = test.dir.write("target", "x");
        fs::remove_file(dir.join("api-token")).unwrap();
        symlink(&target, dir.join("api-token")).unwrap();
        test.access.announce(&dir, 80).unwrap();
        assert_eq!(fs::read_to_string(target).unwrap(), "x");
        assert!(!fs::symlink_metadata(dir.join("api-token")).unwrap().is_symlink());
    }

    #[test]
    fn guessing_gets_slower() {
        let test = protected();
        let client = "192.168.0.9".parse().unwrap();
        let sign_in = |password| test.access.sign_in(client, "root", password).map(|_| ());
        assert_eq!(
            [sign_in("a"), sign_in("b"), sign_in("c")],
            [Err(NoSignIn::Wrong), Err(NoSignIn::Wrong), Err(NoSignIn::Wrong)]
        );
        // the right one does not help while it waits
        assert_eq!(sign_in("right"), Err(NoSignIn::Wait(2)));
        assert!(test.access.sign_in("192.168.0.10".parse().unwrap(), "root", "right").is_ok());
        for wait in [4, 8, 16, 32, 60, 60] {
            test.world.pass(60);
            assert_eq!(sign_in("d"), Err(NoSignIn::Wrong));
            assert_eq!(sign_in("d"), Err(NoSignIn::Wait(wait)));
        }
        test.world.pass(60);
        assert_eq!(sign_in("right"), Ok(()));
        assert_eq!(sign_in("a"), Err(NoSignIn::Wrong));
        assert_eq!(sign_in("right"), Ok(()));
        for _ in 0..3 {
            let _ = sign_in("a");
        }
        test.world.pass(601);
        assert_eq!(
            [sign_in("a"), sign_in("a"), sign_in("right")],
            [Err(NoSignIn::Wrong), Err(NoSignIn::Wrong), Ok(())]
        );
        // many addresses do not fill the memory
        for i in 0..2000_u32 {
            let _ = test.access.sign_in(IpAddr::V4(i.into()), "root", "x");
        }
        assert_eq!(lock(&test.access.attempts).len(), MOST_ATTEMPTS);
    }

    #[test]
    fn no_sign_in_without_a_secret() {
        let client = "192.168.0.9".parse().unwrap();
        assert_eq!(with(|_| ()).access.sign_in(client, "root", "").unwrap_err(), NoSignIn::Off);
        let empty = with(|config| config.authenticate = true);
        assert_eq!(empty.access.sign_in(client, "root", "").unwrap_err(), NoSignIn::NoPassword);
        assert_eq!(protected().access.sign_in(client, "other", "right").unwrap_err(), NoSignIn::Wrong);
    }

    #[test]
    fn sessions() {
        let test = protected();
        let client = "198.51.100.1";
        let (token, session) = test.access.sign_in(client.parse().unwrap(), "root", "right").unwrap();
        assert_eq!((token.len(), session.csrf.len()), (64, 32));
        let cookie = format!("a=b; ni-web-session={token}");
        let request = from(client, &[("Cookie", &cookie)]);
        let granted = test.access.granted(&request);
        assert_eq!((granted.level, granted.csrf()), (Level::System, Some(session.csrf)));
        // not on the old interface
        assert_eq!(test.access.control_level(&request), Level::Public);
        assert_eq!(test.access.granted(&from(client, &[("Cookie", "ni-web-session=")])).level, Level::Public);
        test.world.pass(SESSION_LIFETIME - 1);
        assert!(test.access.session(&request).is_some());
        test.world.pass(1);
        assert!(test.access.session(&request).is_none());

        let (token, _) = test.access.sign_in(client.parse().unwrap(), "root", "right").unwrap();
        let request = from(client, &[("Cookie", &format!("ni-web-session={token}"))]);
        assert!(test.access.sign_out(&request) && !test.access.sign_out(&request));
        assert_eq!(test.access.granted(&request).level, Level::Public);
    }

    #[test]
    fn devices_over_https_only() {
        let test = protected();
        let token = test.access.pairing.add("phone").unwrap();
        let mut request = from("192.168.0.9", &[("Cookie", &format!("neutrino-device={token}"))]);
        assert_eq!(test.access.granted(&request).by, By::Network);
        request.secure = true;
        let granted = test.access.granted(&request);
        assert_eq!((granted.level, granted.csrf()), (Level::Write, Some(csrf_of(&token))));
        let open = with(|_| ());
        let token = open.access.pairing.add("phone").unwrap();
        request.headers.set("Cookie", &format!("neutrino-device={token}"));
        assert_eq!(open.access.granted(&request).level, Level::System);
        assert_eq!(protected().access.granted(&request).level, Level::Read);
    }

    #[test]
    fn basic_on_the_old_interface() {
        let test = protected();
        let level = |text: &str| test.access.control_level(&from("198.51.100.1", &[("Authorization", text)]));
        let basic = |pair: &str| format!("Basic {}", BASE64.encode(pair));
        assert_eq!(level(&basic("root:right")), Level::System);
        assert_eq!([level(&basic("root")), level("Basic !"), level(&basic("x:right"))], [Level::Public; 3]);
        assert_eq!([level(&basic("root:a")), level(&basic("root:a"))], [Level::Public; 2]);
        assert_eq!(level(&basic("root:right")), Level::Public);
        test.world.pass(2);
        assert_eq!(level(&basic("root:right")), Level::System);
        let request = from("198.51.100.1", &[("Authorization", &basic("root:right"))]);
        assert_eq!(test.access.granted(&request).level, Level::Public);
        let open = with(|config| config.password = "right".into());
        assert_eq!(open.access.control_level(&request), Level::Public);
    }

    #[test]
    fn pages_of_others() {
        let test = with(|config| config.host_names = "tv.example.org:80, second.example.org".into());
        let is_foreign = |headers: &[(&str, &str)]| test.access.is_foreign_page(&headers.iter().copied().collect());
        for own in [
            "box",
            "192.168.0.7",
            "192.168.0.7:8080",
            "[fd00::7]:80",
            "[fe80::1%eth0]",
            "box.local",
            "Box.Fritz.Box:80",
            "box.router.example",
            "tv.example.org",
            "second.example.org:8080",
            "box.lan.",
            "localhost",
        ] {
            assert!(!is_foreign(&[("Host", own)]), "{own}");
            assert!(!is_foreign(&[("Host", own), ("Origin", &format!("http://{}", own.to_uppercase()))]), "{own}");
        }
        for other in [
            "example.org",
            "x.example.org",
            "router.example",
            "local.example",
            "192.168.0.7.example",
            "fritz.box",
            "evillocal.net",
            "1.2.3",
        ] {
            assert!(is_foreign(&[("Host", other)]), "{other}");
            assert!(is_foreign(&[("Host", other), ("Sec-Fetch-Site", "same-origin")]), "{other}");
        }
        let host = ("Host", "box:8080");
        for (site, foreign) in [("same-origin", false), ("none", false), ("same-site", true), ("cross-site", true)] {
            assert_eq!(is_foreign(&[host, ("Sec-Fetch-Site", site), ("Origin", "http://box:8080")]), foreign, "{site}");
        }
        for (from, foreign) in [
            ("http://box:8080/x", false),
            ("http://box", true),
            ("https://example.org", true),
            ("null", true),
            ("http://box:8080.example.org", true),
            ("http://example.org/box:8080", true),
        ] {
            assert_eq!(is_foreign(&[host, ("Origin", from)]), foreign, "{from}");
            assert_eq!(is_foreign(&[host, ("Referer", from)]), foreign, "{from}");
        }
        assert!(!is_foreign(&[("Host", "example.org"), ("Authorization", "Bearer x")]));
        assert!(is_foreign(&[("Host", "example.org"), ("Authorization", "Basic x")]));
    }

    #[test]
    fn pages_that_do_not_say() {
        let is_unknown = |headers: &[(&str, &str)]| is_unknown_page(&headers.iter().copied().collect());
        let agent = ("User-Agent", "Mozilla/5.0");
        assert!(is_unknown(&[agent]));
        assert!(!is_unknown(&[("User-Agent", "curl/8")]) && !is_unknown(&[]));
        for name in ["Sec-Fetch-Site", "Origin", "Referer", "Authorization"] {
            assert!(!is_unknown(&[agent, (name, "x")]));
        }
    }
}
