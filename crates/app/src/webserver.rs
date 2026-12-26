//! The web server, as far as the menus on the TV have to do with it.

use crate::remote::{Copies, Fixed, Job, Places, Remote, TOKEN, config, start};
use nn_config::{Settings, table};
use nn_secrets::Secrets;
use nn_web::config::Config;
use nn_web::pairing::Device;
use nn_web::start::Servers;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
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
    /// How this box serves assistants, after that was changed.
    Serve(Option<ServerChange>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerChange {
    Enabled(bool),
    PublicUrl(String),
    NewToken,
    SignOut,
}

/// The server for assistants, as its page shows it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct BoxServer {
    pub enabled: bool,
    pub public_url: String,
    pub token: String,
    /// Where clients at home reach it; empty without a network.
    pub address: String,
    pub clients: Vec<String>,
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
    run: PathBuf,
    secrets: Arc<Mutex<Secrets>>,
    /// None while they start anew, or without any.
    servers: Option<Servers>,
    copies: Option<Copies>,
    code: String,
}

impl WebServer {
    pub fn new(fixed: Fixed, config: PathBuf, data: PathBuf, secrets: Arc<Mutex<Secrets>>) -> Self {
        let of_user = std::env::var_os("XDG_RUNTIME_DIR").filter(|_| !nn_hal::is_root());
        let run = of_user.map_or("/run".into(), PathBuf::from).join("neutrino");
        Self { fixed, config, data, run, secrets, servers: None, copies: None, code: String::new() }
    }

    fn places(&self) -> Places<'_> {
        Places { config: &self.config, data: &self.data, run: &self.run }
    }

    /// The TV works without it.
    pub fn start(&mut self, settings: &Settings, send: impl Fn(Job) -> bool + Send + Sync + 'static) {
        let remote = self.remote(settings, send);
        self.copies = Some(remote.copies());
        let places = self.places();
        let servers = config(&places).and_then(|config| start(remote, &config, &places));
        self.servers = servers.inspect_err(|e| eprintln!("[web] {e}")).ok();
    }

    /// The box as clients see it.
    pub fn remote(&self, settings: &Settings, send: impl Fn(Job) -> bool + Send + Sync + 'static) -> Remote {
        Remote::new(self.fixed.clone(), settings, self.secrets.clone(), send)
    }

    pub fn settings_changed(&self, settings: &Settings) {
        if let Some(copies) = &self.copies {
            copies.renew(settings);
        }
    }

    /// Changes how assistants are served and says how it is then.
    pub fn serve(&self, change: Option<ServerChange>, settings: &mut Settings) -> io::Result<BoxServer> {
        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        let mut token = secrets.get(TOKEN).unwrap_or_default();
        let site = self.servers.as_ref().map(|servers| &servers.site);
        let changes_settings = matches!(change, Some(ServerChange::Enabled(_) | ServerChange::PublicUrl(_)));
        // it is never open without one
        if change == Some(ServerChange::NewToken) || change == Some(ServerChange::Enabled(true)) && token.is_empty() {
            token = nn_web::random::hex::<16>()?;
            secrets.set(TOKEN, &token)?;
        }
        match change {
            Some(ServerChange::Enabled(enabled)) => settings.set(table::ASSISTANT_BOX_SERVER, enabled),
            Some(ServerChange::PublicUrl(url)) => settings.set(table::ASSISTANT_BOX_SERVER_URL, url),
            Some(ServerChange::SignOut) => {
                if let Some(site) = site {
                    site.clients().remove_all();
                }
            }
            Some(ServerChange::NewToken) | None => {}
        }
        if changes_settings {
            self.settings_changed(settings);
            settings.save()?;
        }
        let address = nn_net::interfaces::default_route().and_then(|(name, _)| {
            let list = nn_net::interfaces::list();
            Some(list.into_iter().find(|interface| interface.name == name)?.address?.0)
        });
        let address = address.zip(self.port()).map(|(address, port)| match port {
            80 => format!("http://{address}/mcp"),
            port => format!("http://{address}:{port}/mcp"),
        });
        let clients = site.map(|site| site.clients().list()).unwrap_or_default();
        Ok(BoxServer {
            enabled: settings.get(table::ASSISTANT_BOX_SERVER),
            public_url: settings.get(table::ASSISTANT_BOX_SERVER_URL),
            token,
            address: address.unwrap_or_default(),
            clients: clients.into_iter().map(|client| client.name).collect(),
        })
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
