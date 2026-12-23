//! Boxes at home that share their tuners. Each one with reception makes itself known by SSDP, and the others take its
//! channels over as a list of web channels.

use crate::webchannels::curl;
use nn_dvb::Cancel;
use nn_epg::read::Task;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
const KIND: &str = "urn:tuxbox-org:device:neutrino-tuner:1";
const SERVER: &str = "Linux UPnP/1.1 Neutrino/1.0";
/// The one of the old program.
const FILE: &str = "boxdiscovery.state";

const SEARCH: Duration = Duration::from_mins(10);
/// The first questions follow each other closely, as one may get lost.
const SEARCH_AT_FIRST: Duration = Duration::from_secs(10);
const TELL: Duration = Duration::from_mins(30);
/// One that was not heard of for so long is gone.
const GONE: Duration = Duration::from_hours(1);
const LOOK: Duration = Duration::from_secs(10);
/// A home has a few.
const MOST: usize = 16;

/// What is kept for the next start, so that the channels are there at once.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    reception: bool,
    /// By their names, with address and port.
    boxes: BTreeMap<String, String>,
}

impl Kept {
    fn parse(text: &str) -> Self {
        let mut kept = Self::default();
        for line in text.lines() {
            match line.split_whitespace().collect::<Vec<_>>()[..] {
                ["reception", is] => kept.reception = is == "1",
                ["box", name, host] => drop(kept.boxes.insert(name.to_owned(), host.to_owned())),
                _ => {}
            }
        }
        kept
    }

    fn text(&self) -> String {
        let boxes = self.boxes.iter().map(|(name, host)| format!("box {name} {host}\n"));
        format!("reception {}\n{}", u8::from(self.reception), boxes.collect::<String>())
    }

    fn load(config: &Path) -> Self {
        Self::parse(&fs::read_to_string(config.join(FILE)).unwrap_or_default())
    }

    fn save(&self, config: &Path) {
        if let Err(e) = nn_config::write(&config.join(FILE), self.text().as_bytes(), 0o644) {
            eprintln!("[boxes] {e}");
        }
    }
}

#[derive(Debug, PartialEq)]
enum Heard {
    Search,
    Here(String, String),
    Gone(String),
}

/// None for what is of no interest here.
fn understand(message: &str, own: &str) -> Option<Heard> {
    let (first, rest) = message.split_once('\n')?;
    let get = |name: &str| {
        let mut lines = rest.lines().filter_map(|line| line.split_once(':'));
        lines.find(|(key, _)| key.trim().eq_ignore_ascii_case(name)).map_or("", |(_, value)| value.trim())
    };
    let first = first.to_ascii_uppercase();
    if first.starts_with("M-SEARCH") {
        return [KIND, "ssdp:all"].contains(&get("ST")).then_some(Heard::Search);
    }
    let name = get("USN").split("::").next().filter(|name| !name.is_empty() && *name != own)?.to_owned();
    // it becomes a line of the file
    if name.contains(char::is_whitespace) {
        return None;
    }
    let here = || Some(Heard::Here(name.clone(), get("LOCATION").to_owned()));
    if first.starts_with("NOTIFY") && get("NT") == KIND {
        return match get("NTS") {
            "ssdp:alive" => here(),
            "ssdp:byebye" => Some(Heard::Gone(name)),
            _ => None,
        };
    }
    if first.starts_with("HTTP/1.1 200") && get("ST") == KIND { here() } else { None }
}

/// The address and the port of a box, which must be those it speaks from.
fn host(location: &str, from: Ipv4Addr) -> Option<String> {
    let host = location.strip_prefix("http://")?.split('/').next()?;
    let address: SocketAddrV4 = host.parse().or_else(|_| format!("{host}:80").parse()).ok()?;
    (*address.ip() == from).then(|| host.to_owned())
}

fn question() -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: {GROUP}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {KIND}\r\n\r\n")
}

fn answer(own: &str, location: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age={}\r\nEXT:\r\nLOCATION: {location}\r\nSERVER: {SERVER}\r\n\
         ST: {KIND}\r\nUSN: {own}::{KIND}\r\n\r\n",
        GONE.as_secs()
    )
}

