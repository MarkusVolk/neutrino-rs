//! The certificate authority of the box and the certificate of its HTTPS server.
//! Files: docs/contracts/files.md, section 1.13; the old program reads them as well.

use crate::date::{Date, moment};
use crate::der::{self, Value, Values, bits, sequence, tlv};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{DerSignature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Error, Result};
use std::net::IpAddr;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;

const DAY: i64 = 86400;
const CA_DAYS: i64 = 3650;
/// Browsers take no longer for a server certificate, whoever issued it.
const SERVER_DAYS: i64 = 397;
const RENEW_DAYS: i64 = 30;

const EC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const ORGANIZATION: &[u8] = &[0x55, 0x04, 0x0a];
const SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
/// Last byte of the extensions, all below 2.5.29.
const SUBJECT_KEY: u8 = 14;
const KEY_USAGE: u8 = 15;
const OTHER_NAMES: u8 = 17;
const CONSTRAINTS: u8 = 19;
const AUTHORITY_KEY: u8 = 35;
const EXTENDED_USAGE: u8 = 37;

/// The directory with the certificates.
pub struct Certificates {
    dir: PathBuf,
}

/// What the certificate of the server is for.
pub struct Names {
    pub host: String,
    pub addresses: Vec<IpAddr>,
}

impl Names {
    /// The alternative names as they stand in `server.names`: the order counts there.
    fn list(&self) -> Vec<String> {
        let link_local = |a: &IpAddr| matches!(a, IpAddr::V6(v6) if v6.is_unicast_link_local());
        // a link-local address needs a zone, which no URL of a phone has
        let given = self.addresses.iter().filter(|a| !link_local(a)).map(IpAddr::to_string);
        let addresses: BTreeSet<String> = given.chain(["127.0.0.1".into(), "::1".into()]).collect();
        let host = &self.host;
        let names = [format!("DNS:{host}"), format!("DNS:{host}.local"), "DNS:localhost".into()];
        names.into_iter().chain(addresses.iter().map(|a| format!("IP:{a}"))).collect()
    }
}

/// Both as PEM.
pub struct Pair {
    pub key: String,
    pub chain: String,
}

impl Certificates {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Key and chain of the server, new ones if there are none, if they end soon or if the names changed.
    pub fn server(&self, names: &Names, now: i64) -> Result<Pair> {
        self.ready()?;
        let (key, cert) = (self.read("ca.key"), self.read("ca.crt"));
        let known = Authority::read(&key, &cert).filter(|_| !is_ending(&cert, now));
        let is_new = known.is_none();
        let authority = known.map_or_else(|| self.make_authority(names, now), Ok)?;
        let list = names.list().join(",");
        let (mut key, mut cert) = (self.read("server.key"), self.read("server.crt"));
        let usable = SigningKey::from_pkcs8_der(&key_of(&key)).is_ok();
        if is_new || !usable || self.read("server.names") != list || is_ending(&cert, now) {
            (key, cert) = self.make_server(&authority, names, now)?;
        }
        Ok(Pair { key, chain: cert + &authority.pem })
    }

    /// A new authority and a new certificate; devices have to trust it anew.
    pub fn renew(&self, names: &Names, now: i64) -> Result<Pair> {
        self.ready()?;
        let authority = self.make_authority(names, now)?;
        let (key, cert) = self.make_server(&authority, names, now)?;
        Ok(Pair { key, chain: cert + &authority.pem })
    }

    /// The certificate of the authority as PEM, for devices to trust it.
    pub fn authority(&self) -> Option<String> {
        Some(self.read("ca.crt")).filter(|pem| !pem.is_empty())
    }

