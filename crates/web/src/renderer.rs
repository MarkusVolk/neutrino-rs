//! A player for phones and programs at home: a UPnP media renderer (DLNA). They hand over an address and operate what
//! plays then. `ssdp` makes it known, `events` tells what changes.

mod events;
mod services;
#[cfg(test)]
mod tests;

use crate::access::Level;
use crate::http::{Request, Response, Url};
use crate::site::{Site, error};
use crate::text::{cut, hex};
use crate::tv::{Cast, CastKind, Stage, Tv};
pub(crate) use events::Events;
use events::Subscribers;
use roxmltree::{Document, Node};
use services::{Service, service};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

/// Everything of it is below.
pub(crate) const PATH: &str = "/dlna/";
pub(crate) const DEVICE: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
pub(crate) const KINDS: [&str; 3] = [
    "urn:schemas-upnp-org:service:AVTransport:1",
    "urn:schemas-upnp-org:service:RenderingControl:1",
    "urn:schemas-upnp-org:service:ConnectionManager:1",
];
const XML: &str = "text/xml; charset=\"utf-8\"";
/// Bytes of a title or a name.
const LONGEST_NAME: usize = 300;

/// What was handed over last.
#[derive(Clone, Default)]
struct Loaded {
    cast: Cast,
    /// What came with it, for others that ask.
    about: String,
    /// It was not played yet.
    is_new: bool,
}

#[derive(Default)]
pub(crate) struct Renderer {
    loaded: Mutex<Option<Loaded>>,
    subscribers: Subscribers,
    uuid: OnceLock<String>,
}

