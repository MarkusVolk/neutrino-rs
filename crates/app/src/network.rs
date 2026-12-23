//! Does what the viewer wants with the network, on a thread of its own, as much of it takes seconds.

use nn_config::lists::Share;
use nn_net::bluetooth::{self, Bluetooth, Device};
use nn_net::interfaces::{self, Interface};
use nn_net::setup::{self, Files, Setup};
use nn_net::wlan::{self, Network, Wlan};
use nn_net::{check, hosts, mount};
use nn_web::tv::Mount;
use std::cell::RefCell;
use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

/// How long a device waits for the viewer.
const ANSWER_TIME: Duration = Duration::from_secs(80);
/// Until an interface has got an address.
const ADDRESS_TIME: Duration = Duration::from_secs(8);
/// Until there is one after the start.
const NETWORK_TIME: Duration = Duration::from_secs(60);
const OUTSIDE: &str = "9.9.9.9";
const OUTSIDE_NAME: &str = "dns.quad9.net";

/// A text that must not get into a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Hidden(pub String);

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("(hidden)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// What there is now.
    Look,
    /// Writes and takes up what is set for these interfaces.
    Apply {
        setups: Vec<(String, Setup)>,
        host: Option<String>,
    },
    Check,
    Wlan(WlanJob),
    Bluetooth(BluetoothJob),
    Volume(VolumeJob),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VolumeJob {
    Look,
    /// The password under its key; the main loop puts itself in its place.
    Mount {
        share: Box<Share>,
        password: Hidden,
    },
    Unmount(PathBuf),
    /// The hardware address of this computer.
    Mac(String),
    Find,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WlanJob {
    Scan,
    Connect(Box<Network>, Hidden),
    ConnectHidden(String, Hidden),
    Disconnect,
    Forget(Box<Network>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BluetoothJob {
    Scan,
    Switch(bool),
    Connect(Box<Device>),
    Disconnect(Box<Device>),
    Pair(Box<Device>),
    Remove(Box<Device>),
}

/// What the viewer says to the device that is paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Same(bool),
    Pin(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub interfaces: Vec<Known>,
    /// The one all else goes through.
    pub default: Option<String>,
    pub gateway: Option<Ipv4Addr>,
    pub name_server: Option<Ipv4Addr>,
    pub host: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub interface: Interface,
    pub setup: Setup,
    /// What is set here counts.
    pub can_write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bluetooths {
    pub is_on: bool,
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Seen(Box<Seen>),
    /// False if something was not written or not taken up.
    Applied(bool),
    /// What was asked, by its text, its address, and whether it has answered.
    Checked(Vec<(&'static str, String, bool)>),
    /// None without an adapter.
    Wlan(Option<Vec<Network>>, Result<(), wlan::Fault>),
    Bluetooth(Option<Bluetooths>, Result<(), bluetooth::Fault>),
    Mounts(Vec<Mount>),
    Mounted(Result<(), mount::Fault>),
    Mac(Option<String>),
    /// None without a network.
    Hosts(Option<Vec<hosts::Host>>),
    /// To be typed on the device.
    Code(String),
    /// Does the device show the same?
    Confirm(String),
    Pin,
}

#[derive(Default)]
pub struct Networker(Option<(Sender<Job>, Sender<Answer>)>);

impl Networker {
    pub fn start(&mut self, job: Job, tell: impl Fn(News) + Clone + 'static + Send) -> io::Result<()> {
        if self.0.is_none() {
            let (jobs, to_do) = mpsc::channel();
            let (answers, given) = mpsc::channel();
            std::thread::Builder::new().name("network".into()).spawn(move || work(&to_do, given, tell))?;
            self.0 = Some((jobs, answers));
        }
        if let Some((jobs, _)) = &self.0 {
            let _ = jobs.send(job);
        }
        Ok(())
    }

    pub fn answer(&self, answer: Answer) {
        if let Some((_, answers)) = &self.0 {
            let _ = answers.send(answer);
        }
    }
}

struct Viewer<T> {
    tell: T,
    answers: RefCell<Receiver<Answer>>,
}

impl<T: Fn(News)> Viewer<T> {
    fn ask(&self, news: News) -> Option<Answer> {
        let answers = self.answers.borrow();
        // those to an earlier question
        while answers.try_recv().is_ok() {}
        (self.tell)(news);
        answers.recv_timeout(ANSWER_TIME).ok()
    }
}

impl<T: Fn(News)> bluetooth::Viewer for Viewer<T> {
    fn show(&self, code: &str) {
        (self.tell)(News::Code(code.to_owned()));
    }

    fn confirm(&self, code: &str) -> bool {
        self.ask(News::Confirm(code.to_owned())) == Some(Answer::Same(true))
    }

    fn pin(&self) -> Option<String> {
        match self.ask(News::Pin)? {
            Answer::Pin(pin) => pin,
            Answer::Same(_) => None,
        }
    }
}

fn work(jobs: &Receiver<Job>, answers: Receiver<Answer>, tell: impl Fn(News) + Clone + 'static) {
    let viewer = Rc::new(Viewer { tell: tell.clone(), answers: RefCell::new(answers) });
    for job in jobs {
        match job {
            Job::Look => tell(News::Seen(Box::new(look()))),
            Job::Apply { setups, host } => {
                let done = apply(&setups, host.as_deref());
                if let Err(e) = &done {
                    eprintln!("[network] {e}");
                }
                tell(News::Applied(done.is_ok()));
                tell(News::Seen(Box::new(look())));
            }
            Job::Check => tell(News::Checked(reach())),
            Job::Volume(VolumeJob::Look) => tell(News::Mounts(mounts_now())),
            Job::Volume(VolumeJob::Mount { share, password }) => {
                let done = mount_share(&share, &password.0);
                tell(News::Mounts(mounts_now()));
                tell(News::Mounted(done));
            }
            Job::Volume(VolumeJob::Unmount(point)) => {
                let done = mount::unmount(&point, false).map_err(mount::Fault::from);
                tell(News::Mounts(mounts_now()));
                tell(News::Mounted(done));
            }
            Job::Volume(VolumeJob::Mac(host)) => tell(News::Mac(hosts::hardware_address(&host))),
            Job::Volume(VolumeJob::Find) => tell(News::Hosts(hosts::find())),
            Job::Wlan(job) => {
                let Some(mut wlan) = Wlan::new() else {
                    tell(News::Wlan(None, Err(wlan::Fault::Unavailable)));
                    continue;
                };
                let done = match job {
                    WlanJob::Scan => {
                        wlan.scan();
                        Ok(())
                    }
                    WlanJob::Connect(network, passphrase) => wlan.connect(&network, passphrase.0),
                    WlanJob::ConnectHidden(name, passphrase) => wlan.connect_hidden(&name, passphrase.0),
                    WlanJob::Disconnect => {
                        wlan.disconnect();
                        Ok(())
                    }
                    WlanJob::Forget(network) => {
                        wlan.forget(&network);
                        Ok(())
                    }
                };
                tell(News::Wlan(Some(wlan.networks()), done));
            }
            Job::Bluetooth(job) => {
                let Some(mut bluetooth) = Bluetooth::new() else {
                    tell(News::Bluetooth(None, Err(bluetooth::Fault::Unavailable)));
                    continue;
                };
                let done = work_with(&mut bluetooth, job, viewer.clone());
                let is_on = bluetooth.is_on();
                let devices = if is_on { bluetooth.devices() } else { Vec::new() };
                tell(News::Bluetooth(Some(Bluetooths { is_on, devices }), done));
            }
        }
    }
}

fn work_with(
    bluetooth: &mut Bluetooth,
    job: BluetoothJob,
    viewer: Rc<dyn bluetooth::Viewer>,
) -> Result<(), bluetooth::Fault> {
    match job {
        BluetoothJob::Scan => {
            if bluetooth.is_on() {
                bluetooth.scan();
            }
        }
        BluetoothJob::Switch(on) => {
            if !bluetooth.switch(on) {
                return Err(bluetooth::Fault::Unavailable);
            }
            if on {
                bluetooth.scan();
            }
        }
        BluetoothJob::Connect(device) => return bluetooth.connect(&device),
        BluetoothJob::Pair(device) => return bluetooth.pair(&device, viewer),
        BluetoothJob::Disconnect(device) => bluetooth.disconnect(&device),
        BluetoothJob::Remove(device) => bluetooth.remove(&device),
    }
    Ok(())
}

pub fn mounts_now() -> Vec<Mount> {
    crate::sysinfo::mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default()).collect()
}

pub fn mount_share(share: &Share, password: &str) -> Result<(), mount::Fault> {
    let mounts = mounts_now();
    // memory that lies there holds nothing
    let points = mounts.iter().filter(|mount| mount.kind != "tmpfs").map(|mount| mount.point.as_path());
    let done = mount::mount(share, password, points);
    match &done {
        Ok(()) => println!("[network] mounted {}", mount::device(share)),
        Err(e) => eprintln!("[network] {}: {e}", mount::device(share)),
    }
    done
}

/// Mounts those that are to be there from the start, as soon as there is a network.
pub fn mount_at_start(shares: Vec<(Share, Hidden)>) -> io::Result<()> {
    if shares.is_empty() || !mount::is_allowed() {
        return Ok(());
    }
    std::thread::Builder::new().name("volumes".into()).spawn(move || {
        let begun = Instant::now();
        while interfaces::default_route().is_none() && begun.elapsed() < NETWORK_TIME {
            std::thread::sleep(Duration::from_secs(1));
        }
        for (share, password) in shares {
            let _ = mount_share(&share, &password.0);
        }
    })?;
    Ok(())
}

/// The system knows nothing of them and would wait for their servers when the network is gone.
pub fn unmount_shares(shares: &[Share]) {
    if !mount::is_allowed() {
        return;
    }
    let ours =
        |mount: &&Mount| shares.iter().any(|share| !share.host.is_empty() && mount::device(share) == mount.device);
    for mount in mounts_now().iter().filter(ours) {
        if let Err(e) = mount::unmount(&mount.point, true) {
            eprintln!("[network] {}: {e}", mount.point.display());
        }
    }
}

/// iwd, if it gives this interface its addresses.
fn iwd_for(files: &Files, interface: &Interface) -> Option<Wlan> {
    if !files.is_by_iwd(interface) {
        return None;
    }
    Wlan::new().filter(|wlan| wlan.interface() == interface.name)
}

fn look() -> Seen {
    let files = Files::default();
    let known = |interface: Interface| {
        let profile = iwd_for(&files, &interface).and_then(|mut wlan| wlan.profile());
        let (setup, can_write) =
            (files.read(&interface, profile.as_deref()), files.can_write(&interface, profile.as_deref()));
        Known { interface, setup, can_write }
    };
    let route = interfaces::default_route();
    Seen {
        interfaces: interfaces::list().into_iter().map(known).collect(),
        gateway: route.as_ref().map(|(_, gateway)| *gateway),
        default: route.map(|(name, _)| name),
        name_server: interfaces::name_server(),
        host: interfaces::host_name(),
    }
}

fn apply(setups: &[(String, Setup)], host: Option<&str>) -> io::Result<()> {
    let files = Files::default();
    if let Some(host) = host {
        interfaces::set_host_name(host)?;
    }
    for (name, setup) in setups {
        let interface = interfaces::list().into_iter().find(|interface| interface.name == *name);
        let interface = interface.ok_or(io::ErrorKind::NotFound)?;
        let mut wlan = iwd_for(&files, &interface);
        let profile = wlan.as_mut().and_then(Wlan::profile);
        files.write(&interface, profile.as_deref(), setup)?;
        match &mut wlan {
            Some(wlan) => wlan.connect_again().map_err(|e| io::Error::other(format!("{name}: {e:?}")))?,
            None => setup::take_up(&interface)?,
        }
        let begun = Instant::now();
        let has_address = || interfaces::list().iter().any(|i| i.name == *name && i.address.is_some());
        while interface.link == interfaces::Link::Up && begun.elapsed() < ADDRESS_TIME && !has_address() {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(())
}

fn reach() -> Vec<(&'static str, String, bool)> {
    let route = interfaces::default_route();
    let own = route.as_ref().and_then(|(name, _)| interfaces::list().into_iter().find(|i| i.name == *name)?.address);
    let text = |address: Option<Ipv4Addr>| address.map(|address| address.to_string());
    let hosts = [
        ("networkmenu.ipaddress", text(own.map(|(address, _)| address))),
        ("networkmenu.gateway", text(route.map(|(_, gateway)| gateway))),
        ("networkmenu.nameserver", text(interfaces::name_server())),
        ("network.internet", Some(OUTSIDE.into())),
        ("network.names", Some(OUTSIDE_NAME.into())),
    ];
    let ask = |(what, host): (&'static str, Option<String>)| {
        std::thread::spawn(move || {
            let host = host.unwrap_or_default();
            let answers = check::answers(&host);
            (what, host, answers)
        })
    };
    let asked: Vec<_> = hosts.into_iter().map(ask).collect();
    asked.into_iter().filter_map(|thread| thread.join().ok()).collect()
}
