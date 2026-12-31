//! Those that want to know what changes. A thread looks for changes as long as there are some.

use super::services::{self, Service};
use super::{KINDS, escaped};
use crate::http::{Request, Response};
use crate::random;
use crate::site::{Site, error};
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

const LASTS: Duration = Duration::from_mins(30);
const LOOK: Duration = Duration::from_secs(1);
/// The answer to the wish has to arrive before the first event.
const FIRST: Duration = Duration::from_millis(200);
const PATIENCE: Duration = Duration::from_secs(3);
const MOST: usize = 16;
/// So many events in a row may get lost.
const LOST: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Callback {
    address: SocketAddr,
    path: String,
}

impl Callback {
    /// Only an address of the one that asks: the box sends nothing to others for it.
    pub(super) fn read(header: &str, client: IpAddr) -> Option<Self> {
        let addresses = header.split('<').skip(1).filter_map(|part| part.split('>').next());
        addresses.filter_map(|address| address.strip_prefix("http://")).find_map(|address| {
            let (host, path) = address.split_once('/').unwrap_or((address, ""));
            let address: SocketAddr = host.parse().or_else(|_| format!("{host}:80").parse()).ok()?;
            let is_clean = path.bytes().all(|b| b.is_ascii_graphic());
            (address.ip().to_canonical() == client && is_clean).then(|| Self { address, path: format!("/{path}") })
        })
    }

    fn send(&self, id: &str, number: u32, body: &str) -> io::Result<()> {
        let mut socket = TcpStream::connect_timeout(&self.address, PATIENCE)?;
        socket.set_write_timeout(Some(PATIENCE))?;
        socket.set_read_timeout(Some(PATIENCE))?;
        let head = format!(
            "NOTIFY {} HTTP/1.1\r\nHOST: {}\r\nCONTENT-TYPE: text/xml; charset=\"utf-8\"\r\nCONTENT-LENGTH: {}\r\n\
             NT: upnp:event\r\nNTS: upnp:propchange\r\nSID: {id}\r\nSEQ: {number}\r\nCONNECTION: close\r\n\r\n",
            self.path,
            self.address,
            body.len()
        );
        socket.write_all((head + body).as_bytes())?;
        // closing at once would take it away from the other one
        socket.read(&mut [0; 256]).map(drop)
    }
}

#[derive(Clone)]
struct Subscriber {
    id: String,
    kind: &'static str,
    to: Callback,
    until: Instant,
    /// Not before.
    from: Instant,
    number: u32,
    lost: u32,
    told: String,
}

#[derive(Default)]
struct List {
    all: Vec<Subscriber>,
    changed: bool,
    ends: bool,
}

#[derive(Default)]
pub(super) struct Subscribers {
    list: Mutex<List>,
    wake: Condvar,
}

impl Subscribers {
    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something was done that may have changed the state.
    pub(super) fn look_again(&self) {
        self.list().changed = true;
        self.wake.notify_all();
    }

    pub(super) fn subscribe(&self, service: &Service, request: &Request) -> Response {
        let (now, id) = (Instant::now(), request.headers.get("Sid"));
        let granted = |id: &str| {
            let time = format!("Second-{}", LASTS.as_secs());
            Response::new(200).with("SID", id).with("Timeout", time).with("Server", crate::ssdp::SERVER)
        };
        let mut list = self.list();
        list.all.retain(|one| one.until > now);
        if !id.is_empty() {
            let known = list.all.iter_mut().find(|one| one.id == id && one.kind == service.kind);
            let Some(known) = known.filter(|one| one.to.address.ip().to_canonical() == request.client) else {
                return error(412);
            };
            known.until = now + LASTS;
            return granted(id);
        }
        let to = Callback::read(request.headers.get("Callback"), request.client);
        let Some(to) = to.filter(|_| request.headers.get("Nt") == "upnp:event") else { return error(412) };
        let Ok(id) = random::hex::<16>() else { return error(500) };
        let id = format!("uuid:{id}");
        if list.all.len() >= MOST {
            list.all.remove(0);
        }
        list.all.push(Subscriber {
            id: id.clone(),
            kind: service.kind,
            to,
            until: now + LASTS,
            from: now + FIRST,
            number: 0,
            lost: 0,
            told: String::new(),
        });
        drop(list);
        self.look_again();
        granted(&id)
    }

    pub(super) fn unsubscribe(&self, request: &Request) -> Response {
        let mut list = self.list();
        let before = list.all.len();
        let is_it = |one: &Subscriber| {
            one.id == request.headers.get("Sid") && one.to.address.ip().to_canonical() == request.client
        };
        list.all.retain(|one| !is_it(one));
        if list.all.len() < before { Response::new(200) } else { error(412) }
    }