/// Why something was not done, with the number UPnP has for it.
type Fault = (u16, &'static str);
type Answer = Result<Vec<(&'static str, String)>, Fault>;

const NOT_NOW: Fault = (701, "Transition not available");
const FAILED: Fault = (501, "Action Failed");
const ARGUMENTS: Fault = (402, "Invalid Args");

pub(crate) fn handles(path: &str) -> bool {
    path.starts_with(PATH)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Hours, minutes and seconds.
pub fn duration(text: &str) -> Duration {
    let whole = text.trim().split('.').next().unwrap_or_default();
    let add = |sum: u64, part: &str| sum.saturating_mul(60).saturating_add(part.parse().unwrap_or(0));
    Duration::from_secs(whole.split(':').fold(0, add))
}

fn clock(time: Duration) -> String {
    let s = time.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn child<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
    let child = node.children().find(|child| child.tag_name().name() == name);
    child.and_then(|child| child.text()).unwrap_or_default().trim()
}

/// An address with what is said about it.
fn read(address: &str, about: &str) -> Cast {
    let page = Document::parse(about).ok();
    let item = page.as_ref().and_then(|page| page.descendants().find(|node| node.tag_name().name() == "item"));
    let Some(item) = item else { return Cast { address: address.into(), ..Cast::default() } };
    let mut sources = item.children().filter(|node| node.tag_name().name() == "res");
    let first = sources.clone().next();
    let source = sources.find(|node| node.text().is_some_and(|text| text.trim() == address)).or(first);
    let of_source = |name| source.and_then(|node| node.attribute(name)).unwrap_or_default();
    let (class, protocol) = (child(item, "class"), of_source("protocolInfo"));
    let is = |part: &str| class.contains(part) || protocol.contains(&format!(":{part}/"));
    let kinds = [("audio", CastKind::Music), ("image", CastKind::Picture), ("video", CastKind::Film)];
    let by = [child(item, "artist"), child(item, "creator")].into_iter().find(|by| !by.is_empty()).unwrap_or_default();
    let cover = Some(child(item, "albumArtURI")).filter(|cover| is_address(cover)).unwrap_or_default();
    Cast {
        address: address.into(),
        kind: kinds.into_iter().find(|(part, _)| is(part)).map(|(_, kind)| kind),
        title: cut(child(item, "title"), LONGEST_NAME).into(),
        by: cut(by, LONGEST_NAME).into(),
        cover: cover.into(),
        length: duration(of_source("duration")),
    }
}

/// Only something of a network: a file of the box is not for others to name.
fn is_address(address: &str) -> bool {
    let is_web = address.starts_with("http://") || address.starts_with("https://");
    is_web && !address.contains(|c: char| c.is_control() || c.is_whitespace())
}

/// The arguments of a question.
struct Arguments<'a>(Node<'a, 'a>);

impl Arguments<'_> {
    fn get(&self, name: &str) -> Result<&str, Fault> {
        let node = self.0.children().find(|node| node.tag_name().name() == name).ok_or(ARGUMENTS)?;
        Ok(node.text().unwrap_or_default().trim())
    }

    fn is_on(&self, name: &str) -> Result<bool, Fault> {
        match self.get(name)?.to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Ok(true),
            "0" | "false" | "no" => Ok(false),
            _ => Err(ARGUMENTS),
        }
    }
}

impl Renderer {
    fn loaded(&self) -> MutexGuard<'_, Option<Loaded>> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same after each start.
    pub(crate) fn uuid(&self, tv: &dyn Tv) -> &str {
        self.uuid.get_or_init(|| {
            let sum = hex(&Sha256::digest(format!("neutrino renderer {}", tv.mac_address())));
            format!("uuid:{}-{}-5{}-a{}-{}", &sum[..8], &sum[8..12], &sum[13..16], &sum[17..20], &sum[20..32])
        })
    }

    /// The state in the words of UPnP.
    fn state(&self, stage: Stage) -> &'static str {
        match (&*self.loaded(), stage) {
            (None, _) => "NO_MEDIA_PRESENT",
            (_, Stage::Stopped) => "STOPPED",
            (_, Stage::Opening) => "TRANSITIONING",
            (_, Stage::Plays) => "PLAYING",
            (_, Stage::Stands) => "PAUSED_PLAYBACK",
        }
    }

    fn load(&self, tv: &dyn Tv, address: &str, about: &str) -> Answer {
        if address.is_empty() {
            *self.loaded() = None;
            return Ok(Vec::new());
        }
        if !is_address(address) {
            return Err((716, "Resource not found"));
        }
        let runs = matches!(tv.casting().stage, Stage::Opening | Stage::Plays);
        *self.loaded() = Some(Loaded { cast: read(address, about), about: about.into(), is_new: true });
        if runs { self.play(tv) } else { Ok(Vec::new()) }
    }

    fn play(&self, tv: &dyn Tv) -> Answer {
        let Some(loaded) = self.loaded().clone() else { return Err(NOT_NOW) };
        let done = match tv.casting().stage {
            Stage::Stands if !loaded.is_new => tv.hold_cast(false),
            Stage::Opening | Stage::Plays if !loaded.is_new => true,
            _ => {
                if !tv.cast(&loaded.cast) {
                    // the viewer has something else on
                    return Err((705, "Transport is locked"));
                }
                self.loaded().iter_mut().for_each(|loaded| loaded.is_new = false);
                true
            }
        };
        if done { Ok(Vec::new()) } else { Err(FAILED) }
    }

    fn transport(&self, tv: &dyn Tv, action: &str, arguments: &Arguments) -> Answer {
        match action {
            "SetAVTransportURI" => self.load(tv, arguments.get("CurrentURI")?, arguments.get("CurrentURIMetaData")?),
            "Play" => self.play(tv),
            "Pause" if tv.hold_cast(true) => Ok(Vec::new()),
            "Pause" => Err(NOT_NOW),
            "Stop" => {
                tv.stop_cast();
                Ok(Vec::new())
            }
            "Seek" => {
                if !["REL_TIME", "ABS_TIME"].contains(&arguments.get("Unit")?) {
                    return Err((710, "Seek mode not supported"));
                }
                if tv.seek_cast(duration(arguments.get("Target")?)) { Ok(Vec::new()) } else { Err(NOT_NOW) }
            }
            // there is only one
            "Next" | "Previous" => Err(NOT_NOW),
            "GetTransportInfo" => Ok(vec![
                ("CurrentTransportState", self.state(tv.casting().stage).into()),
                ("CurrentTransportStatus", "OK".into()),
                ("CurrentSpeed", "1".into()),
            ]),
            "GetPositionInfo" => {
                let (on, loaded) = (tv.casting(), self.loaded().clone());
                let count = u8::from(loaded.is_some());
                let loaded = loaded.unwrap_or_default();
                let at = clock(on.at);
                Ok(vec![
                    ("Track", count.to_string()),
                    ("TrackDuration", clock(if on.length.is_zero() { loaded.cast.length } else { on.length })),
                    ("TrackMetaData", loaded.about),
                    ("TrackURI", loaded.cast.address),
                    ("RelTime", at.clone()),
                    ("AbsTime", at),
                    ("RelCount", i32::MAX.to_string()),
                    ("AbsCount", i32::MAX.to_string()),
                ])
            }
            "GetMediaInfo" => {
                let (on, loaded) = (tv.casting(), self.loaded().clone());
                let count = u8::from(loaded.is_some());
                let loaded = loaded.unwrap_or_default();
                Ok(vec![
                    ("NrTracks", count.to_string()),
                    ("MediaDuration", clock(if on.length.is_zero() { loaded.cast.length } else { on.length })),
                    ("CurrentURI", loaded.cast.address),
                    ("CurrentURIMetaData", loaded.about),
                    ("NextURI", String::new()),
                    ("NextURIMetaData", String::new()),
                    ("PlayMedium", if count == 0 { "NONE" } else { "NETWORK" }.into()),
                    ("RecordMedium", "NOT_IMPLEMENTED".into()),
                    ("WriteStatus", "NOT_IMPLEMENTED".into()),
                ])
            }
            "GetDeviceCapabilities" => Ok(vec![
                ("PlayMedia", "NONE,NETWORK".into()),
                ("RecMedia", "NOT_IMPLEMENTED".into()),
                ("RecQualityModes", "NOT_IMPLEMENTED".into()),
            ]),
            "GetTransportSettings" => {
                Ok(vec![("PlayMode", "NORMAL".into()), ("RecQualityMode", "NOT_IMPLEMENTED".into())])
            }
            "GetCurrentTransportActions" => Ok(vec![("Actions", services::actions(self.state(tv.casting().stage)))]),
            _ => Err((401, "Invalid Action")),
        }
    }
}

