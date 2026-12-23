//! Loudspeakers, headphones, keyboards, mice and gamepads by BlueZ. The agent is only there while a device is paired
//! and answers only about that one, and the box is never made visible, so nothing pairs with it from outside.

use crate::bus::{Bus, refusal};
use crate::shown;
use dbus::{Error, Message, Path};
use std::rc::Rc;
use std::time::{Duration, Instant};

const SERVICE: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const MANAGER: (&str, &str) = ("/org/bluez", "org.bluez.AgentManager1");
const REJECTED: &str = "org.bluez.Error.Rejected";
const CANCELED: &str = "org.bluez.Error.Canceled";
const AGENT: &str = "/org/tuxbox/neutrino/bluez_agent";
/// BlueZ gives up before.
const PAIRING: Duration = Duration::from_secs(90);
const CONNECTING: Duration = Duration::from_secs(45);
const SCANNING: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Audio,
    Keyboard,
    Mouse,
    Gamepad,
    Input,
    Other,
}

impl Kind {
    fn of(icon: &str) -> Self {
        match icon {
            "input-keyboard" => Self::Keyboard,
            "input-mouse" | "input-tablet" => Self::Mouse,
            "input-gaming" => Self::Gamepad,
            _ if icon.starts_with("audio-") => Self::Audio,
            _ if icon.starts_with("input-") => Self::Input,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub paired: bool,
    pub connected: bool,
    /// In dBm, while it is seen.
    pub signal: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No answer, or it refused.
    Failed,
    WrongCode,
    /// Nothing here can use it.
    NoUse,
    Gone,
    Unavailable,
}

/// The viewer, while a device is paired.
pub trait Viewer {
    /// To be typed on the device.
    fn show(&self, code: &str);
    /// Whether the device shows the same.
    fn confirm(&self, code: &str) -> bool;
    fn pin(&self) -> Option<String>;
}

pub struct Bluetooth {
    bus: Bus,
    adapter: Path<'static>,
}

fn fault_of(error: &Error) -> Fault {
    match error.name().unwrap_or_default() {
        "org.freedesktop.DBus.Error.UnknownObject" | "org.freedesktop.DBus.Error.UnknownMethod" => Fault::Gone,
        "org.bluez.Error.NotAvailable" | "org.bluez.Error.NotSupported" => Fault::NoUse,
        name if name.starts_with("org.bluez.Error.Authentication") => Fault::WrongCode,
        _ => Fault::Failed,
    }
}

impl Bluetooth {
    /// None without BlueZ or without an adapter.
    pub fn new() -> Option<Self> {
        let mut bus = Bus::new(SERVICE)?;
        bus.refresh();
        let adapter = bus.with(ADAPTER).min()?.clone();
        Some(Self { bus, adapter })
    }

    pub fn is_on(&mut self) -> bool {
        self.bus.refresh() && self.bus.is(&self.adapter, ADAPTER, "Powered")
    }

    pub fn switch(&mut self, on: bool) -> bool {
        if self.bus.set(&self.adapter, ADAPTER, "Powered", on).is_err() {
            return false;
        }
        // the adapter needs a moment
        (0..20).any(|_| {
            let is_so = self.is_on() == on;
            if !is_so {
                std::thread::sleep(Duration::from_millis(100));
            }
            is_so
        })
    }

    pub fn scan(&mut self) {
        let begun = self.bus.call_short(&self.adapter, (ADAPTER, "StartDiscovery"), ());
        if begun.is_ok() || begun.is_err_and(|e| e.name() == Some("org.bluez.Error.InProgress")) {
            std::thread::sleep(SCANNING);
            let _ = self.bus.call_short(&self.adapter, (ADAPTER, "StopDiscovery"), ());
        }
    }

    /// The paired ones, then the others, the nearest first.
    pub fn devices(&mut self) -> Vec<Device> {
        self.bus.refresh();
        let device = |path: &Path<'static>| {
            let text = |name| self.bus.text(path, DEVICE, name);
            let icon = text("Icon");
            let (kind, paired) = (Kind::of(&icon), self.bus.is(path, DEVICE, "Paired"));
            let mut name = text("Name");
            // neither beacons nor telephones; whoever does not say what it is may be of use
            if !paired && (name.is_empty() || (kind == Kind::Other && !icon.is_empty())) {
                return None;
            }
            if name.is_empty() {
                name = text("Address");
            }
            Some(Device {
                path: path.to_string(),
                name: shown(&name),
                kind,
                paired,
                connected: self.bus.is(path, DEVICE, "Connected"),
                signal: self.bus.number(path, DEVICE, "RSSI"),
            })
        };
        let mut devices: Vec<Device> = self.bus.with(DEVICE).filter_map(device).collect();
        devices.sort_by(|a, b| {
            let order = |d: &Device| (!d.paired, d.signal.map_or(i64::MAX, |signal| -signal));
            order(a).cmp(&order(b)).then_with(|| a.name.cmp(&b.name))
        });
        devices
    }

    fn find(&mut self, device: &Device) -> Result<Path<'static>, Fault> {
        let path = Path::new(device.path.clone()).map_err(|_| Fault::Gone)?;
        self.bus.refresh();
        let is_there = self.bus.with(DEVICE).any(|there| *there == path);
        if is_there { Ok(path) } else { Err(Fault::Gone) }
    }