    /// Those that are there, after a while or a change; None at the end.
    fn wait(&self) -> Option<Vec<Subscriber>> {
        let mut list = self.list();
        if !list.ends && !list.changed {
            list = if list.all.is_empty() {
                self.wake.wait(list).unwrap_or_else(PoisonError::into_inner)
            } else {
                self.wake.wait_timeout(list, LOOK).unwrap_or_else(PoisonError::into_inner).0
            };
        }
        list.changed = false;
        let now = Instant::now();
        list.all.retain(|one| one.until > now);
        (!list.ends).then(|| list.all.clone())
    }

    /// It was sent, or it was not.
    fn told(&self, id: &str, what: String, arrived: bool) {
        let mut list = self.list();
        if let Some(one) = list.all.iter_mut().find(|one| one.id == id) {
            // the first one is number 0, which does not come back
            one.number = one.number.checked_add(1).unwrap_or(1);
            one.lost = if arrived { 0 } else { one.lost + 1 };
            one.told = what;
        }
        list.all.retain(|one| one.lost < LOST);
    }
}

impl Site {
    /// The variables of a service that are told.
    pub(super) fn told_of(&self, kind: &str) -> String {
        let tv = &*self.tv;
        let one = |text: &mut String, name: &str, value: &str| {
            let _ = write!(text, "<{name} val=\"{}\"/>", escaped(value));
        };
        let (space, inside) = if kind == KINDS[0] {
            let on = tv.casting();
            let (state, loaded) = (self.renderer.state(on.stage), self.renderer.loaded().clone().unwrap_or_default());
            let length = super::clock(if on.length.is_zero() { loaded.cast.length } else { on.length });
            let mut text = String::new();
            one(&mut text, "TransportState", state);
            one(&mut text, "TransportStatus", "OK");
            one(&mut text, "CurrentTransportActions", &services::actions(state));
            one(&mut text, "AVTransportURI", &loaded.cast.address);
            one(&mut text, "CurrentTrackURI", &loaded.cast.address);
            one(&mut text, "CurrentTrackMetaData", &loaded.about);
            one(&mut text, "CurrentTrackDuration", &length);
            one(&mut text, "CurrentMediaDuration", &length);
            ("AVT", text)
        } else if kind == KINDS[1] {
            let mut text = String::new();
            let _ = write!(text, "<Volume channel=\"Master\" val=\"{}\"/>", tv.volume());
            let _ = write!(text, "<Mute channel=\"Master\" val=\"{}\"/>", u8::from(tv.is_muted()));
            ("RCS", text)
        } else {
            return format!(
                "<e:property><SourceProtocolInfo/></e:property><e:property><SinkProtocolInfo>{}</SinkProtocolInfo>\
                 </e:property><e:property><CurrentConnectionIDs>0</CurrentConnectionIDs></e:property>",
                services::protocols()
            );
        };
        let change = format!(
            "<Event xmlns=\"urn:schemas-upnp-org:metadata-1-0/{space}/\"><InstanceID val=\"0\">{inside}</InstanceID></Event>"
        );
        format!("<e:property><LastChange>{}</LastChange></e:property>", escaped(&change))
    }

    fn tell_subscribers(&self) {
        let subscribers = &self.renderer.subscribers;
        while let Some(all) = subscribers.wait() {
            if all.is_empty() {
                continue;
            }
            let states = KINDS.map(|kind| (kind, all.iter().any(|one| one.kind == kind).then(|| self.told_of(kind))));
            for one in all {
                let state = states.iter().find(|(kind, _)| *kind == one.kind).and_then(|(_, state)| state.clone());
                let Some(state) = state.filter(|state| *state != one.told) else { continue };
                std::thread::sleep(one.from.saturating_duration_since(Instant::now()));
                let body = format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
                     <e:propertyset xmlns:e=\"urn:schemas-upnp-org:event-1-0\">{state}</e:propertyset>"
                );
                let arrived = one.to.send(&one.id, one.number, &body).is_ok();
                subscribers.told(&one.id, state, arrived);
            }
        }
    }
}

/// Tells what changes until it is dropped.
pub(crate) struct Events {
    site: Arc<Site>,
    thread: Option<JoinHandle<()>>,
}

impl Events {
    pub(crate) fn start(site: Arc<Site>) -> io::Result<Self> {
        site.renderer.subscribers.list().ends = false;
        let of_thread = site.clone();
        let thread = Builder::new().name("renderer events".into()).spawn(move || of_thread.tell_subscribers())?;
        Ok(Self { site, thread: Some(thread) })
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let subscribers = &self.site.renderer.subscribers;
        subscribers.list().ends = true;
        subscribers.wake.notify_all();
        self.thread.take().into_iter().for_each(|thread| drop(thread.join()));
    }
}
