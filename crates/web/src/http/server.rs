use super::connection;
use super::message::{Request, Response};
use rustix::net::{Shutdown, shutdown};
use rustls::ServerConfig;
use std::collections::HashMap;
use std::io::Result;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{Builder, JoinHandle, sleep};
use std::time::Duration;

/// Who answers the requests. It is called from many threads at a time.
pub trait Handler: Send + Sync + 'static {
    /// The most body it takes for this request, of which only the head is there yet.
    fn body_limit(&self, head: &Request) -> usize;

    fn answer(&self, request: Request) -> Response;

    /// False for a client that gets a new connection for every request.
    fn keep_alive(&self, _client: IpAddr) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub connections: usize,
    pub per_address: usize,
    /// Without a byte from or to the client.
    pub idle: Duration,
    /// For the whole head of a request.
    pub head: Duration,
    /// For the whole body of a request.
    pub body: Duration,
    /// Bytes of the head.
    pub head_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 50,
            per_address: 25,
            idle: Duration::from_secs(60),
            head: Duration::from_secs(60),
            body: Duration::from_secs(300),
            head_size: 32 * 1024,
        }
    }
}

/// Listens on all addresses, IPv6 and IPv4, or on the one that is given.
pub fn listen(address: Option<IpAddr>, port: u16) -> Result<TcpListener> {
    match address {
        Some(address) => TcpListener::bind((address, port)),
        // the second one for a kernel without IPv6
        None => TcpListener::bind((Ipv6Addr::UNSPECIFIED, port))
            .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))),
    }
}

/// A running server. Dropping it closes the connections and waits for their threads.
pub struct Server {
    listener: Arc<TcpListener>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

pub(super) struct Shared {
    pub handler: Arc<dyn Handler>,
    pub tls: Option<Arc<ServerConfig>>,
    pub limits: Limits,
    stopping: AtomicBool,
    open: Mutex<HashMap<u64, (IpAddr, TcpStream)>>,
}

impl Server {
    /// With `tls` it speaks HTTPS.
    pub fn start(
        listener: TcpListener,
        handler: Arc<dyn Handler>,
        tls: Option<Arc<ServerConfig>>,
        limits: Limits,
    ) -> Result<Self> {
        let listener = Arc::new(listener);
        let open = Mutex::default();
        let shared = Arc::new(Shared { handler, tls, limits, stopping: AtomicBool::new(false), open });
        let (of_thread, connections) = (listener.clone(), shared.clone());
        let thread = Builder::new().name("web".into()).spawn(move || accept(&of_thread, &connections))?;
        Ok(Self { listener, shared, thread: Some(thread) })
    }

    pub fn address(&self) -> Result<SocketAddr> {
        self.listener.local_addr()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        // this wakes a thread that waits in accept
        let _ = shutdown(&*self.listener, Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Shared {
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    fn open(&self) -> MutexGuard<'_, HashMap<u64, (IpAddr, TcpStream)>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the connection in, unless there are too many.
    fn admit(&self, id: u64, client: IpAddr, stream: &TcpStream) -> bool {
        let mut open = self.open();
        let same = open.values().filter(|(address, _)| *address == client).count();
        if open.len() >= self.limits.connections || same >= self.limits.per_address {
            return false;
        }
        let Ok(copy) = stream.try_clone() else { return false };
        open.insert(id, (client, copy));
        true
    }
}

fn accept(listener: &TcpListener, shared: &Arc<Shared>) {
    let mut threads: Vec<JoinHandle<()>> = Vec::new();
    for id in 0.. {
        let accepted = listener.accept();
        if shared.is_stopping() {
            break;
        }
        threads.retain(|thread| !thread.is_finished());
        let Ok((stream, peer)) = accepted else {
            // out of files, perhaps: it gets better when others close
            sleep(Duration::from_millis(100));
            continue;
        };
        let client = peer.ip().to_canonical();
        if !shared.admit(id, client, &stream) {
            continue;
        }
        let of_thread = shared.clone();
        let started = Builder::new().name("web client".into()).spawn(move || {
            connection::serve(stream, client, &of_thread);
            of_thread.open().remove(&id);
        });
        match started {
            Ok(thread) => threads.push(thread),
            Err(_) => drop(shared.open().remove(&id)),
        }
    }
    for (_, stream) in shared.open().values() {
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
    threads.into_iter().for_each(|thread| drop(thread.join()));
}