fn rendering(tv: &dyn Tv, action: &str, arguments: &Arguments) -> Answer {
    match action {
        "ListPresets" => Ok(vec![("CurrentPresetNameList", "FactoryDefaults".into())]),
        "SelectPreset" => Ok(Vec::new()),
        "GetVolume" => Ok(vec![("CurrentVolume", tv.volume().to_string())]),
        "SetVolume" => {
            let volume = arguments.get("DesiredVolume")?.parse::<u8>().map_err(|_| ARGUMENTS)?;
            tv.set_volume(volume.min(100));
            Ok(Vec::new())
        }
        "GetMute" => Ok(vec![("CurrentMute", u8::from(tv.is_muted()).to_string())]),
        "SetMute" => {
            tv.set_muted(arguments.is_on("DesiredMute")?);
            Ok(Vec::new())
        }
        _ => Err((401, "Invalid Action")),
    }
}

fn connections(action: &str) -> Answer {
    match action {
        "GetProtocolInfo" => Ok(vec![("Source", String::new()), ("Sink", services::protocols())]),
        "GetCurrentConnectionIDs" => Ok(vec![("ConnectionIDs", "0".into())]),
        "GetCurrentConnectionInfo" => Ok(vec![
            ("RcsID", "0".into()),
            ("AVTransportID", "0".into()),
            ("ProtocolInfo", String::new()),
            ("PeerConnectionManager", String::new()),
            ("PeerConnectionID", "-1".into()),
            ("Direction", "Input".into()),
            ("Status", "OK".into()),
        ]),
        _ => Err((401, "Invalid Action")),
    }
}

