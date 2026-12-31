//! How devices at home find each other (SSDP), and how this one makes itself known as a player for phones.

use crate::renderer::{DEVICE, KINDS, PATH};
use crate::site::Site;
use nn_dvb::Cancel;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{AddressFamily, SocketFlags, SocketType, bind, socket_with, sockopt};
use std::io::{self, Result};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

pub const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
pub const SERVER: &str = "Linux UPnP/1.1 Neutrino/1.0";

/// How long the others may believe that it is there, and how often it says so.
const LASTS: Duration = Duration::from_mins(30);
const TELL: Duration = Duration::from_mins(10);
/// The network and the settings may change.
const LOOK: Duration = Duration::from_secs(10);

/// A socket for what is sent to all; others on the box may listen there, too.
pub fn listen() -> Result<UdpSocket> {
    let socket = socket_with(AddressFamily::INET, SocketType::DGRAM, SocketFlags::CLOEXEC, None)?;
    sockopt::set_socket_reuseaddr(&socket, true)?;
    bind(&socket, &SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, GROUP.port()))?;
    Ok(socket.into())
}

/// The address the other one sees.
pub fn own_address(to: SocketAddrV4) -> Result<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect(to)?;
    Ok(socket.local_addr()?.ip())
}

/// What is asked for, None if it is no question.
fn wanted(message: &str) -> Option<&str> {
    let mut lines = message.lines();
    lines.next().filter(|first| first.to_ascii_uppercase().starts_with("M-SEARCH "))?;
    let (_, kind) = lines.filter_map(|line| line.split_once(':')).find(|(name, _)| name.eq_ignore_ascii_case("ST"))?;
    Some(kind.trim())
}

/// All it can be asked for, each with its unique name.
fn names(uuid: &str) -> Vec<(String, String)> {
    let kinds = ["upnp:rootdevice", DEVICE].into_iter().chain(KINDS);
    let mut names: Vec<_> = kinds.map(|kind| (kind.to_owned(), format!("{uuid}::{kind}"))).collect();
    names.push((uuid.to_owned(), uuid.to_owned()));
    names
}

/// The answers to a question.
fn answers(kind: &str, uuid: &str, place: &str) -> Vec<String> {
    let wanted = |(name, _): &(String, String)| kind == "ssdp:all" || kind == name;
    let answer = |(name, usn)| {
        format!(
            "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age={}\r\nEXT:\r\nLOCATION: {place}\r\nSERVER: {SERVER}\r\n\
             ST: {name}\r\nUSN: {usn}\r\n\r\n",
            LASTS.as_secs()
        )
    };
    names(uuid).into_iter().filter(wanted).map(answer).collect()
}

/// That it is there, or no longer if there is no place.
fn news(uuid: &str, place: Option<&str>) -> Vec<String> {
    let rest = place.map_or("NTS: ssdp:byebye\r\n".into(), |place| {
        let lasts = LASTS.as_secs();
        format!("NTS: ssdp:alive\r\nCACHE-CONTROL: max-age={lasts}\r\nLOCATION: {place}\r\nSERVER: {SERVER}\r\n")
    });
    let one = |(name, usn)| format!("NOTIFY * HTTP/1.1\r\nHOST: {GROUP}\r\nNT: {name}\r\nUSN: {usn}\r\n{rest}\r\n");
    names(uuid).into_iter().map(one).collect()
}

struct Announcer {
    site: Arc<Site>,
    group: UdpSocket,
    out: UdpSocket,
}

impl Announcer {
    fn place(&self, address: IpAddr) -> String {
        format!("http://{address}:{}{PATH}device.xml", self.site.ports().http)
    }

    /// Whether all of it was sent.
    fn tell(&self, address: Option<IpAddr>) -> bool {
        let place = address.map(|address| self.place(address));
        let news = news(self.site.renderer.uuid(&*self.site.tv), place.as_deref());
        // one may get lost
        let mut twice = news.iter().chain(&news);
        twice.all(|message| self.out.send_to(message.as_bytes(), GROUP).is_ok())
    }

