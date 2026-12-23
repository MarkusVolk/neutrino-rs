//! The pages of the network: interfaces with their addresses, WLAN and Bluetooth.

use super::busy::With;
use super::over::Then;
use super::quick::Order;
use super::setup::{Does, Form, Line, Takes, Words};
use super::volumes::VolumeOrder;
use super::web::WebOrder;
use super::{Content, Effect, Keeps, State};
use crate::network::{Answer, BluetoothJob, Bluetooths, Hidden, Job, Known, News, Seen, WlanJob};
use nn_net::bluetooth::{self, Device, Kind};
use nn_net::interfaces::{Link, broadcast, is_host_name};
use nn_net::setup::{Fixed, Setup, is_mask};
use nn_net::wlan::{self, Network, is_passphrase};
use nn_ui::{Colour, Fact, MenuItem, Shortcut};
use std::net::Ipv4Addr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Addresses,
    Wlan,
    Bluetooth,
    Web,
    Devices,
    Volumes,
    Volume,
}

impl From<Page> for Form {
    fn from(page: Page) -> Self {
        Self::Net(page)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// The interface whose addresses are on the page.
    Interface,
    Dhcp,
    Port,
    Https,
    HttpsPort,
    Authenticate,
    VolumeKind,
    VolumeAtStart,
}

impl From<Place> for super::setup::Place {
    fn from(place: Place) -> Self {
        Self::Net(place)
    }
}

/// What is asked for on these pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NetOrder {
    Addresses,
    Show,
    Check,
    Wlan,
    ScanWlan,
    Hidden,
    /// A network or a device was chosen.
    Network(Box<Network>),
    Join(Box<Network>),
    Leave,
    /// The second is true once the viewer was asked.
    Forget(Box<Network>, bool),
    Bluetooth,
    ScanBluetooth,
    Switch(bool),
    Device(Box<Device>),
    Do(BluetoothJob),
    Remove(Box<Device>, bool),
    Answer(Answer),
    Web(WebOrder),
    Volume(VolumeOrder),
}

/// The texts of an address page, by their place.
pub(super) const TEXTS: [(&str, &str); 4] = [
    ("networkmenu.ipaddress", "menu.hint_net_ipaddress"),
    ("networkmenu.netmask", "menu.hint_net_netmask"),
    ("networkmenu.gateway", "menu.hint_net_gateway"),
    ("networkmenu.nameserver", "menu.hint_net_nameserver"),
];

/// What was set for an interface and is not yet taken up.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    dhcp: bool,
    texts: [String; 4],
}

impl Edit {
    /// With DHCP the addresses are those it has now.
    fn new(known: &Known, seen: &Seen) -> Self {
        let text = |address: Option<Ipv4Addr>| address.map(|address| address.to_string()).unwrap_or_default();
        let is_default = seen.default.as_ref() == Some(&known.interface.name);
        let now = |address: Option<Ipv4Addr>| address.filter(|_| is_default);
        let texts = match (known.setup, known.interface.address) {
            (Some(f), _) => [Some(f.address), Some(f.mask), f.gateway, f.name_server],
            (None, Some((address, mask))) => [Some(address), Some(mask), now(seen.gateway), now(seen.name_server)],
            (None, None) => [None; 4],
        };
        Self { dhcp: known.setup.is_none(), texts: texts.map(text) }
    }

    /// Or the text of what is missing or wrong.
    fn setup(&self) -> Result<Setup, &'static str> {
        if self.dhcp {
            return Ok(None);
        }
        let address = |at: usize| self.texts[at].trim().parse::<Ipv4Addr>().map_err(|_| TEXTS[at].0);
        let or_none = |at: usize| if self.texts[at].trim().is_empty() { Ok(None) } else { address(at).map(Some) };
        let mask = address(1).and_then(|mask| if is_mask(mask) { Ok(mask) } else { Err(TEXTS[1].0) })?;
        Ok(Some(Fixed { address: address(0)?, mask, gateway: or_none(2)?, name_server: or_none(3)? }))
    }

    fn is_other(&self, than: &Self) -> bool {
        self.dhcp != than.dhcp || (!self.dhcp && self.texts != than.texts)
    }
}

/// What a look at the network is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Page,
    Word,
}

