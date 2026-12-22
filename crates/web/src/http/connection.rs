use super::message::{Body, Headers, Request, Response, reason};
use super::server::Shared;
use crate::date::Date;
use crate::text::trim;
use rustls::{ServerConnection, StreamOwned};
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write, copy};
use std::net::{IpAddr, Shutdown, TcpStream};
use std::time::{Duration, Instant, SystemTime};

/// So much of a body that is too large is read and thrown away, so that the client reads the answer.
const DRAIN: u64 = 16 << 20;

/// A socket on which reading ends at a deadline as well.
struct Timed {
    tcp: TcpStream,
    idle: Duration,
    deadline: Instant,
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now()).min(self.idle);
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.tcp.set_read_timeout(Some(left))?;
        self.tcp.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

enum Stream {
    Plain(Timed),
    Tls(Box<StreamOwned<ServerConnection, Timed>>),
}

impl Stream {
    fn socket(&mut self) -> &mut Timed {
        match self {
            Self::Plain(socket) => socket,
            Self::Tls(tls) => &mut tls.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self {
            Self::Plain(socket) => socket.read(buf),
            Self::Tls(tls) => tls.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        match self {
            Self::Plain(socket) => socket.write(buf),
            Self::Tls(tls) => tls.write(buf),
        }
    }

    fn flush(&mut self) -> Result<()> {
        match self {
            Self::Plain(_) => Ok(()),
            Self::Tls(tls) => tls.flush(),
        }
    }
}

type Reader = BufReader<Stream>;

/// A request that cannot be read; the connection ends with the answer.
struct Refused(u16);

impl From<Error> for Refused {
    /// Nobody waits for an answer then.
    fn from(_: Error) -> Self {
        Self(0)
    }
}

pub(super) fn serve(tcp: TcpStream, client: IpAddr, shared: &Shared) {
    let limits = &shared.limits;
    let Ok(local) = tcp.local_addr() else { return };
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_write_timeout(Some(limits.idle));
    let socket = Timed { tcp, idle: limits.idle, deadline: Instant::now() + limits.head };
    let stream = match &shared.tls {
        None => Stream::Plain(socket),
        Some(config) => match ServerConnection::new(config.clone()) {
            Ok(tls) => Stream::Tls(Box::new(StreamOwned::new(tls, socket))),
            Err(_) => return,
        },
    };
    let mut reader = BufReader::new(stream);
    while !shared.is_stopping() {
        // a connection may wait as long for the next request as a request may take
        reader.get_mut().socket().deadline = Instant::now() + limits.head;
        let request = match read_request(&mut reader, client, local.ip().to_canonical(), shared) {
            Ok(Some(request)) => request,
            Ok(None) | Err(Refused(0)) => break,
            Err(Refused(status)) => {
                if write_response(reader.get_mut(), Response::new(status), false, true).is_ok() {
                    linger(&mut reader);
                }
                break;
            }
        };
        let is_head = request.request.is_head();
        let close = request.close || !shared.handler.keep_alive(client);
        let response = shared.handler.answer(request.request);
        let written = write_response(reader.get_mut(), response, is_head, close);
        if request.unread && written.is_ok() {
            linger(&mut reader);
        }
        if written.is_err() || close {
            break;
        }
    }
    if let Stream::Tls(tls) = reader.get_mut() {
        tls.conn.send_close_notify();
        let _ = tls.flush();
    }
}

/// Closing with something unread would take the answer away from the client.
fn linger(reader: &mut Reader) {
    let socket = reader.get_mut().socket();
    let _ = socket.tcp.shutdown(Shutdown::Write);
    socket.deadline = Instant::now() + Duration::from_secs(2);
    let _ = copy(&mut (&mut *socket).take(DRAIN), &mut std::io::sink());
}

struct Incoming {
    request: Request,
    close: bool,
    /// Some of the body is still to come.
    unread: bool,
}

/// None at the end of the connection.
fn read_request(
    reader: &mut Reader,
    client: IpAddr,
    local: IpAddr,
    shared: &Shared,
) -> std::result::Result<Option<Incoming>, Refused> {
    let Some(head) = read_head(reader, shared.limits.head_size)? else { return Ok(None) };
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.lines();
    let mut start = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(uri), Some(version), None) = (start.next(), start.next(), start.next(), start.next())
    else {
        return Err(Refused(400));
    };
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-') || uri.is_empty() {
        return Err(Refused(400));
    }
    let is_old = match version {
        "HTTP/1.1" => false,
        "HTTP/1.0" => true,
        _ if version.starts_with("HTTP/") => return Err(Refused(505)),
        _ => return Err(Refused(400)),
    };
    let headers = read_headers(lines)?;
    if !is_old && headers.get("Host").is_empty() {
        return Err(Refused(400));
    }
    let secure = shared.tls.is_some();
    let mut request = Request {
        method: method.into(),
        uri: uri.into(),
        body: Vec::new(),
        too_large: false,
        client,
        local,
        secure,
        headers,
    };
    let connection = request.headers.get("Connection").to_ascii_lowercase();
    let close = is_old || connection.split(',').any(|word| trim(word) == "close");
    let mut unread = false;
    let body = framing(&request.headers)?;
    if body != Framing::Length(0) {
        let limit = shared.handler.body_limit(&request) as u64;
        if request.headers.get("Expect").eq_ignore_ascii_case("100-continue") && !is_old {
            if matches!(body, Framing::Length(len) if len > limit) {
                // it waits for a word before it sends
                request.too_large = true;
                return Ok(Some(Incoming { request, close: true, unread: true }));
            }
            let stream = reader.get_mut();
            stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
            stream.flush()?;
        }
        reader.get_mut().socket().deadline = Instant::now() + shared.limits.body;
        match read_body(reader, body, limit)? {
            Taken::All(bytes) => request.body = bytes,
            Taken::TooLarge { rest } => {
                request.too_large = true;
                unread = rest;
            }
        }
    }
    Ok(Some(Incoming { request, close: close || unread, unread }))
}

