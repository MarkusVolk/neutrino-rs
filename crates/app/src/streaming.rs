//! Sends channels to other devices, as a transport stream over HTTP. Who opens the port knows the address already, so
//! nothing here can change anything on the box.

use crate::tuner;
use nn_dvb::psi::Pmt;
use nn_dvb::ts::{PACKET, PacketReader};
use nn_dvb::watch::PmtWatch;
use nn_dvb::{ChannelId, Lists, TunerId, zap};
use nn_record::source::Read as Got;
use nn_record::streams::{DOLBY, OTHERS, STANDARD, Selection};
use nn_record::{Source, tables};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

/// How long a client may take to say what it wants.
const PATIENCE: Duration = Duration::from_secs(5);
/// Clients that have not said it yet; more are sent away.
const MOST_WAITING: usize = 16;
/// Of what waits for a slow client. The system may give less.
const BEHIND: usize = 2 << 20;
/// How long a reading may take, so that the thread can end.
const PAUSE: Duration = Duration::from_millis(100);
/// How often the tables come. Players want them at the start.
const TABLES: Duration = Duration::from_millis(200);
/// Of the demux, which bridges some seconds of a busy box.
const BUFFER: usize = 2048 * PACKET;

const HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nConnection: close\r\n\r\n";
const BUSY: &str = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const UNKNOWN: &str = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// What a client asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// What is on.
    Current,
    Channel(ChannelId),
    /// As other boxes name them: without the place, which comes in tenths of a degree.
    Reference(u64, i16),
}

impl Wanted {
    /// From the first line of a request.
    fn parse(line: &str) -> Option<Self> {
        let path = line.strip_prefix("GET /")?.split_whitespace().next().unwrap_or_default();
        let number = |text: &str| u64::from_str_radix(text, 16).ok();
        if let Some((_, id)) = path.split_once("id=") {
            let end = id.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(id.len());
            return number(&id[..end]).map(|id| Self::Channel(ChannelId(id)));
        }
        let path = path.replace("%3a", ":").replace("%3A", ":");
        let parts: Vec<&str> = path.split(':').collect();
        let [_, "0", _, service, stream, network, place, ..] = parts[..] else { return Some(Self::Current) };
        let [service, stream, network] = [service, stream, network].map(|text| number(text).filter(|&n| n <= 0xffff));
        let id = stream? << 32 | network? << 16 | service?;
        Some(Self::Reference(id, (number(place)? >> 16) as i16))
    }

    pub fn find(self, lists: &Lists, current: Option<ChannelId>) -> Option<ChannelId> {
        match self {
            Self::Current => current,
            Self::Channel(id) => lists.channel(id).map(|channel| channel.id),
            Self::Reference(id, place) => {
                let same = || lists.channels.values().filter(move |c| !c.id.is_web() && c.id.without_place() == id);
                same().find(|c| c.position == place).or_else(|| same().next()).map(|c| c.id)
            }
        }
    }
}

pub enum News {
    Asked(TcpStream, Wanted),
    /// Nobody reads the stream with this number any more.
    Empty(u64),
}