    /// Its SHA-256 as people compare it.
    pub fn fingerprint(&self) -> Option<String> {
        let der = CertificateDer::from_pem_slice(self.authority()?.as_bytes()).ok()?;
        let bytes = Sha256::digest(&der);
        Some(bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"))
    }

    fn ready(&self) -> Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn write(&self, name: &str, text: &str) -> Result<()> {
        nn_config::write(&self.dir.join(name), text.as_bytes(), 0o600)
    }

    fn make_authority(&self, names: &Names, now: i64) -> Result<Authority> {
        let key = crate::tls::new_key()?;
        let subject = name(&format!("Neutrino {} CA", names.host));
        let key_id = key_id(&key);
        let extensions = [
            // an authority for servers only, not for further ones
            extension(CONSTRAINTS, true, &sequence(&[&[0x01, 1, 0xff], &[der::INTEGER, 1, 0]])),
            // signs certificates and lists of revoked ones
            extension(KEY_USAGE, true, &[der::BITS, 2, 1, 0x06]),
            extension(SUBJECT_KEY, false, &tlv(der::OCTETS, &[&key_id])),
        ];
        let der = certificate(&key, &subject, CA_DAYS, now, &extensions, &SigningKey::from(&key), &subject)?;
        let (key_pem, pem) = (pem_of_key(&key)?, pem("CERTIFICATE", &der));
        // the certificate of the server ends with the old one, also if this is broken off
        self.write("server.names", "")?;
        self.write("ca.key", &key_pem)?;
        self.write("ca.crt", &pem)?;
        Ok(Authority { key: key.into(), subject, key_id: key_id.to_vec(), pem })
    }

    fn make_server(&self, authority: &Authority, names: &Names, now: i64) -> Result<(String, String)> {
        let key = crate::tls::new_key()?;
        let list = names.list();
        let alternatives: Vec<u8> = list.iter().flat_map(|name| alternative(name)).collect();
        let extensions = [
            extension(CONSTRAINTS, true, &sequence(&[])),
            // signs handshakes
            extension(KEY_USAGE, true, &[der::BITS, 2, 7, 0x80]),
            extension(EXTENDED_USAGE, false, &sequence(&[&tlv(der::OID, &[SERVER_AUTH])])),
            extension(SUBJECT_KEY, false, &tlv(der::OCTETS, &[&key_id(&key)])),
            extension(AUTHORITY_KEY, false, &sequence(&[&tlv(0x80, &[&authority.key_id])])),
            extension(OTHER_NAMES, false, &sequence(&[&alternatives])),
        ];
        let subject = name(&names.host);
        let der = certificate(&key, &subject, SERVER_DAYS, now, &extensions, &authority.key, &authority.subject)?;
        let (key, cert) = (pem_of_key(&key)?, pem("CERTIFICATE", &der));
        self.write("server.key", &key)?;
        self.write("server.crt", &cert)?;
        // last, so that a broken off attempt is made again
        self.write("server.names", &list.join(","))?;
        Ok((key, cert))
    }
}

struct Authority {
    key: SigningKey,
    /// Its name in DER, as it stands in the certificate.
    subject: Vec<u8>,
    key_id: Vec<u8>,
    pem: String,
}

impl Authority {
    /// One without a usable key or a readable certificate is none, nor one where the two do not belong together.
    fn read(key: &str, pem: &str) -> Option<Self> {
        let key = SigningKey::from_pkcs8_der(&key_of(key)).ok()?;
        let der = CertificateDer::from_pem_slice(pem.as_bytes()).ok()?;
        let cert = Read::new(&der)?;
        let point = key.verifying_key().to_encoded_point(false);
        if !cert.public_key.ends_with(point.as_bytes()) {
            return None;
        }
        Some(Self { key, subject: cert.subject.to_vec(), key_id: cert.key_id()?.to_vec(), pem: pem.into() })
    }
}

/// The parts of a certificate that are of use here.
struct Read<'a> {
    not_after: i64,
    subject: &'a [u8],
    public_key: &'a [u8],
    extensions: Option<Value<'a>>,
}

impl<'a> Read<'a> {
    fn new(der: &'a [u8]) -> Option<Self> {
        let whole = Values(der).next()?;
        let mut parts = whole.inside().next()?.inside().peekable();
        // the version, left out in the first one
        parts.next_if(|part| part.tag == 0xa0);
        let (_serial, _algorithm, _issuer) = (parts.next()?, parts.next()?, parts.next()?);
        let not_after = parse_time(&parts.next()?.inside().nth(1)?)?;
        let (subject, public_key) = (parts.next()?.raw, parts.next()?.raw);
        Some(Self { not_after, subject, public_key, extensions: parts.find(|part| part.tag == 0xa3) })
    }

    fn key_id(&self) -> Option<&'a [u8]> {
        let mut extensions = self.extensions?.inside().next()?.inside();
        let found =
            extensions.find(|e| e.inside().next().is_some_and(|oid| oid.content == [0x55, 0x1d, SUBJECT_KEY]))?;
        Some(Values(found.inside().last()?.content).next()?.content)
    }
}