#[derive(Default)]
pub(super) struct Net {
    seen: Option<Seen>,
    /// One for each interface.
    edits: Vec<Edit>,
    host: String,
    chosen: usize,
    networks: Vec<Network>,
    bluetooth: Option<Bluetooths>,
    /// How many layers there were then.
    wanted: Option<(For, usize)>,
}

impl Net {
    fn see(&mut self, seen: Seen) {
        // the page stays at its interface, and what was set there is kept
        let name = self.known().map(|known| known.interface.name.clone()).or(seen.default.clone());
        let is_edited = self.is_edited() && self.edits.len() == seen.interfaces.len();
        self.chosen =
            seen.interfaces.iter().position(|known| Some(&known.interface.name) == name.as_ref()).unwrap_or(0);
        if !is_edited {
            self.edits = seen.interfaces.iter().map(|known| Edit::new(known, &seen)).collect();
            self.host.clone_from(&seen.host);
        }
        self.seen = Some(seen);
    }

    fn known(&self) -> Option<&Known> {
        self.seen.as_ref()?.interfaces.get(self.chosen)
    }

    /// Those that are set to something else.
    fn edited(&self) -> impl Iterator<Item = (&Known, &Edit)> {
        let seen =
            self.seen.iter().flat_map(|seen| seen.interfaces.iter().map(move |known| (known, Edit::new(known, seen))));
        seen.zip(&self.edits).filter(|((_, now), edit)| edit.is_other(now)).map(|((known, _), edit)| (known, edit))
    }

    fn is_edited(&self) -> bool {
        self.edited().next().is_some() || self.seen.as_ref().is_some_and(|seen| seen.host != self.host)
    }
}

impl State {
    /// With a window that says what is done.
    pub(super) fn net_busy(&mut self, text: &str, job: Job) -> Vec<Effect> {
        let fact = Fact::Text(self.text(text).to_owned());
        let mut effects = self.show_busy(With::Network, "mainsettings.network", vec![fact]);
        effects.push(Effect::Network(job));
        effects
    }

    pub(super) fn net_order(&mut self, order: NetOrder) -> Vec<Effect> {
        // the menu it was chosen in is done with
        let mut effects = match self.layers.last().map(|layer| &layer.content) {
            Some(Content::Choice { .. }) => self.pop(),
            _ => Vec::new(),
        };
        effects.extend(match order {
            NetOrder::Addresses | NetOrder::Show => {
                let what = if order == NetOrder::Show { For::Word } else { For::Page };
                self.net.wanted = Some((what, self.layers.len()));
                // it opens at the interface that is in use, not at the one of the last time
                self.net.seen = None;
                vec![Effect::Network(Job::Look)]
            }
            NetOrder::Check => self.net_busy("networkmenu.test", Job::Check),
            NetOrder::Wlan => {
                self.net.networks.clear();
                let mut effects = self.show_form(Page::Wlan);
                effects.extend(self.net_busy("networkmenu.ssid_scan_wait", Job::Wlan(WlanJob::Scan)));
                effects
            }
            NetOrder::ScanWlan => self.net_busy("networkmenu.ssid_scan_wait", Job::Wlan(WlanJob::Scan)),
            NetOrder::Hidden => self.write(Words::HiddenName),
            NetOrder::Network(network) => self.choose_network(network),
            NetOrder::Join(network) => self.join(network),
            NetOrder::Leave => vec![Effect::Network(Job::Wlan(WlanJob::Disconnect))],
            NetOrder::Forget(network, false) => {
                let text = format!("{}\n{}", network.name(), self.text("networkmenu.wlan_forget_ask"));
                self.ask(&text, false, Order::Net(NetOrder::Forget(network, true)))
            }
            NetOrder::Forget(network, true) => vec![Effect::Network(Job::Wlan(WlanJob::Forget(network)))],
            NetOrder::Bluetooth => {
                self.net.bluetooth = None;
                let mut effects = self.show_form(Page::Bluetooth);
                effects.extend(self.net_busy("bluetooth.scan_wait", Job::Bluetooth(BluetoothJob::Scan)));
                effects
            }
            NetOrder::ScanBluetooth => self.net_busy("bluetooth.scan_wait", Job::Bluetooth(BluetoothJob::Scan)),
            NetOrder::Switch(true) => self.net_busy("bluetooth.scan_wait", Job::Bluetooth(BluetoothJob::Switch(true))),
            NetOrder::Switch(false) => vec![Effect::Network(Job::Bluetooth(BluetoothJob::Switch(false)))],
            NetOrder::Device(device) => self.choose_device(device),
            NetOrder::Do(job) => match &job {
                BluetoothJob::Pair(_) => self.net_busy("bluetooth.pairing", Job::Bluetooth(job)),
                BluetoothJob::Connect(_) => self.net_busy("bluetooth.connecting", Job::Bluetooth(job)),
                _ => vec![Effect::Network(Job::Bluetooth(job))],
            },
            NetOrder::Remove(device, false) => {
                let text = format!("{}\n{}", device.name, self.text("bluetooth.remove_ask"));
                self.ask(&text, false, Order::Net(NetOrder::Remove(device, true)))
            }
            NetOrder::Remove(device, true) => vec![Effect::Network(Job::Bluetooth(BluetoothJob::Remove(device)))],
            NetOrder::Volume(order) => self.volume_order(order),
            NetOrder::Web(order) => self.web_order(order),
            NetOrder::Answer(answer) => vec![Effect::PairingAnswer(answer)],
        });
        effects
    }

