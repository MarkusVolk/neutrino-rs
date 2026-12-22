use super::*;
use crate::cert::{Certificates, Names};
use crate::testdir::TestDir;
use rustls::ServerConfig;
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{
    AlgorithmIdentifier, CertificateDer, InvalidSignature, SignatureVerificationAlgorithm, alg_id,
};
use rustls::{ClientConfig, ClientConnection, RootCertStore, SignatureScheme, StreamOwned};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// Says what came in; takes 100 bytes of body.
struct Echo;

impl Handler for Echo {
    fn body_limit(&self, _: &Request) -> usize {
        100
    }

    fn answer(&self, request: Request) -> Response {
        if request.uri == "/file" {
            let dir = TestDir::new();
            let file = std::fs::File::open(dir.write("f", vec![b'x'; 300_000])).unwrap();
            let mut response = Response::new(200);
            response.body = Body::File { file, start: 1, len: 299_999 };
            return response;
        }
        let Request { method, uri, body, too_large, client, secure, .. } = request;
        let body = String::from_utf8(body).unwrap();
        Response::new(200)
            .with("X-Test", "a\r\nX-Other: b")
            .body(format!("{method} {uri} [{body}] {too_large} {client} {secure}"))
    }
}

fn server(tls: Option<Arc<ServerConfig>>, limits: Limits) -> (Server, SocketAddr) {
    let server = Server::start(listen(Some(HOME), 0).unwrap(), Arc::new(Echo), tls, limits).unwrap();
    let address = server.address().unwrap();
    (server, address)
}

