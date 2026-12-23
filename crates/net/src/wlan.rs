//! Wireless networks by iwd, which keeps those it knows with their passphrases.

use crate::bus::{Bus, refusal};
use crate::shown;
use dbus::arg::AppendAll;
use dbus::{Message, Path};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SERVICE: &str = "net.connman.iwd";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const MANAGER: (&str, &str) = ("/net/connman/iwd", "net.connman.iwd.AgentManager");
const CANCELED: &str = "net.connman.iwd.Agent.Error.Canceled";
const AGENT: &str = "/org/tuxbox/neutrino/iwd_agent";
const STORE: &str = "/var/lib/iwd";
/// iwd gives up long before.
const CONNECTING: Duration = Duration::from_secs(90);
const SCANNING: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    path: String,
    /// Its settings, if iwd knows it.
    known: Option<String>,
    ssid: String,
    /// "open", "psk", "8021x" and others.
    kind: String,
    pub connected: bool,
    /// Per cent.
    pub strength: u8,
}

impl Network {
    pub fn name(&self) -> String {
        shown(&self.ssid)
    }

    pub fn is_known(&self) -> bool {
        self.known.is_some()
    }

    pub fn is_open(&self) -> bool {
        self.kind == "open"
    }

    pub fn is_supported(&self) -> bool {
        ["open", "psk"].contains(&self.kind.as_str())
    }

    /// iwd has to be told the passphrase first.
    pub fn needs_passphrase(&self) -> bool {
        self.kind == "psk" && !self.is_known()
    }