    // --- what is found out ---

    pub fn network_news(&mut self, news: News) -> Vec<Effect> {
        let mut effects = Vec::new();
        match news {
            News::Seen(seen) => {
                self.net.see(*seen);
                // the viewer has gone elsewhere meanwhile
                let wanted = self.net.wanted.take().filter(|(_, layers)| *layers == self.layers.len());
                match wanted {
                    Some((For::Page, _)) if self.net.known().is_none() => {
                        effects.extend(self.tell_of("networkmenu.no_interface"));
                    }
                    Some((For::Page, _)) => effects.extend(self.show_form(Page::Addresses)),
                    Some((For::Word, _)) => {
                        let text = self.network_words();
                        effects.extend(self.tell(&text));
                    }
                    None => effects.extend(self.renew_net()),
                }
            }
            News::Applied(done) => {
                effects.extend(self.close_busy(With::Network));
                self.net.edits.clear();
                if !done {
                    effects.extend(self.tell_of("networkmenu.error_not_written"));
                }
            }
            News::Checked(answers) => {
                let is_open = self.is_busy_with_network();
                effects.extend(self.close_busy(With::Network));
                let line = |(what, host, answers): &(&str, String, bool)| {
                    let key = if *answers { "ping.ok" } else { "ping.unreachable" };
                    let host = if host.is_empty() { "-" } else { host };
                    format!("{}: {host} {}", self.text(what), self.text(key))
                };
                let text = answers.iter().map(line).collect::<Vec<_>>().join("\n");
                if is_open {
                    effects.extend(self.tell(&text));
                }
            }
            News::Wlan(networks, done) => {
                effects.extend(self.close_busy(With::Network));
                let is_there = networks.is_some();
                self.net.networks = networks.unwrap_or_default();
                effects.extend(self.renew_net());
                let fault = done.err().map(|fault| match fault {
                    _ if !is_there => "networkmenu.no_interface",
                    wlan::Fault::Unsupported => "networkmenu.wlan_unsupported",
                    wlan::Fault::Failed | wlan::Fault::Unavailable => "networkmenu.wlan_failed",
                });
                effects.extend(fault.map(|fault| self.tell_of(fault)).unwrap_or_default());
            }
            News::Bluetooth(found, done) => {
                effects.extend(self.close_busy(With::Network));
                self.net.bluetooth = found;
                effects.extend(self.renew_net());
                let fault = done.err().map(|fault| match fault {
                    bluetooth::Fault::Failed => "bluetooth.failed",
                    bluetooth::Fault::WrongCode => "bluetooth.auth_failed",
                    bluetooth::Fault::NoUse => "bluetooth.no_profile",
                    bluetooth::Fault::Gone => "bluetooth.gone",
                    bluetooth::Fault::Unavailable => "bluetooth.unavailable",
                });
                effects.extend(fault.map(|fault| self.tell_of(fault)).unwrap_or_default());
            }
            News::Mounts(mounts) => effects.extend(self.volumes_seen(mounts)),
            News::Mounted(done) => {
                effects.extend(self.close_busy(With::Network));
                effects.extend(self.volume_done(done));
            }
            News::Mac(mac) => {
                effects.extend(self.close_busy(With::Network));
                effects.extend(self.take_mac(mac));
            }
            News::Hosts(hosts) => {
                let is_open = self.is_busy_with_network();
                effects.extend(self.close_busy(With::Network));
                effects.extend(self.hosts_found(hosts, is_open));
            }
            News::Code(code) => {
                let text = self.text("bluetooth.type_code").to_owned();
                effects.extend(self.say_busy(With::Network, vec![Fact::Text(text), Fact::Heading(code, Vec::new())]));
            }
            News::Confirm(code) => {
                let text = format!("{}\n{code}", self.text("bluetooth.confirm_code"));
                let say = |same| Order::Net(NetOrder::Answer(Answer::Same(same)));
                effects.extend(self.ask_only_viewer(&text, Then { yes: say(true), no: Some(say(false)), late: None }));
            }
            News::Pin => effects.extend(self.write(Words::Pin)),
        }
        effects
    }