fn hello(own: &str, location: &str) -> String {
    format!(
        "NOTIFY * HTTP/1.1\r\nHOST: {GROUP}\r\nNT: {KIND}\r\nUSN: {own}::{KIND}\r\nNTS: ssdp:alive\r\n\
         CACHE-CONTROL: max-age={}\r\nLOCATION: {location}\r\nSERVER: {SERVER}\r\n\r\n",
        GONE.as_secs()
    )
}

fn goodbye(own: &str) -> String {
    format!("NOTIFY * HTTP/1.1\r\nHOST: {GROUP}\r\nNT: {KIND}\r\nUSN: {own}::{KIND}\r\nNTS: ssdp:byebye\r\n\r\n")
}

/// Where the box is asked from the side of the other one.
fn location(to: SocketAddrV4, port: u16) -> io::Result<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect(to)?;
    Ok(format!("http://{}:{port}/api/v1/system/info", socket.local_addr()?.ip()))
}

/// The name of the box: that of its first network card, the wired one before others. It does not need to be up.
fn own_name() -> String {
    let read = |name: &str| fs::read_to_string(format!("/sys/class/net/{name}/address")).ok();
    let mut names: Vec<String> = fs::read_dir("/sys/class/net")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "lo")
        .collect();
    names.sort_by_key(|name| (name != "eth0", name.clone()));
    let is_real = |mac: &String| !mac.is_empty() && mac.bytes().any(|b| b != b'0');
    let macs = names.iter().filter_map(|name| read(name)).map(|mac| mac.trim().replace(':', ""));
    format!("uuid:neutrino-{}", macs.into_iter().find(is_real).unwrap_or_default())
}

/// A socket for what is sent to all; others on the box may listen there, too.
fn listen() -> io::Result<UdpSocket> {
    use rustix::net::{AddressFamily, SocketFlags, SocketType, bind, socket_with, sockopt};
    let socket = socket_with(AddressFamily::INET, SocketType::DGRAM, SocketFlags::CLOEXEC, None)?;
    sockopt::set_socket_reuseaddr(&socket, true)?;
    bind(&socket, &SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, GROUP.port()))?;
    Ok(socket.into())
}

/// The other boxes, with when they were heard of.
struct Known {
    kept: Kept,
    seen: BTreeMap<String, Instant>,
}

impl Known {
    fn new(kept: Kept, now: Instant) -> Self {
        let seen = kept.boxes.keys().map(|name| (name.clone(), now)).collect();
        Self { kept, seen }
    }

    /// Whether it is one that has to be asked first.
    fn is_new(&mut self, name: &str, host: &str, now: Instant) -> bool {
        if self.kept.boxes.get(name).is_some_and(|known| known == host) {
            self.seen.insert(name.to_owned(), now);
            return false;
        }
        self.kept.boxes.contains_key(name) || self.kept.boxes.len() < MOST
    }

    fn add(&mut self, name: String, host: String, now: Instant) {
        self.seen.insert(name.clone(), now);
        self.kept.boxes.insert(name, host);
    }

    fn is_from(&self, name: &str, address: Ipv4Addr) -> bool {
        self.kept.boxes.get(name).is_some_and(|known| host(&format!("http://{known}/"), address).is_some())
    }

    /// Whether it was there.
    fn remove(&mut self, name: &str) -> bool {
        self.seen.remove(name);
        self.kept.boxes.remove(name).is_some()
    }

    fn remove_old(&mut self, now: Instant) -> bool {
        let old = self.seen.iter().filter(|(_, seen)| now.duration_since(**seen) > GONE);
        let old: Vec<String> = old.map(|(name, _)| name.clone()).collect();
        old.iter().fold(false, |any, name| self.remove(name) | any)
    }

    fn hosts(&self) -> Vec<String> {
        self.kept.boxes.values().cloned().collect()
    }
}

struct Finder<F> {
    config: PathBuf,
    own: String,
    port: u16,
    known: Known,
    reception: Arc<AtomicBool>,
    group: UdpSocket,
    questions: UdpSocket,
    /// Told the addresses when they change.
    tell: F,
}