    pub fn connect(&mut self, device: &Device) -> Result<(), Fault> {
        let path = self.find(device)?;
        let result = self.bus.call(&path, (DEVICE, "Connect"), (), CONNECTING);
        let fault = match result {
            Err(e) if e.name() != Some("org.bluez.Error.AlreadyConnected") => fault_of(&e),
            _ => return Ok(()),
        };
        // keyboards and gamepads connect by themselves, which gets in the way of ours
        let begun = Instant::now();
        while fault == Fault::Failed && begun.elapsed() < Duration::from_secs(5) {
            self.bus.refresh();
            if self.bus.is(&path, DEVICE, "Connected") {
                return Ok(());
            }
            self.bus.wait(Duration::from_millis(500));
        }
        Err(fault)
    }

    pub fn pair(&mut self, device: &Device, viewer: Rc<dyn Viewer>) -> Result<(), Fault> {
        // BlueZ soon forgets what is not paired
        let path = match self.find(device) {
            Err(Fault::Gone) => {
                self.scan();
                self.find(device)?
            }
            found => found?,
        };
        let (manager, agent, only) = (Path::from(MANAGER.0), Path::from(AGENT), path.clone());
        let answer = move |message: &Message, member: &str| reply(message, member, &only, &*viewer);
        let token = self.bus.serve(AGENT, answer).ok_or(Fault::Unavailable)?;
        let registered =
            self.bus.call_short(&manager, (MANAGER.1, "RegisterAgent"), (agent.clone(), "KeyboardDisplay"));
        // the agent stays until it is connected, as BlueZ may ask whether a new device may do that
        let result = match registered {
            Ok(()) => self.pair_and_connect(device, &path),
            Err(_) => Err(Fault::Unavailable),
        };
        let _ = self.bus.call_short(&manager, (MANAGER.1, "UnregisterAgent"), (agent,));
        self.bus.stop_serving(token);
        result
    }

    fn pair_and_connect(&mut self, device: &Device, path: &Path) -> Result<(), Fault> {
        if let Err(e) = self.bus.call(path, (DEVICE, "Pair"), (), PAIRING)
            && e.name() != Some("org.bluez.Error.AlreadyExists")
        {
            let _ = self.bus.call_short(path, (DEVICE, "CancelPairing"), ());
            return Err(fault_of(&e));
        }
        // from now on it may connect by itself
        let _ = self.bus.set(path, DEVICE, "Trusted", true);
        self.connect(device)
    }