fn parse_time(time: &Value) -> Option<i64> {
    let text = std::str::from_utf8(time.content).ok()?.strip_suffix('Z')?;
    let (year, rest) = match time.tag {
        der::UTC_TIME => (text.get(..2)?.parse().ok().map(|y: i64| if y < 50 { y + 2000 } else { y + 1900 })?, 2),
        _ => (text.get(..4)?.parse().ok()?, 4),
    };
    let two = |at: usize| text.get(rest + at..rest + at + 2)?.parse::<i64>().ok();
    let month = two(0).filter(|month| (1..=12).contains(month))?;
    Some(moment(year, month, two(2)?, two(4)? * 3600 + two(6)? * 60 + two(8)?))
}

/// True as well for what cannot be read.
fn is_ending(pem: &str, now: i64) -> bool {
    let der = CertificateDer::from_pem_slice(pem.as_bytes()).ok();
    der.and_then(|der| Read::new(&der).map(|cert| cert.not_after)).is_none_or(|end| end - now < RENEW_DAYS * DAY)
}

fn key_of(pem: &str) -> Vec<u8> {
    PrivateKeyDer::from_pem_slice(pem.as_bytes()).map(|key| key.secret_der().to_vec()).unwrap_or_default()
}

fn pem_of_key(key: &p256::SecretKey) -> Result<String> {
    Ok(pem("PRIVATE KEY", key.to_pkcs8_der().map_err(|_| Error::other("no key"))?.as_bytes()))
}

fn pem(what: &str, der: &[u8]) -> String {
    let text = BASE64.encode(der);
    let lines: Vec<&str> = (0..text.len()).step_by(64).map(|at| &text[at..text.len().min(at + 64)]).collect();
    format!("-----BEGIN {what}-----\n{}\n-----END {what}-----\n", lines.join("\n"))
}

fn certificate(
    key: &p256::SecretKey,
    subject: &[u8],
    days: i64,
    now: i64,
    extensions: &[Vec<u8>],
    signer: &SigningKey,
    issuer: &[u8],
) -> Result<Vec<u8>> {
    let mut serial = crate::random::bytes::<16>()?;
    // positive and never shorter
    serial[0] = serial[0] & 0x7f | 0x40;
    let algorithm = sequence(&[&tlv(der::OID, &[ECDSA_SHA256])]);
    let point = key.public_key().to_encoded_point(false);
    let public_key =
        sequence(&[&sequence(&[&tlv(der::OID, &[EC_KEY]), &tlv(der::OID, &[P256])]), &bits(point.as_bytes())]);
    let content = sequence(&[
        &tlv(0xa0, &[&[der::INTEGER, 1, 2]]),
        &tlv(der::INTEGER, &[&serial]),
        &algorithm,
        issuer,
        // an hour back, for clocks that differ
        &sequence(&[&time(now - 3600), &time(now + days * DAY)]),
        subject,
        &public_key,
        &tlv(0xa3, &[&sequence(&extensions.iter().map(Vec::as_slice).collect::<Vec<_>>())]),
    ]);
    let signature: DerSignature = signer.try_sign(&content).map_err(|_| Error::other("not signed"))?;
    Ok(sequence(&[&content, &algorithm, &bits(signature.as_bytes())]))
}

fn time(at: i64) -> Vec<u8> {
    let Date { year, month, day, hour, minute, second, .. } = Date::new(at);
    let rest = format!("{month:02}{day:02}{hour:02}{minute:02}{second:02}Z");
    match year {
        1950..=2049 => tlv(der::UTC_TIME, &[format!("{:02}{rest}", year % 100).as_bytes()]),
        _ => tlv(der::TIME, &[format!("{year:04}{rest}").as_bytes()]),
    }
}

fn name(common: &str) -> Vec<u8> {
    let part = |oid: &[u8], text: &str| {
        let text = tlv(der::UTF8, &[text.as_bytes()]);
        tlv(der::SET, &[&sequence(&[&tlv(der::OID, &[oid]), &text])])
    };
    // 64 is the limit for a common name
    sequence(&[&part(ORGANIZATION, "Neutrino"), &part(COMMON_NAME, crate::text::cut(common, 64))])
}