fn xml(status: u16, body: String) -> Response {
    Response::new(status).with("Content-Type", XML).with("Server", crate::ssdp::SERVER).with("Ext", "").body(body)
}

fn envelope(inside: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>{inside}</s:Body></s:Envelope>"
    )
}

impl Site {
    /// Others at home may play something here. A phone cannot sign in, so not where a password is wanted.
    pub(crate) fn is_renderer(&self) -> bool {
        self.tv.takes_casts() && self.access.is_open_at_home()
    }

    fn control(&self, service: &Service, request: &Request) -> Response {
        let body = String::from_utf8_lossy(&request.body);
        let page = Document::parse(body.trim_start_matches('\u{feff}')).ok();
        let inside = page.as_ref().and_then(|page| page.descendants().find(|node| node.tag_name().name() == "Body"));
        let Some(question) = inside.and_then(|node| node.first_element_child()) else { return error(400) };
        let (action, arguments) = (question.tag_name().name(), Arguments(question));
        let tv = &*self.tv;
        let done = match arguments.get("InstanceID") {
            Ok(id) if id != "0" => Err((718, "Invalid InstanceID")),
            _ if service.kind == KINDS[0] => self.renderer.transport(tv, action, &arguments),
            _ if service.kind == KINDS[1] => rendering(tv, action, &arguments),
            _ => connections(action),
        };
        self.renderer.subscribers.look_again();
        match done {
            Ok(values) => {
                let mut inside = format!("<u:{action}Response xmlns:u=\"{}\">", service.kind);
                for (name, value) in values {
                    let _ = write!(inside, "<{name}>{}</{name}>", escaped(&value));
                }
                xml(200, envelope(&format!("{inside}</u:{action}Response>")))
            }
            Err((code, why)) => xml(
                500,
                envelope(&format!(
                    "<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail>\
                     <UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{code}</errorCode>\
                     <errorDescription>{why}</errorDescription></UPnPError></detail></s:Fault>"
                )),
            ),
        }
    }

    fn device(&self) -> String {
        let (model, name) = (self.tv.model(), self.access.surroundings().host_name());
        services::device(&format!("Neutrino {name}"), &model, self.renderer.uuid(&*self.tv))
    }
}

pub(crate) fn answer(site: &Site, request: &Request, url: &Url) -> Response {
    if !site.is_renderer() {
        return error(404);
    }
    let access = &site.access;
    if access.network_level(request) < Level::Write || access.is_foreign_page(&request.headers) {
        return error(403);
    }
    let path = url.path.strip_prefix(PATH).unwrap_or_default();
    let is_read = request.method == "GET" || request.is_head();
    if path == "device.xml" && is_read {
        return xml(200, site.device());
    }
    let (name, what) = path.split_once('/').unwrap_or((path, ""));
    let Some(service) = service(name) else { return error(404) };
    match (what, request.method.as_str()) {
        ("scpd.xml", _) if is_read => xml(200, services::description(service)),
        ("control", "POST") if request.too_large => error(413),
        // a page of a browser cannot send this header without asking first
        ("control", "POST") if request.headers.get("Soapaction").is_empty() => error(400),
        ("control", "POST") => site.control(service, request),
        ("events", "SUBSCRIBE") => site.renderer.subscribers.subscribe(service, request),
        ("events", "UNSUBSCRIBE") => site.renderer.subscribers.unsubscribe(request),
        ("scpd.xml" | "control" | "events", _) => error(405),
        _ => error(404),
    }
}