    pub fn disconnect(&mut self, device: &Device) {
        if let Ok(path) = self.find(device) {
            let _ = self.bus.call_short(&path, (DEVICE, "Disconnect"), ());
        }
    }

    pub fn remove(&mut self, device: &Device) {
        if let Ok(path) = self.find(device) {
            let _ = self.bus.call_short(&self.adapter, (ADAPTER, "RemoveDevice"), (path,));
        }
    }
}

fn reply(message: &Message, member: &str, only: &Path, viewer: &dyn Viewer) -> Message {
    let done = || message.method_return();
    if ["Release", "Cancel"].contains(&member) {
        return done();
    }
    let (device, number): (Option<Path>, Option<u32>) = message.get2();
    if device.as_ref() != Some(only) {
        return refusal(message, REJECTED);
    }
    let code = number.map(|number| format!("{number:06}"));
    match (member, code) {
        ("RequestPinCode", _) => match viewer.pin().filter(|pin| (1..=16).contains(&pin.len())) {
            Some(pin) => done().append1(pin),
            None => refusal(message, CANCELED),
        },
        ("DisplayPinCode", _) => {
            let (_, pin): (Option<Path>, Option<&str>) = message.get2();
            viewer.show(&shown(pin.unwrap_or_default()));
            done()
        }
        // comes again with each key that is pressed there
        ("DisplayPasskey", Some(code)) => {
            viewer.show(&code);
            done()
        }
        ("RequestConfirmation", Some(code)) if viewer.confirm(&code) => done(),
        // the viewer has just asked for it
        ("RequestAuthorization" | "AuthorizeService", _) => done(),
        // none of these devices has a display with a code to type here
        _ => refusal(message, REJECTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Told(RefCell<Vec<String>>, bool);

    impl Viewer for Told {
        fn show(&self, code: &str) {
            self.0.borrow_mut().push(code.into());
        }
        fn confirm(&self, code: &str) -> bool {
            self.show(code);
            self.1
        }
        fn pin(&self) -> Option<String> {
            self.1.then(|| "0000".into())
        }
    }

    fn call(member: &str) -> Message {
        let mut call = Message::new_method_call("a.b", AGENT, "org.bluez.Agent1", member).unwrap();
        call.set_serial(1);
        call
    }

    #[test]
    fn answers_about_the_one_device() {
        let (only, yes) = (Path::from("/dev"), Told(RefCell::default(), true));
        let is_done = |message: Message, viewer: &Told| {
            let member = message.member().unwrap().to_string();
            reply(&message, &member, &only, viewer).msg_type() == dbus::MessageType::MethodReturn
        };
        assert!(is_done(call("DisplayPasskey").append2(Path::from("/dev"), 42u32), &yes));
        assert!(is_done(call("RequestConfirmation").append2(Path::from("/dev"), 123_456u32), &yes));
        assert!(is_done(call("DisplayPinCode").append2(Path::from("/dev"), "12\n4"), &yes));
        assert_eq!(*yes.0.borrow(), ["000042", "123456", "12?4"]);
        assert!(!is_done(call("RequestConfirmation").append2(Path::from("/other"), 1u32), &yes));
        assert!(!is_done(call("RequestPasskey").append1(Path::from("/dev")), &yes));
        let no = Told(RefCell::default(), false);
        assert!(!is_done(call("RequestConfirmation").append2(Path::from("/dev"), 1u32), &no));
        assert!(!is_done(call("RequestPinCode").append1(Path::from("/dev")), &no));
        assert_eq!(
            reply(&call("RequestPinCode").append1(Path::from("/dev")), "RequestPinCode", &only, &yes).get1(),
            Some("0000")
        );
    }

    #[test]
    fn kinds() {
        let kinds = ["audio-headset", "input-gaming", "input-x", "phone", ""].map(Kind::of);
        assert_eq!(kinds, [Kind::Audio, Kind::Gamepad, Kind::Input, Kind::Other, Kind::Other]);
    }
}