/// Sends that and reads until the server closes.
fn talk(address: SocketAddr, text: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(text.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8(answer).unwrap()
}

#[test]
fn requests_and_answers() {
    let (_server, address) = server(None, Limits::default());
    let two = "GET /a HTTP/1.1\r\nHost: x\r\n\r\nPOST /b HTTP/1.1\r\nhost:x\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";
    let answer = talk(address, two);
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\nX-Test: aX-Other: b\r\nDate: "), "{answer}");
    assert!(answer.contains("GET /a [] false 127.0.0.1 false") && answer.contains("POST /b [abc] false"));
    assert_eq!(answer.matches("Connection: close").count(), 1);

    let head = talk(address, "HEAD / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert!(head.contains("Content-Length: 31\r\n") && head.ends_with("\r\n\r\n"), "{head}");
    assert!(talk(address, "GET / HTTP/1.0\r\n\r\n").contains("Connection: close"));
    let chunked = "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
                   3\r\nabc\r\n2;x=y\r\nde\r\n0\r\nT: 1\r\n\r\n";
    assert!(talk(address, chunked).contains("[abcde]"));
    let waits = "POST / HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 1\r\nConnection: close\r\n\r\na";
    assert!(talk(address, waits).starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200"));
    let file = talk(address, "GET /file HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    assert_eq!(file.split_once("\r\n\r\n").unwrap().1.len(), 299_999);
}

#[test]
fn too_much_body() {
    let (_server, address) = server(None, Limits::default());
    let long = "x".repeat(101);
    let post = |rest: &str| talk(address, &format!("POST / HTTP/1.1\r\nHost: x\r\n{rest}"));
    // the connection goes on behind a body that was read
    let answer =
        post(&format!("Content-Length: 101\r\n\r\n{long}GET /2 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"));
    assert!(answer.contains("POST / [] true") && answer.contains("GET /2 [] false"), "{answer}");
    let chunked = format!(
        "Connection: close\r\nTransfer-Encoding: chunked\r\n\r\n40\r\n{0}\r\n40\r\n{0}\r\n0\r\n\r\n",
        "x".repeat(64)
    );
    assert!(post(&chunked).contains("[] true"));
    assert!(post("Content-Length: 99999999999\r\n\r\n").contains("[] true"));
    assert!(post("Content-Length: 101\r\nExpect: 100-continue\r\n\r\n").starts_with("HTTP/1.1 200"));
}

#[test]
fn what_is_no_request() {
    let (_server, address) = server(None, Limits::default());
    let status = |text: &str| talk(address, text).get(9..12).unwrap_or_default().to_owned();
    for bad in [
        "GET /\r\n\r\n",
        "GET / x HTTP/1.1\r\nHost: x\r\n\r\n",
        "G@T / HTTP/1.1\r\nHost: x\r\n\r\n",
        "GET / HTTP/1.1\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\nHost: y\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: x\r\n folded\r\n\r\n",
        "GET / HTTP/1.1\r\nHost : x\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
        "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: +1\r\n\r\na",
        "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\nx\r\n",
        "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nabc\r\n0\r\n\r\n",
    ] {
        assert_eq!(status(bad), "400", "{bad}");
    }
    assert_eq!(status("GET / HTTP/2.0\r\nHost: x\r\n\r\n"), "505");
    assert_eq!(status("POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n"), "501");
    assert_eq!(status(&format!("GET /{}", "x".repeat(32 * 1024 - 5))), "414");
    let long = "x".repeat(32 * 1024 - 28);
    assert_eq!(status(&format!("GET / HTTP/1.1\r\nHost: x\r\nX: {long}")), "431");
}

#[test]
fn slow_and_too_many_clients() {
    let short = Duration::from_millis(200);
    let limits = Limits { per_address: 2, idle: Duration::from_secs(5), head: short, ..Limits::default() };
    let (running, address) = server(None, limits);
    let started = Instant::now();
    assert_eq!(talk(address, "GET / HTTP/1.1\r\n"), "");
    assert!(started.elapsed() < Duration::from_secs(4));

    let limits = Limits { per_address: 2, ..Limits::default() };
    drop(running);
    let (running, address) = server(None, limits);
    let held = [TcpStream::connect(address).unwrap(), TcpStream::connect(address).unwrap()];
    let request = "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
    assert_eq!(talk(address, request), "");
    drop(held);
    let is_served = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        !talk(address, request).is_empty()
    });
    assert!(is_served);
    // a connection that waits does not hold up the end
    let _waiting = TcpStream::connect(address).unwrap();
    let started = Instant::now();
    drop(running);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(TcpStream::connect(address).is_err());
}

#[derive(Debug)]
struct Verify;

impl SignatureVerificationAlgorithm for Verify {
    fn verify_signature(&self, key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), InvalidSignature> {
        use p256::ecdsa::signature::Verifier;
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(key).map_err(|_| InvalidSignature)?;
        let signature = p256::ecdsa::DerSignature::try_from(signature).map_err(|_| InvalidSignature)?;
        key.verify(message, &signature).map_err(|_| InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_P256
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_SHA256
    }
}

/// A client that trusts this authority, with one of the ciphers.
fn client(authority: &str, cipher: usize) -> Arc<ClientConfig> {
    let base = crate::tls::provider();
    let algorithms =
        WebPkiSupportedAlgorithms { all: &[&Verify], mapping: &[(SignatureScheme::ECDSA_NISTP256_SHA256, &[&Verify])] };
    let cipher_suites = vec![base.cipher_suites[cipher]];
    let provider = CryptoProvider { cipher_suites, signature_verification_algorithms: algorithms, ..base };
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from_pem_slice(authority.as_bytes()).unwrap()).unwrap();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap();
    Arc::new(config.with_root_certificates(roots).with_no_client_auth())
}

#[test]
fn https_with_the_own_authority() {
    let dir = TestDir::new();
    let certs = Certificates::new(dir.path());
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    let names = Names { host: "box".into(), addresses: Vec::new() };
    let pair = certs.server(&names, now).unwrap();
    let tls = crate::tls::server_config(&pair.key, &pair.chain).unwrap();
    let limits = Limits { head: Duration::from_secs(1), ..Limits::default() };
    let (_server, address) = server(Some(tls), limits);
    let authority = certs.authority().unwrap();
    let get = |config: Arc<ClientConfig>, name: &str| {
        let connection = ClientConnection::new(config, name.to_owned().try_into().unwrap()).unwrap();
        let mut stream = StreamOwned::new(connection, TcpStream::connect(address).unwrap());
        stream.write_all(
            b"GET /a HTTP/1.1\r\nHost: x\r\n\r\nGET /file HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        )?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).map(|_| answer)
    };
    for (cipher, name) in [(0, "127.0.0.1"), (1, "box.local"), (0, "localhost")] {
        let answer = get(client(&authority, cipher), name).unwrap();
        assert!(answer.contains("GET /a [] false 127.0.0.1 true"));
        assert_eq!(answer.rsplit("\r\n\r\n").next().unwrap().len(), 299_999);
    }
    assert!(get(client(&authority, 0), "other").is_err());
    let other = Certificates::new(dir.path().join("other"));
    other.server(&names, now).unwrap();
    assert!(get(client(&other.authority().unwrap(), 0), "box").is_err());
    // plain HTTP on this port gets nothing
    assert!(!talk(address, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").contains("HTTP"));
}