    fn is_busy_with_network(&self) -> bool {
        self.layers.iter().any(|layer| matches!(layer.content, Content::Busy(With::Network, _)))
    }

    /// With other lines if there are others.
    pub(super) fn renew_net(&mut self) -> Vec<Effect> {
        if !self.layers.iter().any(|layer| matches!(layer.content, Content::Form { form: Form::Net(_), .. })) {
            return Vec::new();
        }
        self.renew_forms(true);
        self.refresh()
    }

    fn network_words(&self) -> String {
        let Some(seen) = &self.net.seen else { return String::new() };
        let mut lines = vec![format!("{}: {}", self.text("networkmenu.hostname"), seen.host)];
        let named = |key: &str, value: String| format!("{}: {value}", self.text(key));
        for known in &seen.interfaces {
            lines.push(String::new());
            let state = self.address_words(known);
            lines.push(format!("{}: {state}", known.interface.name));
            if let Some((address, mask)) = known.interface.address {
                lines.push(named("networkmenu.netmask", mask.to_string()));
                lines.push(named("networkmenu.broadcast", broadcast(address, mask).to_string()));
                let dhcp = if known.setup.is_none() { "options.on" } else { "options.off" };
                lines.push(named("networkmenu.dhcp", self.text(dhcp).to_owned()));
            }
        }
        lines.push(String::new());
        let text = |address: Option<Ipv4Addr>| address.map_or_else(|| "-".to_owned(), |address| address.to_string());
        lines.push(named("networkmenu.gateway", text(seen.gateway)));
        lines.push(named("networkmenu.nameserver", text(seen.name_server)));
        lines.join("\n")
    }

    /// Its address, or why it has none.
    fn address_words(&self, known: &Known) -> String {
        match (known.interface.address, known.interface.link) {
            (Some((address, _)), _) => address.to_string(),
            (None, Link::Up) => self.text("networkmenu.state_no_address").to_owned(),
            (None, Link::NoCable) => self.text("networkmenu.state_no_cable").to_owned(),
            (None, Link::NotConnected) => self.text("networkmenu.state_not_connected").to_owned(),
        }
    }

    // --- the pages ---

    pub(super) fn net_title(&self, page: Page) -> String {
        let key = match page {
            Page::Addresses => "network.addresses",
            Page::Wlan => "networkmenu.wlan",
            Page::Bluetooth => "networkmenu.bluetooth",
            Page::Web => "networkmenu.httpd",
            Page::Volumes => "networkmenu.mount",
            Page::Volume => "nfs.mount",
            Page::Devices => "networkmenu.httpd_devices",
        };
        self.text(key).to_owned()
    }

    pub(super) fn net_lines(&self, page: Page) -> Vec<Line> {
        match page {
            Page::Addresses => self.address_lines(),
            Page::Wlan => self.wlan_lines(),
            Page::Bluetooth => self.bluetooth_lines(),
            Page::Web => self.web_lines(),
            Page::Volumes => self.volumes_lines(),
            Page::Volume => self.volume_lines(),
            Page::Devices => self.device_lines(),
        }
    }