/// Listens until it is dropped.
pub struct Server {
    port: u16,
    end: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(port: u16, tell: impl Fn(News) + Clone + Send + 'static) -> io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        let port = listener.local_addr()?.port();
        let end = Arc::new(AtomicBool::new(false));
        let (ended, waiting) = (end.clone(), Arc::new(AtomicUsize::new(0)));
        let work = move || {
            for client in listener.incoming() {
                if ended.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(client) = client else {
                    // no more files, for example
                    std::thread::sleep(PAUSE);
                    continue;
                };
                if waiting.fetch_add(1, Ordering::Relaxed) >= MOST_WAITING {
                    waiting.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let (tell, left) = (tell.clone(), waiting.clone());
                let listen = move || {
                    let mut client = client;
                    let wanted = request(&mut client);
                    left.fetch_sub(1, Ordering::Relaxed);
                    if let Some(wanted) = wanted {
                        tell(News::Asked(client, wanted));
                    }
                };
                if Builder::new().name("stream request".into()).spawn(listen).is_err() {
                    waiting.fetch_sub(1, Ordering::Relaxed);
                }
            }
        };
        let thread = Builder::new().name("streaming".into()).spawn(work)?;
        Ok(Self { port, end, thread: Some(thread) })
    }

    #[cfg(test)]
    fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.end.store(true, Ordering::Relaxed);
        // wakes it up
        if TcpStream::connect(("127.0.0.1", self.port)).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

/// Reads the head of a request; None if it is none, or takes too long.
fn request(client: &mut TcpStream) -> Option<Wanted> {
    let end = Instant::now() + PATIENCE;
    let mut head = Vec::new();
    let mut part = [0; 512];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < 8192 {
        let left = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?;
        client.set_read_timeout(Some(left)).ok()?;
        match client.read(&mut part) {
            Ok(0) => break,
            Ok(length) => head.extend_from_slice(&part[..length]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            // simple programs send but one line and wait
            Err(_) if head.contains(&b'\n') => break,
            Err(_) => return None,
        }
    }
    Wanted::parse(String::from_utf8_lossy(&head).lines().next()?)
}

/// A client that gets a stream.
struct Client {
    socket: TcpStream,
    /// The rest of what it has got only in part.
    rest: Vec<u8>,
    drops: bool,
}

impl Client {
    fn new(mut socket: TcpStream) -> io::Result<Self> {
        socket.set_write_timeout(Some(PATIENCE))?;
        socket.write_all(HEAD.as_bytes())?;
        // more than the usual limit, where that is allowed
        let _ = rustix::net::sockopt::set_socket_send_buffer_size_force(&socket, BEHIND)
            .or_else(|_| rustix::net::sockopt::set_socket_send_buffer_size(&socket, BEHIND));
        socket.set_nonblocking(true)?;
        Ok(Self { socket, rest: Vec::new(), drops: false })
    }

    /// Whole packets, or none of them. An error means that the client is gone.
    fn send(&mut self, packets: &[u8]) -> io::Result<()> {
        if self.socket.peek(&mut [0]).is_ok_and(|length| length == 0) {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        let rest = std::mem::take(&mut self.rest);
        let sent = self.write(&rest)?;
        if sent < rest.len() {
            self.rest = rest[sent..].to_vec();
            if !std::mem::replace(&mut self.drops, true) {
                println!("[stream] a client does not keep up");
            }
            return Ok(());
        }
        self.drops = false;
        let sent = self.write(packets)?;
        // what it has got no part of is left out
        let begun = sent.next_multiple_of(PACKET).min(packets.len());
        self.rest = packets[sent..begun].to_vec();
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut sent = 0;
        while sent < bytes.len() {
            match self.socket.write(&bytes[sent..]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(length) => sent += length,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(sent)
    }
}

#[derive(Default)]
struct Clients(Mutex<Vec<Client>>);

impl Clients {
    fn lock(&self) -> MutexGuard<'_, Vec<Client>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, packets: &[u8]) {
        self.lock().retain_mut(|client| client.send(packets).is_ok());
    }
}

/// The streams of a channel that are sent, and their tables.
fn contents(pmt: &Pmt) -> (Vec<u16>, Vec<u8>) {
    let all = Selection { audio: STANDARD | OTHERS | DOLBY, teletext: true, subtitles: true };
    let pids = all.pids(pmt);
    let streams: Vec<_> = pmt.streams.iter().filter(|stream| pids.contains(&stream.pid)).cloned().collect();
    let mut tables = tables(&streams, pmt.pcr);
    // what only fills them up is of use in files alone
    let is_filled = |packet: &[u8; PACKET]| packet[1] & 0x1f != 0x1f || packet[2] != 0xff;
    let length = tables.as_chunks::<PACKET>().0.iter().take_while(|packet| is_filled(packet)).count() * PACKET;
    tables.truncate(length);
    (pids, tables)
}

/// Counts the packets of the tables on, as they come again and again.
fn count(tables: &mut [u8]) {
    let mut each: BTreeMap<[u8; 2], u8> = BTreeMap::new();
    for packet in tables.as_chunks::<PACKET>().0 {
        *each.entry([packet[1] & 0x1f, packet[2]]).or_default() += 1;
    }
    for packet in tables.as_chunks_mut::<PACKET>().0 {
        let packets = each[&[packet[1] & 0x1f, packet[2]]];
        packet[3] = packet[3] & 0xf0 | packet[3].wrapping_add(packets) & 0xf;
    }
}

/// Reads one channel for all who want it, until it is dropped.
struct Sending {
    end: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    _watch: Option<PmtWatch>,
}

impl Sending {
    fn start(
        mut source: Box<dyn Source>,
        pmt: &Pmt,
        changes: Receiver<Pmt>,
        clients: Arc<Clients>,
        empty: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (pids, mut tables) = contents(pmt);
        source.set_pids(&pids)?;
        let end = Arc::new(AtomicBool::new(false));
        let ended = end.clone();
        let work = move || {
            let mut buffer = vec![0; 512 * PACKET];
            let (mut next, mut was_empty) = (Instant::now(), false);
            while !ended.load(Ordering::Relaxed) {
                if let Some(pmt) = changes.try_iter().last() {
                    let pids;
                    (pids, tables) = contents(&pmt);
                    if let Err(e) = source.set_pids(&pids) {
                        eprintln!("[stream] {e}");
                    }
                }
                match source.read(&mut buffer, PAUSE) {
                    Ok(Got::Data(length)) => {
                        if next <= Instant::now() {
                            next = Instant::now() + TABLES;
                            clients.send(&tables);
                            count(&mut tables);
                        }
                        clients.send(&buffer[..length]);
                    }
                    // finds out who is gone
                    Ok(Got::None | Got::Lost) => clients.send(&[]),
                    Ok(Got::End) => break,
                    Err(e) => {
                        eprintln!("[stream] {e}");
                        break;
                    }
                }
                let is_empty = clients.lock().is_empty();
                if is_empty && !was_empty {
                    empty();
                }
                was_empty = is_empty;
            }
            clients.lock().clear();
            empty();
        };
        let thread = Builder::new().name("stream".into()).spawn(work)?;
        Ok(Self { end, thread: Some(thread), _watch: None })
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.end.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Stream {
    /// As the tuner counts.
    serial: u64,
    /// Until the tuner is there.
    waiting: Vec<TcpStream>,
    clients: Arc<Clients>,
    sending: Option<Sending>,
}

/// A program that makes a transport stream of a web channel, for one client.
struct Relay(Child);

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// All that is sent now.
#[derive(Default)]
pub struct Streams {
    running: BTreeMap<ChannelId, Stream>,
    relays: Vec<Relay>,
}

pub fn refuse(mut client: TcpStream) {
    say(&mut client, UNKNOWN);
}

fn say(client: &mut TcpStream, what: &str) {
    let _ = client.set_write_timeout(Some(PAUSE));
    let _ = client.write_all(what.as_bytes());
}

impl Streams {
    /// Also while the first one waits for its tuner.
    pub fn is_on(&mut self) -> bool {
        self.relays.retain_mut(|relay| matches!(relay.0.try_wait(), Ok(None)));
        !self.running.is_empty() || !self.relays.is_empty()
    }

    /// Gives the client back if a tuner is needed first, see `begin`.
    pub fn join(&mut self, channel: ChannelId, client: TcpStream) -> Option<TcpStream> {
        let Some(stream) = self.running.get_mut(&channel) else { return Some(client) };
        if stream.sending.is_none() {
            stream.waiting.push(client);
        } else if let Ok(client) = Client::new(client) {
            stream.clients.lock().push(client);
        }
        None
    }

    /// The tuner was asked for with this number.
    pub fn begin(&mut self, channel: ChannelId, serial: u64, client: TcpStream) {
        let stream = Stream { serial, waiting: vec![client], clients: Arc::default(), sending: None };
        self.running.insert(channel, stream);
    }

    pub fn is_wanted(&self, channel: ChannelId, serial: u64) -> bool {
        self.running.get(&channel).is_some_and(|stream| stream.serial == serial)
    }

    pub fn tuned(
        &mut self,
        channel: ChannelId,
        tuner: TunerId,
        zap::Tuned { pmt, pmt_pid, .. }: zap::Tuned,
        tell: impl Fn(News) + Send + 'static,
    ) -> io::Result<()> {
        let Some(stream) = self.running.get_mut(&channel) else { return Ok(()) };
        let demux = tuner::demux(tuner);
        let source = PacketReader::open(demux, BUFFER).map_err(io::Error::other)?;
        let clients = stream.waiting.drain(..).filter_map(|client| Client::new(client).ok()).collect();
        *stream.clients.lock() = clients;
        let (changed, changes) = mpsc::channel();
        let serial = stream.serial;
        let empty = move || tell(News::Empty(serial));
        let mut sending = Sending::start(Box::new(source), &pmt, changes, stream.clients.clone(), empty)?;
        let changed = move |pmt| drop(changed.send(pmt));
        let watch = PmtWatch::start(demux, pmt_pid, pmt, changed);
        sending._watch = watch.inspect_err(|e| eprintln!("[stream] changes are not seen: {e}")).ok();
        stream.sending = Some(sending);
        Ok(())
    }

    /// There is no tuner for it, or no longer. The number is for its release.
    pub fn end(&mut self, channel: ChannelId) -> Option<u64> {
        let stream = self.running.remove(&channel)?;
        stream.waiting.into_iter().for_each(|mut client| say(&mut client, BUSY));
        Some(stream.serial)
    }

    /// Somebody may have come since the thread said so. The number is for the release of the tuner.
    pub fn end_if_empty(&mut self, serial: u64) -> Option<u64> {
        let is_empty = |stream: &Stream| stream.serial == serial && stream.clients.lock().is_empty();
        let channel = *self.running.iter().find(|(_, stream)| is_empty(stream))?.0;
        self.end(channel)
    }

    /// The tuners are gone.
    pub fn end_tuned(&mut self) {
        self.running.clear();
    }

    /// Web channels need no tuner. The program ends with its client.
    pub fn relay(&mut self, address: &str, mut client: TcpStream) -> io::Result<()> {
        if !["http://", "https://", "rtsp://", "rtp://", "udp://"].iter().any(|start| address.starts_with(start)) {
            say(&mut client, UNKNOWN);
            return Ok(());
        }
        client.set_write_timeout(None)?;
        client.write_all(HEAD.as_bytes())?;
        let mut command = Command::new("ffmpeg");
        command.args(["-nostdin", "-loglevel", "error", "-i", address]);
        command.args(["-map", "0:v:0?", "-map", "0:a?", "-c", "copy", "-f", "mpegts", "pipe:1"]);
        let output = Stdio::from(std::os::fd::OwnedFd::from(client));
        self.relays.push(Relay(command.stdin(Stdio::null()).stdout(output).spawn()?));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
