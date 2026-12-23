//! The web server, as far as the menus on the TV have to do with it.

use crate::remote::{Fixed, Job, Places, Remote, config, start};
use nn_config::Settings;
use nn_secrets::Secrets;
use nn_web::config::Config;
use nn_web::pairing::Device;
use nn_web::start::Servers;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the menus want.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebJob {
    Look,
    Save(Box<Config>),
    NewCertificate,
    Pair,
    Remove(String),
    RemoveAll,
}

/// What there is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub config: Config,
    pub devices: Vec<Device>,
}

/// To be shown until a device has used the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    pub address: String,
    pub fingerprint: String,
}

/// So long the client that wanted a change may take to get its answer.
const FAREWELL: Duration = Duration::from_millis(500);

pub struct WebServer {
    fixed: Fixed,
    config: PathBuf,
    data: PathBuf,
    secrets: Arc<Mutex<Secrets>>,
    /// None while they start anew, or without any.
    servers: Option<Servers>,
    code: String,
}

impl WebServer {
    pub fn new(fixed: Fixed, config: PathBuf, data: PathBuf, secrets: Arc<Mutex<Secrets>>) -> Self {
        Self { fixed, config, data, secrets, servers: None, code: String::new() }
    }

    fn places(&self) -> Places<'_> {
        Places { config: &self.config, data: &self.data, run: "/run/neutrino".as_ref() }
    }

    /// The TV works without it.
    pub fn start(&mut self, settings: &Settings, send: impl Fn(Job) -> bool + Send + Sync + 'static) {
        let remote = Remote::new(self.fixed.clone(), settings, self.secrets.clone(), send);
        let places = self.places();
        let servers = config(&places).and_then(|config| start(remote, &config, &places));
        self.servers = servers.inspect_err(|e| eprintln!("[web] {e}")).ok();
    }

    /// While it serves.
    pub fn port(&self) -> Option<u16> {
        self.servers.as_ref()?;
        config(&self.places()).ok().map(|config| config.port)
    }

    /// Ends the servers and says so then. Not here, as a client may wait for an answer of the main loop.
    pub fn stop(&mut self, stopped: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let servers = self.servers.take();
        std::thread::Builder::new().name("web end".into()).spawn(move || {
            std::thread::sleep(FAREWELL);
            drop(servers);
            stopped();
        })?;
        Ok(())
    }

    pub fn look(&self) -> io::Result<Seen> {
        let devices = self.servers.as_ref().map(|servers| servers.site.pairing().devices()).unwrap_or_default();
        Ok(Seen { config: config(&self.places())?, devices })
    }

    pub fn save(&self, config: &Config) -> io::Result<()> {
        config.save(&self.config.join("nhttpd.conf"))
    }

    pub fn renew_certificate(&self) -> io::Result<()> {
        self.servers.as_ref().map_or(Ok(()), |servers| servers.site.renew_certificate())
    }

    /// None if HTTPS does not run or nobody can reach the box.
    pub fn invite(&mut self) -> Option<Invitation> {
        let site = &self.servers.as_ref()?.site;
        let port = site.ports().https;
        let (name, _) = nn_net::interfaces::default_route()?;
        let interface = nn_net::interfaces::list().into_iter().find(|interface| interface.name == name)?;
        let (address, _) = interface.address.filter(|_| port != 0)?;
        self.code = site.pairing().new_code().ok()?;
        let port = if port == 443 { String::new() } else { format!(":{port}") };
        Some(Invitation {
            address: format!("https://{address}{port}/remote.html?pair={}", self.code),
            fingerprint: site.fingerprint().unwrap_or_default(),
        })
    }

    pub fn code_was_used(&self) -> bool {
        self.servers.as_ref().is_some_and(|servers| servers.site.pairing().code_was_used(&self.code))
    }

    pub fn remove(&self, device: Option<&str>) {
        let Some(servers) = &self.servers else { return };
        match device {
            Some(id) => drop(servers.site.pairing().remove(id)),
            None => servers.site.pairing().remove_all(),
        }
    }
}