    pub(super) fn net_number(&self, place: Place) -> i64 {
        match place {
            Place::Interface => self.net.chosen as i64,
            Place::Dhcp => self.net.edits.get(self.net.chosen).map_or(1, |edit| i64::from(edit.dhcp)),
            Place::VolumeKind | Place::VolumeAtStart => self.volume_number(place),
            place => self.web_number(place),
        }
    }

    pub(super) fn set_net_number(&mut self, place: Place, number: i64) {
        match place {
            Place::Interface => self.net.chosen = number as usize,
            Place::Dhcp => {
                if let Some(edit) = self.net.edits.get_mut(self.net.chosen) {
                    edit.dhcp = number != 0;
                }
            }
            Place::VolumeKind | Place::VolumeAtStart => self.set_volume_number(place, number),
            place => self.set_web_number(place, number),
        }
    }

    fn address_lines(&self) -> Vec<Line> {
        let (Some(seen), Some(known), Some(edit)) =
            (&self.net.seen, self.net.known(), self.net.edits.get(self.net.chosen))
        else {
            return Vec::new();
        };
        let word = |known: &Known| format!("{} ({})", known.interface.name, self.address_words(known));
        let names = seen.interfaces.iter().enumerate().map(|(at, known)| (at as i64, word(known))).collect();
        let can = known.can_write;
        let mut interface = self.value_line(
            self.named("networkmenu.select_if", "menu.hint_net_if"),
            Place::Interface,
            Takes::One(names),
        );
        interface.0.disabled = seen.interfaces.len() < 2;
        let mac = MenuItem { value: known.interface.mac.clone(), disabled: true, ..MenuItem::entry("MAC") };
        let mut dhcp =
            self.value_line(self.named("networkmenu.dhcp", "menu.hint_net_dhcp"), Place::Dhcp, self.on_off());
        dhcp.0.disabled = !can;
        let host = MenuItem { disabled: !can, ..self.named("networkmenu.hostname", "menu.hint_net_hostname") };
        let mut lines = vec![interface, (mac, Does::Nothing)];
        if !can {
            let heading = self.text("networkmenu.managed_by_system").to_owned();
            lines.push((MenuItem { name: heading, ..MenuItem::separator() }, Does::Nothing));
        } else {
            lines.push((MenuItem::separator(), Does::Nothing));
        }
        lines.extend([self.words_line(host, Words::Host), dhcp]);
        lines.push((MenuItem::separator(), Does::Nothing));
        for (at, (name, hint)) in TEXTS.into_iter().enumerate() {
            let item = MenuItem { disabled: !can || edit.dhcp, ..self.named(name, hint) };
            lines.push(self.words_line(item, Words::Address(at)));
            if at == 1 {
                let value = match (edit.texts[0].parse(), edit.texts[1].parse()) {
                    (Ok(address), Ok(mask)) => broadcast(address, mask).to_string(),
                    _ => String::new(),
                };
                let item = MenuItem { value, disabled: true, ..MenuItem::entry(self.text("networkmenu.broadcast")) };
                lines.push((item, Does::Nothing));
            }
        }
        lines
    }

    pub(super) fn order_line(&self, name: &str, hint: &str, colour: Colour, order: NetOrder) -> Line {
        let item = MenuItem { key: Some(Shortcut::Colour(colour)), ..self.named(name, hint) };
        (item, Does::Do(Order::Net(order)))
    }

    fn wlan_lines(&self) -> Vec<Line> {
        let mut lines = vec![
            self.order_line("networkmenu.ssid_scan", "menu.hint_net_ssid_scan", Colour::Red, NetOrder::ScanWlan),
            self.order_line("networkmenu.wlan_hidden", "network.hidden_hint", Colour::Blue, NetOrder::Hidden),
            (MenuItem::separator(), Does::Nothing),
        ];
        for network in &self.net.networks {
            let mut value = format!("{} %", network.strength);
            let words = [
                (network.connected, "networkmenu.wlan_connected"),
                (!network.connected && network.is_known(), "networkmenu.wlan_known"),
                (network.is_open(), "network.open"),
            ];
            for (_, key) in words.into_iter().filter(|(is_so, _)| *is_so) {
                value = format!("{value}, {}", self.text(key));
            }
            let item = MenuItem { value, ..MenuItem::entry(network.name()) };
            lines.push((item, Does::Do(Order::Net(NetOrder::Network(Box::new(network.clone()))))));
        }
        if self.net.networks.is_empty() {
            let item = MenuItem { disabled: true, ..MenuItem::entry(self.text("networkmenu.ssid_scan_error")) };
            lines.push((item, Does::Nothing));
        }
        lines
    }