    fn run(&self, cancel: &Cancel) {
        let mut told: Option<(IpAddr, Instant)> = None;
        while !cancel.is_cancelled() {
            let address = own_address(GROUP).ok().filter(|_| self.site.is_renderer());
            let before = told.map(|(address, _)| address);
            if before.is_some() && before != address {
                self.tell(None);
                told = None;
            }
            if let Some(address) = address
                && told.is_none_or(|(_, at)| at.elapsed() >= TELL)
            {
                // it is in the group already unless the network is another one
                let _ = self.group.join_multicast_v4(GROUP.ip(), &Ipv4Addr::UNSPECIFIED);
                told = self.tell(Some(address)).then(|| (address, Instant::now()));
            }
            self.listen(cancel, told.is_some());
        }
        if told.is_some() {
            self.tell(None);
        }
    }

    /// Answers for a while.
    fn listen(&self, cancel: &Cancel, answers: bool) {
        let end = Instant::now() + LOOK;
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
            let mut fds = [PollFd::new(&self.group, PollFlags::IN), PollFd::new(cancel, PollFlags::IN)];
            let left = Timespec { tv_sec: left.as_secs() as _, tv_nsec: left.subsec_nanos() as _ };
            let ready = poll(&mut fds, Some(&left));
            if !fds[1].revents().is_empty() || ready.is_err() {
                return;
            }
            if fds[0].revents().is_empty() {
                continue;
            }
            let mut message = [0; 2048];
            if let Ok((length, SocketAddr::V4(from))) = self.group.recv_from(&mut message)
                && answers
            {
                let _ = self.answer(&String::from_utf8_lossy(&message[..length]), from);
            }
        }
    }

    fn answer(&self, message: &str, from: SocketAddrV4) -> Result<()> {
        let Some(kind) = wanted(message).filter(|_| crate::access::is_private((*from.ip()).into())) else {
            return Ok(());
        };
        let place = self.place(own_address(from)?);
        for answer in answers(kind, self.site.renderer.uuid(&*self.site.tv), &place) {
            self.out.send_to(answer.as_bytes(), from)?;
        }
        Ok(())
    }
}

/// Says that the box is there until it is dropped.
pub(crate) struct Announced {
    cancel: Cancel,
    thread: Option<JoinHandle<()>>,
}

impl Announced {
    pub(crate) fn start(site: Arc<Site>) -> io::Result<Self> {
        let out = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        out.set_multicast_ttl_v4(2)?;
        let announcer = Announcer { site, group: listen()?, out };
        let cancel = Cancel::new()?;
        let of_thread = cancel.clone();
        let thread = Builder::new().name("renderer".into()).spawn(move || announcer.run(&of_thread))?;
        Ok(Self { cancel, thread: Some(thread) })
    }
}

impl Drop for Announced {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.thread.take().into_iter().for_each(|thread| drop(thread.join()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_is_asked_for() {
        let ask =
            |kind: &str| format!("M-SEARCH * HTTP/1.1\r\nHOST: x\r\nMAN: \"ssdp:discover\"\r\nst: {kind}\r\n\r\n");
        let count = |kind: &str| answers(wanted(&ask(kind)).unwrap(), "uuid:1", "http://a/b").len();
        assert_eq!((count("ssdp:all"), count(DEVICE), count("uuid:1"), count("urn:printer")), (6, 1, 1, 0));
        assert_eq!(wanted("NOTIFY * HTTP/1.1\r\nST: x\r\n\r\n"), None);
        let one = &answers(DEVICE, "uuid:1", "http://a/b")[0];
        assert!(one.contains("LOCATION: http://a/b\r\n") && one.contains(&format!("USN: uuid:1::{DEVICE}\r\n")));
        assert!(news("uuid:1", None).iter().all(|one| one.contains("ssdp:byebye") && !one.contains("LOCATION")));
        assert!(news("uuid:1", Some("http://a/b")).iter().all(|one| one.contains("LOCATION: http://a/b\r\n")));
    }
}