impl<F: Fn(Vec<String>)> Finder<F> {
    fn run(mut self, cancel: &Cancel) {
        let begun = Instant::now();
        let (mut join, mut search, mut tell) = (Some(begun), begun, begun);
        let (mut searches, mut was_there) = (0, false);
        while !cancel.is_cancelled() {
            let now = Instant::now();
            // not before the network is there
            if join.is_some_and(|at| at <= now) {
                let joined = self.group.join_multicast_v4(GROUP.ip(), &Ipv4Addr::UNSPECIFIED);
                join = joined.is_err().then(|| now + LOOK);
            }
            let is_there = self.reception.load(Relaxed);
            if is_there != self.known.kept.reception {
                println!("[boxes] {}", if is_there { "shares its tuners" } else { "has no reception to share" });
                self.known.kept.reception = is_there;
                self.known.kept.save(&self.config);
            }
            if is_there && (!was_there || tell <= now) {
                let told = location(GROUP, self.port).and_then(|location| self.send(&hello(&self.own, &location)));
                tell = now + if told.is_ok() { TELL } else { LOOK };
            } else if was_there && !is_there {
                let _ = self.send(&goodbye(&self.own));
            }
            was_there = is_there;
            if search <= now {
                let sent = self.send(&question()).is_ok();
                searches += usize::from(sent);
                search = now + if searches < 3 { SEARCH_AT_FIRST } else { SEARCH };
            }
            if self.known.remove_old(now) {
                self.changed();
            }
            self.wait(cancel);
        }
        if was_there {
            let _ = self.send(&goodbye(&self.own));
        }
    }

    fn send(&self, message: &str) -> io::Result<()> {
        self.questions.send_to(message.as_bytes(), GROUP).map(drop)
    }

    fn changed(&self) {
        self.known.kept.save(&self.config);
        (self.tell)(self.known.hosts());
    }

    /// For what the others say, but not for long.
    fn wait(&mut self, cancel: &Cancel) {
        let mut fds = [
            PollFd::new(&self.group, PollFlags::IN),
            PollFd::new(&self.questions, PollFlags::IN),
            PollFd::new(cancel, PollFlags::IN),
        ];
        let time = Timespec { tv_sec: LOOK.as_secs() as _, tv_nsec: 0 };
        if poll(&mut fds, Some(&time)).is_err() {
            return;
        }
        let ready = [!fds[0].revents().is_empty(), !fds[1].revents().is_empty()];
        for (socket, _) in [&self.group, &self.questions].into_iter().zip(ready).filter(|(_, ready)| *ready) {
            let mut message = [0; 1536];
            let Ok((length, SocketAddr::V4(from))) = socket.recv_from(&mut message) else { continue };
            let message = String::from_utf8_lossy(&message[..length]);
            match understand(&message, &self.own) {
                Some(Heard::Search) if self.known.kept.reception => {
                    if let Ok(location) = location(from, self.port) {
                        let _ = self.group.send_to(answer(&self.own, &location).as_bytes(), from);
                    }
                }
                Some(Heard::Here(name, location)) => {
                    let Some(host) = host(&location, *from.ip()) else { continue };
                    if self.known.is_new(&name, &host, Instant::now())
                        && curl(&location, 3, "1M").output().is_ok_and(|output| output.status.success())
                    {
                        println!("[boxes] {name} at {host}");
                        self.known.add(name, host, Instant::now());
                        return self.changed();
                    }
                }
                Some(Heard::Gone(name)) if self.known.is_from(&name, *from.ip()) => {
                    println!("[boxes] {name} left");
                    self.known.remove(&name);
                    return self.changed();
                }
                _ => {}
            }
        }
    }
}

/// Finds the others until it is stopped.
pub struct Boxes {
    config: PathBuf,
    hosts: Vec<String>,
    reception: Arc<AtomicBool>,
    /// How often no signal came for what is on the screen.
    misses: u32,
    task: Option<Task>,
}

impl Boxes {
    pub fn new(config: &Path) -> Self {
        let kept = Kept::load(config);
        let reception = Arc::new(AtomicBool::new(kept.reception));
        let hosts = kept.boxes.into_values().collect();
        Self { config: config.to_owned(), hosts, reception, misses: 0, task: None }
    }

    /// Those whose channels can be had.
    pub fn hosts(&self) -> &[String] {
        &self.hosts
    }

    pub fn set_hosts(&mut self, hosts: Vec<String>) {
        self.hosts = hosts;
    }