    fn bluetooth_lines(&self) -> Vec<Line> {
        let (is_on, devices) = self.net.bluetooth.as_ref().map_or((false, &[][..]), |b| (b.is_on, &b.devices));
        let mut power =
            self.order_line("bluetooth.power", "menu.hint_bluetooth_power", Colour::Green, NetOrder::Switch(!is_on));
        power.0.value = self.text(if is_on { "options.on" } else { "options.off" }).to_owned();
        power.0.disabled = self.net.bluetooth.is_none();
        let mut scan =
            self.order_line("bluetooth.scan", "menu.hint_bluetooth_scan", Colour::Red, NetOrder::ScanBluetooth);
        scan.0.disabled = !is_on;
        let mut lines = vec![power, scan, (MenuItem::separator(), Does::Nothing)];
        for device in devices {
            let kind = match device.kind {
                Kind::Audio => Some("bluetooth.kind_audio"),
                Kind::Keyboard => Some("bluetooth.kind_keyboard"),
                Kind::Mouse => Some("bluetooth.kind_mouse"),
                Kind::Gamepad => Some("bluetooth.kind_gamepad"),
                Kind::Input => Some("bluetooth.kind_input"),
                Kind::Other => None,
            };
            let state = match (device.connected, device.paired) {
                (true, _) => Some("bluetooth.connected"),
                (false, true) => Some("bluetooth.paired"),
                _ => None,
            };
            let words: Vec<_> = kind.into_iter().chain(state).map(|key| self.text(key)).collect();
            let item = MenuItem { value: words.join(", "), ..MenuItem::entry(device.name.as_str()) };
            lines.push((item, Does::Do(Order::Net(NetOrder::Device(Box::new(device.clone()))))));
        }
        if is_on && devices.is_empty() {
            let item = MenuItem { disabled: true, ..MenuItem::entry(self.text("bluetooth.none_found")) };
            lines.push((item, Does::Nothing));
        }
        lines
    }

    // --- one network, one device ---

    /// What can be done with it, or at once what there is to do with a new one.
    fn choose_network(&mut self, network: Box<Network>) -> Vec<Effect> {
        if !network.is_known() && !network.connected {
            return self.join(network);
        }
        let entry = |key: &str, order| (MenuItem::entry(self.text(key)), Some(Order::Net(order)));
        let first = if network.connected {
            entry("networkmenu.wlan_disconnect", NetOrder::Leave)
        } else {
            entry("network.connect", NetOrder::Join(network.clone()))
        };
        let name = network.name();
        let mut entries = vec![first];
        if network.is_known() {
            entries.push(entry("networkmenu.wlan_forget", NetOrder::Forget(network, false)));
        }
        self.show_choice(&name, entries, 0)
    }

    fn join(&mut self, network: Box<Network>) -> Vec<Effect> {
        if !network.is_supported() {
            return self.tell_of("networkmenu.wlan_unsupported");
        }
        if network.needs_passphrase() {
            return self.write(Words::Passphrase(network));
        }
        let job = WlanJob::Connect(network, Hidden(String::new()));
        self.net_busy("networkmenu.wlan_connecting", Job::Wlan(job))
    }

    fn choose_device(&mut self, device: Box<Device>) -> Vec<Effect> {
        if !device.paired {
            return self.net_order(NetOrder::Do(BluetoothJob::Pair(device)));
        }
        let entry = |key: &str, order| (MenuItem::entry(self.text(key)), Some(Order::Net(order)));
        let first = if device.connected {
            entry("networkmenu.wlan_disconnect", NetOrder::Do(BluetoothJob::Disconnect(device.clone())))
        } else {
            entry("network.connect", NetOrder::Do(BluetoothJob::Connect(device.clone())))
        };
        let name = device.name.clone();
        let entries = vec![first, entry("bluetooth.remove", NetOrder::Remove(device, false))];
        self.show_choice(&name, entries, 0)
    }

