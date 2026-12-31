//! Starts the servers and tells the clients where they are.

use crate::cert::Names;
use crate::config::{Config, HTTP_FALLBACK, HTTP_PORT, HTTPS_FALLBACK, HTTPS_PORT};
use crate::http::{Limits, Server, listen};
use crate::pairing::Pairing;
use crate::renderer::Events;
use crate::site::{Ports, Site};
use crate::ssdp::Announced;
use crate::tls;
use rustls::ServerConfig;
use std::io::{Error, Result};
use std::net::{IpAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;

/// The running servers; dropping it ends them.
pub struct Servers {
    pub site: Arc<Site>,
    /// What does not work, for the log. HTTP does.
    pub problems: Vec<String>,
    _announced: Option<Announced>,
    _events: Option<Events>,
    _http: Server,
    _https: Option<Server>,
}

/// The port, or another one if it is the usual one and taken. One that somebody chose is not replaced.
fn open(address: Option<IpAddr>, port: u16, usual: u16, fallback: u16) -> Result<(TcpListener, u16)> {
    let listener = match listen(address, port) {
        Err(_) if port == usual => listen(address, fallback)?,
        listener => listener?,
    };
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

impl Servers {
    /// Fails without HTTP; without HTTPS it goes on. In `run_dir` the programs of the box find address and token.
    pub fn start(site: Arc<Site>, config: &Config, run_dir: &Path, limits: Limits) -> Result<Self> {
        let (address, mut problems) = (config.address(), Vec::new());
        let (listener, http) = open(address, config.port, HTTP_PORT, HTTP_FALLBACK)?;
        let secure = config.https.then(|| {
            let config_for_tls = certificate(&site)?;
            let (listener, port) = open(address, config.https_port, HTTPS_PORT, HTTPS_FALLBACK)?;
            Ok::<_, Error>((listener, port, config_for_tls))
        });
        let secure = secure.and_then(|secure| secure.map_err(|e| problems.push(format!("no HTTPS: {e}"))).ok());
        // the first request already gets the ports that answer
        let https = secure.as_ref().map_or(0, |(_, port, _)| *port);
        site.set_ports(Ports { http, https });
        if let Err(e) = site.access.announce(run_dir, http) {
            problems.push(format!("the programs of the box get no token: {e}"));
        }
        let http = Server::start(listener, site.clone(), None, limits)?;
        let https = match secure {
            Some((listener, _, tls)) => Some(Server::start(listener, site.clone(), Some(tls), limits)?),
            None => None,
        };
        let announced =
            Announced::start(site.clone()).map_err(|e| problems.push(format!("phones do not find it: {e}")));
        let events = Events::start(site.clone()).map_err(|e| problems.push(format!("no events: {e}")));
        Ok(Self { site, problems, _announced: announced.ok(), _events: events.ok(), _http: http, _https: https })
    }
}

impl Site {
    pub fn pairing(&self) -> &Pairing {
        &self.access.pairing
    }

    /// Of the certificate that devices trust.
    pub fn fingerprint(&self) -> Option<String> {
        self.certificates.fingerprint()
    }

    /// It counts from the next start of the servers.
    pub fn renew_certificate(&self) -> Result<()> {
        self.certificates.renew(&names(self), self.access.surroundings().now()).map(drop)
    }
}

fn names(site: &Site) -> Names {
    let surroundings = site.access.surroundings();
    Names { host: surroundings.host_name(), addresses: surroundings.addresses() }
}

fn certificate(site: &Site) -> Result<Arc<ServerConfig>> {
    let pair = site.certificates.server(&names(site), site.access.surroundings().now())?;
    tls::server_config(&pair.key, &pair.chain).map_err(Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Test;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpStream};

    const HOME: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));

    #[test]
    fn a_port_that_is_taken() {
        let (_first, taken) = open(HOME, 0, 1, 1).unwrap();
        assert!(open(HOME, taken, 80, 0).is_err());
        let (_second, other) = open(HOME, taken, taken, 0).unwrap();
        assert!(other != taken && other != 0);
    }

    #[test]
    fn both_servers() {
        let Test { site, dir, tv: _tv, .. } = Test::new();
        dir.write("www/a.html", "page");
        // port 0: the system chooses
        let config = Config { host: "127.0.0.1".into(), https: true, ..Config::default() };
        let run = dir.path().join("run");
        let servers = Servers::start(Arc::new(site), &config, &run, Limits::default()).unwrap();
        assert!(servers.problems.is_empty(), "{:?}", servers.problems);
        let ports = servers.site.ports();
        assert!(ports.http != 0 && ports.https != 0 && ports.http != ports.https);
        assert_eq!(fs::read_to_string(run.join("api-url")).unwrap(), format!("http://127.0.0.1:{}\n", ports.http));

        // the box itself needs the token that was left there
        let token = fs::read_to_string(run.join("api-token")).unwrap();
        let ask = |headers: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", ports.http)).unwrap();
            let request =
                format!("GET /api/v1/system/info HTTP/1.1\r\nHost: box\r\nConnection: close\r\n{headers}\r\n");
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer[9..12].to_owned()
        };
        assert_eq!(
            (ask(""), ask(&format!("Authorization: Bearer {}\r\n", token.trim()))),
            ("403".into(), "200".into())
        );
        assert!(TcpStream::connect(("127.0.0.1", ports.https)).is_ok());
        drop(servers);
        assert!(TcpStream::connect(("127.0.0.1", ports.http)).is_err());
    }

    #[test]
    fn without_https() {
        let Test { site, dir, .. } = Test::new();
        // a file where the directories should be
        dir.write("https", "");
        dir.write("run", "");
        let config = Config { host: "127.0.0.1".into(), https: true, ..Config::default() };
        let servers = Servers::start(Arc::new(site), &config, &dir.path().join("run"), Limits::default()).unwrap();
        assert_eq!((servers.problems.len(), servers.site.ports().https), (2, 0));
    }
}