/// Everything up to the empty line.
fn read_head(reader: &mut Reader, limit: u64) -> std::result::Result<Option<Vec<u8>>, Refused> {
    let mut head = Vec::new();
    let mut limited = reader.take(limit);
    loop {
        let start = head.len();
        if limited.read_until(b'\n', &mut head)? == 0 || !head.ends_with(b"\n") {
            return match limited.limit() {
                0 if head.contains(&b'\n') => Err(Refused(431)),
                0 => Err(Refused(414)),
                _ => Ok(None),
            };
        }
        if matches!(&head[start..], b"\r\n" | b"\n") {
            // an empty line in front of a request is left over from the one before
            if start == 0 {
                head.clear();
                continue;
            }
            return Ok(Some(head));
        }
    }
}

fn read_headers<'a>(lines: impl Iterator<Item = &'a str>) -> std::result::Result<Headers, Refused> {
    let mut headers = Headers::default();
    for line in lines.take_while(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').ok_or(Refused(400))?;
        let is_token = !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic());
        if !is_token || value.contains(['\0', '\r']) {
            return Err(Refused(400));
        }
        // two different ones mean two different requests, depending on who reads them
        let decides = ["host", "content-length", "transfer-encoding"].iter().any(|n| name.eq_ignore_ascii_case(n));
        if decides && headers.known(name).is_some_and(|known| known != trim(value)) {
            return Err(Refused(400));
        }
        headers.set(name, value);
    }
    Ok(headers)
}

#[derive(PartialEq)]
enum Framing {
    Length(u64),
    Chunked,
}

fn framing(headers: &Headers) -> std::result::Result<Framing, Refused> {
    let (coding, len) = (headers.get("Transfer-Encoding"), headers.get("Content-Length"));
    match (coding, len) {
        ("", "") => Ok(Framing::Length(0)),
        ("", len) if len.bytes().all(|b| b.is_ascii_digit()) => {
            len.parse().map(Framing::Length).map_err(|_| Refused(413))
        }
        (coding, "") if coding.eq_ignore_ascii_case("chunked") => Ok(Framing::Chunked),
        (_, "") => Err(Refused(501)),
        _ => Err(Refused(400)),
    }
}

enum Taken {
    All(Vec<u8>),
    /// `rest`: some of it was not read.
    TooLarge {
        rest: bool,
    },
}

fn read_body(reader: &mut Reader, framing: Framing, limit: u64) -> std::result::Result<Taken, Refused> {
    let mut body = Vec::new();
    let mut total: u64 = 0;
    let mut piece = |reader: &mut Reader, len: u64| -> std::result::Result<bool, Refused> {
        total = total.saturating_add(len);
        if total <= limit {
            let got = reader.take(len).read_to_end(&mut body)? as u64;
            return if got == len { Ok(true) } else { Err(Refused(0)) };
        }
        body = Vec::new();
        if total > DRAIN {
            return Ok(false);
        }
        let got = copy(&mut reader.take(len), &mut std::io::sink())?;
        if got == len { Ok(true) } else { Err(Refused(0)) }
    };
    let complete = match framing {
        Framing::Length(len) => piece(reader, len)?,
        Framing::Chunked => loop {
            let len = chunk_len(&read_line(reader)?)?;
            if len == 0 {
                // the trailers
                while !read_line(reader)?.is_empty() {}
                break true;
            }
            if !piece(reader, len)? {
                break false;
            }
            if !read_line(reader)?.is_empty() {
                return Err(Refused(400));
            }
        },
    };
    Ok(if total <= limit { Taken::All(body) } else { Taken::TooLarge { rest: !complete } })
}

fn read_line(reader: &mut Reader) -> std::result::Result<String, Refused> {
    let mut line = Vec::new();
    reader.take(1024).read_until(b'\n', &mut line)?;
    let line = line.strip_suffix(b"\n").ok_or(Refused(400))?;
    Ok(String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line)).into_owned())
}

fn chunk_len(line: &str) -> std::result::Result<u64, Refused> {
    let digits = trim(line.split(';').next().unwrap_or_default());
    let is_hex = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
    is_hex.then(|| u64::from_str_radix(digits, 16).ok()).flatten().ok_or(Refused(400))
}

fn write_response(stream: &mut Stream, response: Response, is_head: bool, close: bool) -> Result<()> {
    let Response { status, headers, body } = response;
    let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (name, value) in &headers {
        // a line break in a value would begin a header of its own
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        head += &format!("{name}: {value}\r\n");
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    head += &format!("Date: {}\r\n", Date::new(now.as_secs() as i64).http());
    let has_body = !matches!(status, 100..=199 | 204 | 304);
    if has_body {
        head += &format!("Content-Length: {}\r\n", body.len());
    }
    head += if close { "Connection: close\r\n\r\n" } else { "\r\n" };
    let mut out = head.into_bytes();
    if !has_body || is_head {
        stream.write_all(&out)?;
        return stream.flush();
    }
    match body {
        Body::Bytes(bytes) => {
            out.extend_from_slice(&bytes);
            stream.write_all(&out)?;
        }
        Body::File { mut file, start, len } => {
            file.seek(SeekFrom::Start(start))?;
            stream.write_all(&out)?;
            let mut part = file.take(len);
            let sent = match stream {
                // here the kernel copies
                Stream::Plain(socket) => copy(&mut part, &mut socket.tcp)?,
                Stream::Tls(tls) => copy(&mut part, tls)?,
            };
            if sent < len {
                // the file became shorter; the client has to notice
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
    stream.flush()
}