    /// The port is that of the web server of this box, which has the list of the channels.
    pub fn start(&mut self, port: u16, tell: impl Fn(Vec<String>) + Send + 'static) -> io::Result<()> {
        self.task = None;
        let known = Known::new(Kept::load(&self.config), Instant::now());
        let questions = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        questions.set_multicast_ttl_v4(2)?;
        let (config, reception) = (self.config.clone(), self.reception.clone());
        let finder = Finder { config, own: own_name(), port, known, reception, group: listen()?, questions, tell };
        self.task = Some(Task::start("boxes", move |cancel| finder.run(&cancel))?);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.task = None;
    }

    /// Whether a tuner found something. A channel on the screen without a signal twice in a row means that there is no
    /// reception any more.
    pub fn tuned(&mut self, has_signal: bool, is_live: bool) {
        if has_signal {
            self.misses = 0;
            self.reception.store(true, Relaxed);
        } else if is_live {
            self.misses += 1;
            if self.misses >= 2 {
                self.reception.store(false, Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "uuid:neutrino-001122334455";
    const OTHER: &str = "uuid:neutrino-66778899aabb";

    #[test]
    fn what_boxes_tell_each_other() {
        let place = "http://10.0.0.2:80/api/v1/system/info";
        let here = || Some(Heard::Here(OTHER.into(), place.into()));
        assert_eq!(understand(&question(), OWN), Some(Heard::Search));
        assert_eq!(understand(&answer(OTHER, place), OWN), here());
        assert_eq!(understand(&hello(OTHER, place), OWN), here());
        assert_eq!(understand(&goodbye(OTHER), OWN), Some(Heard::Gone(OTHER.into())));
        // itself, and what has nothing to do with tuners
        assert_eq!(understand(&hello(OWN, place), OWN), None);
        assert_eq!(understand(&hello(OTHER, place).replace("neutrino-tuner", "printer"), OWN), None);
        assert_eq!(understand(&question().replace("neutrino-tuner", "printer"), OWN), None);
        assert_eq!(understand(&hello("uuid:a\tb", place), OWN), None);
        assert_eq!(understand("", OWN), None);
    }

    #[test]
    fn a_box_speaks_only_for_itself() {
        let from = Ipv4Addr::new(10, 0, 0, 2);
        assert_eq!(host("http://10.0.0.2:8080/x", from).as_deref(), Some("10.0.0.2:8080"));
        assert_eq!(host("http://10.0.0.2/x", from).as_deref(), Some("10.0.0.2"));
        assert_eq!(host("http://10.0.0.3:80/x", from), None);
        assert_eq!(host("http://box/x", from), None);
        assert_eq!(host("file:///etc", from), None);
    }

    #[test]
    fn boxes_come_and_go() {
        let begun = Instant::now();
        let kept = Kept::parse(&format!("reception 1\nbox {OTHER} 10.0.0.2:80\nnonsense\n"));
        assert_eq!(Kept::parse(&kept.text()), kept);
        let mut known = Known::new(kept, begun);
        assert!(!known.is_new(OTHER, "10.0.0.2:80", begun + GONE / 2));
        assert!(!known.remove_old(begun + GONE + LOOK));
        // the same one with another address
        assert!(known.is_new(OTHER, "10.0.0.9:80", begun));
        known.add(OTHER.into(), "10.0.0.9:80".into(), begun);
        assert_eq!(known.hosts(), ["10.0.0.9:80"]);
        for number in 1..MOST {
            known.add(number.to_string(), String::new(), begun);
        }
        assert!(!known.is_new("one more", "10.0.0.5:80", begun));
        assert!(known.remove("1") && !known.remove("1"));
        assert!(known.remove_old(begun + GONE + LOOK) && known.hosts().is_empty());
    }

    #[test]
    fn reception_ends_with_the_second_miss() {
        let mut boxes = Boxes::new(Path::new("/nonexistent"));
        let mut after = |has_signal, is_live| {
            boxes.tuned(has_signal, is_live);
            boxes.reception.load(Relaxed)
        };
        assert!(!after(false, true));
        assert!(after(true, false) && after(false, true) && after(false, false));
        assert!(!after(false, true));
    }
}