    // --- what is typed ---

    pub(super) fn net_words(&self, words: &Words) -> String {
        match words {
            Words::Address(at) => self.net.edits.get(self.net.chosen).map(|edit| edit.texts[*at].clone()),
            Words::Host => Some(self.net.host.clone()),
            Words::Pin => Some("0000".into()),
            Words::Web(text) => Some(self.web_text(*text)),
            Words::Volume(text) => Some(self.volume_text(*text)),
            _ => None,
        }
        .unwrap_or_default()
    }

    pub(super) fn take_net_words(&mut self, words: Words, text: String) -> Vec<Effect> {
        match words {
            Words::Address(at) => {
                if let Some(edit) = self.net.edits.get_mut(self.net.chosen) {
                    text.trim().clone_into(&mut edit.texts[at]);
                }
            }
            Words::Volume(of) => self.set_volume_text(of, &text),
            Words::Web(of) => self.set_web_text(of, &text),
            Words::Host => text.trim().clone_into(&mut self.net.host),
            Words::Pin => {
                let pin = Some(text.trim().to_owned()).filter(|pin| !pin.is_empty());
                return vec![Effect::PairingAnswer(Answer::Pin(pin))];
            }
            Words::HiddenName if text.is_empty() => {}
            Words::HiddenName => return self.write(Words::HiddenPassphrase(text)),
            // an open one has none
            Words::HiddenPassphrase(_) | Words::Passphrase(_)
                if !is_passphrase(&text) && !(text.is_empty() && matches!(words, Words::HiddenPassphrase(_))) =>
            {
                return self.tell_of("networkmenu.wlan_passphrase_invalid");
            }
            Words::HiddenPassphrase(name) => {
                let job = WlanJob::ConnectHidden(name, Hidden(text));
                return self.net_busy("networkmenu.wlan_connecting", Job::Wlan(job));
            }
            Words::Passphrase(network) => {
                let job = WlanJob::Connect(network, Hidden(text));
                return self.net_busy("networkmenu.wlan_connecting", Job::Wlan(job));
            }
            Words::KeyTitle(_)
            | Words::Source(..)
            | Words::Secret(..)
            | Words::ThemeName
            | Words::Playlist
            | Words::Reminder
            | Words::Film(_)
            | Words::Box(_)
            | Words::Assistant(_)
            | Words::Find
            | Words::DriveLabel
            | Words::SaveAs(..) => {
                return Vec::new();
            }
        }
        self.renew_forms(false);
        vec![Effect::Draw]
    }

    // --- leaving the addresses ---

    /// The page on top may have something to ask first.
    pub(super) fn leave_form(&mut self) -> Option<Vec<Effect>> {
        self.leave_addresses().or_else(|| self.leave_web()).or_else(|| self.leave_timer())
    }

    /// Asks whether to take up what was set; None if there is nothing to ask.
    fn leave_addresses(&mut self) -> Option<Vec<Effect>> {
        let on_top = self.layers.last().map(|layer| &layer.content);
        if !matches!(on_top, Some(Content::Form { form: Form::Net(Page::Addresses), .. })) || !self.net.is_edited() {
            return None;
        }
        Some(self.ask_to_keep("networkmenu.apply_settings_now", Keeps::Addresses))
    }

    /// The answer to that. What is wrong leads back to the page.
    pub(super) fn end_addresses(&mut self, keep: bool) -> Vec<Effect> {
        if !keep {
            self.net.edits.clear();
            return self.pop();
        }
        if !is_host_name(&self.net.host) {
            return self.tell_of("networkmenu.error_hostname");
        }
        let setups = self.net.edited().map(|(known, edit)| Ok((known.interface.name.clone(), edit.setup()?)));
        let setups: Vec<_> = match setups.collect::<Result<_, &str>>() {
            Ok(setups) => setups,
            Err(what) => {
                let text = format!("{}: {}", self.text("network.wrong_address"), self.text(what));
                return self.tell(&text);
            }
        };
        let host = Some(self.net.host.clone()).filter(|host| self.net.seen.as_ref().is_some_and(|s| s.host != *host));
        let mut effects = self.pop();
        effects.extend(self.net_busy("networkmenu.apply_settings", Job::Apply { setups, host }));
        effects
    }
}
