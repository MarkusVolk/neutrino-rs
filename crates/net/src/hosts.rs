//! Finds the computers of the home network that share directories.

use crate::interfaces;
use crate::mount::{NFS_PORT, SMB_PORT, address_of};
use std::ffi::CStr;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use std::{fs, io, mem, thread};

const KNOCK: Duration = Duration::from_millis(400);
const NAMES: Duration = Duration::from_millis(600);
/// So many are asked at a time.
const AT_ONCE: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub address: Ipv4Addr,
    pub name: String,
    pub smb: bool,
    pub nfs: bool,
}

/// All others in the network; of a large one those near the box.
fn neighbours(own: Ipv4Addr, mask: Ipv4Addr) -> impl Iterator<Item = Ipv4Addr> {
    let (own, mask) = (u32::from(own), u32::from(mask) | 0xffff_ff00);
    let first = own & mask;
    (first + 1..first | !mask).filter(move |address| *address != own).map(Ipv4Addr::from)
}

/// None without a network.
pub fn find() -> Option<Vec<Host>> {
    let default = interfaces::default_route().map(|(name, _)| name);
    let all = interfaces::list();
    let of_default =
        all.iter().find(|interface| Some(&interface.name) == default.as_ref() && interface.address.is_some());
    let (own, mask) = of_default.or(all.iter().find(|interface| interface.address.is_some()))?.address?;
    let addresses: Vec<_> = neighbours(own, mask).collect();
    let mut hosts = Vec::new();
    for part in addresses.chunks(AT_ONCE) {
        let answers = |port| {
            move |address: &Ipv4Addr| {
                let address = SocketAddr::from((*address, port));
                TcpStream::connect_timeout(&address, KNOCK).is_ok()
            }
        };
        let (smb, nfs) = (answers(SMB_PORT), answers(NFS_PORT));
        hosts.extend(thread::scope(|scope| {
            let asked: Vec<_> = part.iter().map(|at| scope.spawn(move || (*at, smb(at), nfs(at)))).collect();
            let found = asked.into_iter().filter_map(|thread| thread.join().ok());
            let host = |(address, smb, nfs)| Host { address, name: String::new(), smb, nfs };
            found.filter(|(_, smb, nfs)| *smb || *nfs).map(host).collect::<Vec<_>>()
        }));
    }
    let _ = ask_names(&mut hosts);
    for host in &mut hosts {
        if host.name.is_empty() {
            host.name = name_of(host.address).unwrap_or_default();
        }
        // one that is made of the address says nothing
        if host.name.eq_ignore_ascii_case(&host.address.to_string().replace('.', "-")) {
            host.name.clear();
        }
    }
    Some(hosts)
}

/// Windows and Samba say theirs over NetBIOS.
fn ask_names(hosts: &mut [Host]) -> io::Result<()> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    // one question for "*", of the type NBSTAT
    let mut question = b"\x4e\x42\0\0\0\x01\0\0\0\0\0\0\x20CK".to_vec();
    question.extend([b'A'; 30]);
    question.extend([0, 0, 0x21, 0, 1]);
    for host in &*hosts {
        let _ = socket.send_to(&question, (host.address, 137));
    }
    let end = Instant::now() + NAMES;
    let mut answer = [0; 1024];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        socket.set_read_timeout(Some(left))?;
        let (length, from) = socket.recv_from(&mut answer)?;
        if let Some(host) = hosts.iter_mut().find(|host| from.ip() == host.address) {
            host.name = netbios_name(&answer[..length]).unwrap_or_default();
        }
    }
}

/// That of the file server, else that of the computer.
fn netbios_name(answer: &[u8]) -> Option<String> {
    let mut at = 12;
    // the name of the question comes back, whole or as a pointer
    if answer.get(at)? & 0xc0 == 0xc0 {
        at += 2;
    } else {
        while *answer.get(at)? != 0 {
            at += usize::from(answer[at]) + 1;
        }
        at += 1;
    }
    at += 10;
    let count = usize::from(*answer.get(at)?);
    let names = answer.get(at + 1..)?.as_chunks::<18>().0.iter().take(count);
    // those of groups are of no use
    let own: Vec<_> = names.filter(|name| name[16] & 0x80 == 0).collect();
    let of = |kind| own.iter().find(|name| name[15] == kind);
    let name = of(0x20).or(of(0))?;
    Some(crate::shown(String::from_utf8_lossy(&name[..15]).trim_end()))
}

/// What the name server calls it, without the domain.
fn name_of(address: Ipv4Addr) -> Option<String> {
    let of = SocketAddrV4::new(address, 0);
    let mut name: [libc::c_char; 256] = [0; 256];
    // SAFETY: an address of zeros is a valid one, and both sizes are those of what they belong to
    let code = unsafe {
        let mut raw: libc::sockaddr_in = mem::zeroed();
        raw.sin_family = libc::AF_INET as libc::sa_family_t;
        raw.sin_addr.s_addr = u32::from_ne_bytes(of.ip().octets());
        libc::getnameinfo(
            (&raw const raw).cast(),
            mem::size_of_val(&raw) as libc::socklen_t,
            name.as_mut_ptr(),
            name.len() as libc::socklen_t,
            std::ptr::null_mut(),
            0,
            libc::NI_NAMEREQD,
        )
    };
    if code != 0 {
        return None;
    }
    // SAFETY: it ends the name with a zero
    let name = unsafe { CStr::from_ptr(name.as_ptr()) }.to_string_lossy();
    Some(crate::shown(name.split('.').next()?))
}

/// Of a computer of the home network, to wake it later.
pub fn hardware_address(host: &str) -> Option<String> {
    let address = address_of(host)?.to_string();
    // the kernel learns it on the way
    crate::check::answers(&address);
    let known = fs::read_to_string("/proc/net/arp").ok()?;
    let found = known.lines().skip(1).find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == address).then(|| words.nth(2).map(str::to_owned))?
    });
    found.filter(|mac| mac != "00:00:00:00:00:00")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_near() {
        let of = |own: &str, mask: &str| neighbours(own.parse().unwrap(), mask.parse().unwrap()).collect::<Vec<_>>();
        let small = of("192.168.1.5", "255.255.255.252");
        assert_eq!(small, [Ipv4Addr::new(192, 168, 1, 6)]);
        let large = of("10.1.2.3", "255.0.0.0");
        assert_eq!((large.len(), large[0]), (253, Ipv4Addr::new(10, 1, 2, 1)));
    }

    #[test]
    fn names_over_netbios() {
        let name = |text: &str, kind: u8, flags: u8| {
            let mut name = format!("{text:15}").into_bytes();
            name.extend([kind, flags, 0]);
            name
        };
        let mut answer = vec![0; 12];
        answer.extend([1, b'x', 0]);
        answer.extend([0; 10]);
        answer.push(3);
        answer.extend(name("WORKGROUP", 0, 0x80));
        answer.extend(name("PC", 0, 0));
        assert_eq!(netbios_name(&answer).as_deref(), Some("PC"));
        answer.extend(name("NAS", 0x20, 0));
        assert_eq!(netbios_name(&answer).as_deref(), Some("NAS"));
        for length in 0..answer.len() {
            netbios_name(&answer[..length]);
        }
    }
}