    /// Where iwd keeps its settings.
    fn profile(&self) -> PathBuf {
        let is_plain = self.ssid.bytes().all(|c| c.is_ascii_alphanumeric() || b" _-".contains(&c));
        let hex = || self.ssid.bytes().map(|byte| format!("{byte:02x}")).collect::<String>();
        let name = if is_plain { self.ssid.clone() } else { format!("={}", hex()) };
        PathBuf::from(STORE).join(format!("{name}.{}", self.kind))
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn fake(ssid: &str, kind: &str, known: bool, connected: bool) -> Self {
        let known = known.then(|| "/known".to_owned());
        Self { path: format!("/{kind}"), known, ssid: ssid.into(), kind: kind.into(), connected, strength: 50 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Failed,
    /// The network is of a kind that needs more than a passphrase.
    Unsupported,
    Unavailable,
}

pub fn is_passphrase(text: &str) -> bool {
    (8..=63).contains(&text.len())
}

/// In hundredths of dBm; -100 dBm is only noise, -50 dBm as good as it gets.
fn strength(signal: i16) -> u8 {
    (2 * (i32::from(signal) / 100 + 100)).clamp(0, 100) as u8
}

pub struct Wlan {
    bus: Bus,
    station: Path<'static>,
}

impl Wlan {
    /// None without iwd or without an adapter.
    pub fn new() -> Option<Self> {
        let mut bus = Bus::new(SERVICE)?;
        bus.refresh();
        let station = bus.with(STATION).next()?.clone();
        Some(Self { bus, station })
    }

    /// The name of its interface.
    pub fn interface(&self) -> String {
        self.bus.text(&self.station, "net.connman.iwd.Device", "Name")
    }

    /// Those around, the best first.
    pub fn networks(&mut self) -> Vec<Network> {
        self.bus.refresh();
        let ordered: Option<(Vec<(Path<'static>, i16)>,)> =
            self.bus.ask(&self.station, (STATION, "GetOrderedNetworks"));
        let network = |(path, signal): (Path<'static>, i16)| {
            let text = |name| self.bus.text(&path, NETWORK, name);
            Network {
                known: Some(text("KnownNetwork")).filter(|known| !known.is_empty()),
                ssid: text("Name"),
                kind: text("Type"),
                connected: self.bus.is(&path, NETWORK, "Connected"),
                strength: strength(signal),
                path: path.to_string(),
            }
        };
        let networks = ordered.into_iter().flat_map(|(list,)| list).map(network);
        networks.filter(|network| !network.ssid.is_empty()).collect()
    }

    /// Takes some seconds.
    pub fn scan(&mut self) {
        // one that runs already is as good
        let _ = self.bus.call_short(&self.station, (STATION, "Scan"), ());
        let begun = Instant::now();
        while begun.elapsed() < SCANNING {
            std::thread::sleep(Duration::from_millis(250));
            if !self.bus.refresh() || !self.bus.is(&self.station, STATION, "Scanning") {
                break;
            }
        }
    }

    pub fn connect(&self, network: &Network, passphrase: String) -> Result<(), Fault> {
        let path = Path::new(network.path.clone()).map_err(|_| Fault::Failed)?;
        self.connect_by(&path, (NETWORK, "Connect"), (), passphrase, Some(path.clone()))
    }

    /// Without a passphrase it is an open one.
    pub fn connect_hidden(&self, name: &str, passphrase: String) -> Result<(), Fault> {
        self.connect_by(&self.station, (STATION, "ConnectHiddenNetwork"), (name,), passphrase, None)
    }

    /// iwd asks for the passphrase while it connects.
    fn connect_by(
        &self,
        path: &Path,
        method: (&str, &str),
        args: impl AppendAll,
        passphrase: String,
        only: Option<Path<'static>>,
    ) -> Result<(), Fault> {
        let answer = move |message: &Message, member: &str| match member {
            "RequestPassphrase" => {
                let network: Option<Path> = message.get1();
                let is_it = network.is_some() && (only.is_none() || only == network);
                if is_it && !passphrase.is_empty() {
                    message.method_return().append1(passphrase.as_str())
                } else {
                    refusal(message, CANCELED)
                }
            }
            "Release" | "Cancel" => message.method_return(),
            // names and keys of large networks
            _ => refusal(message, CANCELED),
        };
        let (manager, agent) = (Path::from(MANAGER.0), Path::from(AGENT));
        let token = self.bus.serve(AGENT, answer).ok_or(Fault::Unavailable)?;
        let registered = self.bus.call_short(&manager, (MANAGER.1, "RegisterAgent"), (agent.clone(),));
        let result = match registered {
            Ok(()) => self.bus.call(path, method, args, CONNECTING).map_err(|e| match e.name() {
                Some("net.connman.iwd.NotSupported" | "net.connman.iwd.NotConfigured") => Fault::Unsupported,
                _ => Fault::Failed,
            }),
            Err(_) => Err(Fault::Unavailable),
        };
        let _ = self.bus.call_short(&manager, (MANAGER.1, "UnregisterAgent"), (agent,));
        self.bus.stop_serving(token);
        result
    }

    pub fn disconnect(&self) {
        let _ = self.bus.call_short(&self.station, (STATION, "Disconnect"), ());
    }

    pub fn forget(&self, network: &Network) {
        if let Some(known) = network.known.clone().and_then(|known| Path::new(known).ok()) {
            let _ = self.bus.call_short(&known, ("net.connman.iwd.KnownNetwork", "Forget"), ());
        }
    }

    /// The settings of the network it is connected to.
    pub fn profile(&mut self) -> Option<PathBuf> {
        self.networks().iter().find(|network| network.connected && network.is_known()).map(Network::profile)
    }

    /// iwd takes new addresses when it connects.
    pub fn connect_again(&mut self) -> Result<(), Fault> {
        let networks = self.networks();
        let network = networks.iter().find(|network| network.connected).ok_or(Fault::Failed)?;
        self.disconnect();
        self.connect(network, String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_strengths() {
        assert_eq!([-10000, -7500, -4000, 0].map(strength), [0, 50, 100, 100]);
        assert_eq!(Network::fake("my net-1", "psk", true, true).profile(), PathBuf::from("/var/lib/iwd/my net-1.psk"));
        assert_eq!(Network::fake("ä.", "open", true, true).profile(), PathBuf::from("/var/lib/iwd/=c3a42e.open"));
        assert_eq!(Network::fake("a\nb", "open", false, false).name(), "a?b");
        assert!(Network::fake("a", "psk", false, false).needs_passphrase());
        assert!(!Network::fake("a", "8021x", false, false).is_supported());
        assert!(is_passphrase("12345678") && !is_passphrase("1234567") && !is_passphrase(&"x".repeat(64)));
    }
}