fn extension(id: u8, critical: bool, value: &[u8]) -> Vec<u8> {
    let critical: &[u8] = if critical { &[0x01, 1, 0xff] } else { &[] };
    sequence(&[&[der::OID, 3, 0x55, 0x1d, id], critical, &tlv(der::OCTETS, &[value])])
}

/// The mark of a key, by which a certificate names its issuer.
fn key_id(key: &p256::SecretKey) -> [u8; 20] {
    let hash = Sha256::digest(key.public_key().to_encoded_point(false).as_bytes());
    std::array::from_fn(|i| hash[i])
}

fn alternative(name: &str) -> Vec<u8> {
    match name.split_once(':') {
        Some(("IP", address)) => match address.parse() {
            Ok(IpAddr::V4(v4)) => tlv(0x87, &[&v4.octets()]),
            Ok(IpAddr::V6(v6)) => tlv(0x87, &[&v6.octets()]),
            Err(_) => Vec::new(),
        },
        Some((_, name)) => tlv(0x82, &[name.as_bytes()]),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    const NOW: i64 = 1_800_000_000;

    fn names() -> Names {
        Names { host: "box".into(), addresses: vec!["192.0.2.7".parse().unwrap(), "fe80::1".parse().unwrap()] }
    }

    #[test]
    fn made_once_and_renewed_in_time() {
        let dir = TestDir::new();
        let certs = Certificates::new(dir.path().join("https"));
        assert!(certs.authority().is_none() && certs.fingerprint().is_none());
        let first = certs.server(&names(), NOW).unwrap();
        let mode = |name| fs::metadata(dir.path().join(name)).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode("https"), mode("https/ca.key"), mode("https/server.key")), (0o700, 0o600, 0o600));
        assert_eq!(certs.read("server.names"), "DNS:box,DNS:box.local,DNS:localhost,IP:127.0.0.1,IP:192.0.2.7,IP:::1");
        let authority = certs.authority().unwrap();
        assert!(first.chain.ends_with(&authority));
        assert_eq!(certs.fingerprint().unwrap().len(), 95);

        assert_eq!(certs.server(&names(), NOW + 366 * DAY).unwrap().chain, first.chain);
        // the server certificate ends first, the authority stays
        let later = certs.server(&names(), NOW + 368 * DAY).unwrap();
        assert!(later.chain != first.chain && certs.authority().unwrap() == authority);
        let moved = Names { addresses: vec![], ..names() };
        let moved = certs.server(&moved, NOW + 368 * DAY).unwrap();
        assert!(moved.chain != later.chain && moved.chain.ends_with(&authority));
        certs.server(&names(), NOW + 3621 * DAY).unwrap();
        assert_ne!(certs.authority().unwrap(), authority);
        let authority = certs.authority().unwrap();
        certs.renew(&names(), NOW).unwrap();
        assert_ne!(certs.authority().unwrap(), authority);
    }

    #[test]
    fn broken_files_are_replaced() {
        let dir = TestDir::new();
        let certs = Certificates::new(dir.path());
        certs.server(&names(), NOW).unwrap();
        for name in ["server.key", "server.crt", "ca.crt", "ca.key"] {
            for text in ["", "-----BEGIN CERTIFICATE-----\nMAA=\n-----END CERTIFICATE-----\n"] {
                certs.write(name, text).unwrap();
                let pair = certs.server(&names(), NOW).unwrap();
                crate::tls::server_config(&pair.key, &pair.chain).unwrap();
            }
        }
        // broken off between the authority and the server
        let old = certs.server(&names(), NOW).unwrap();
        certs.make_authority(&names(), NOW).unwrap();
        let new = certs.server(&names(), NOW).unwrap();
        assert!(new.key != old.key && new.chain.ends_with(&certs.authority().unwrap()));
        // a key of another authority
        let other = pem_of_key(&crate::tls::new_key().unwrap()).unwrap();
        let before = certs.authority();
        certs.write("ca.key", &other).unwrap();
        certs.server(&names(), NOW).unwrap();
        assert_ne!(certs.authority(), before);
    }

    #[test]
    fn times_beyond_2049() {
        for at in [NOW, 2_524_607_999, 2_524_608_000, 3_000_000_000] {
            assert_eq!(parse_time(&Values(&time(at)).next().unwrap()), Some(at));
        }
    }
}
