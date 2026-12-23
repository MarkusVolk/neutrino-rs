//! Mounts the directories of other computers. The kernel does it alone, without mount.nfs and mount.cifs.

use nn_config::lists::{Share, ShareKind};
use std::ffi::CString;
use std::io::Error;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use std::{fmt, fs};

pub const NFS_PORT: u16 = 2049;
pub const SMB_PORT: u16 = 445;
/// A server that is gone would hold the mount far longer than anybody waits.
const KNOCK: Duration = Duration::from_millis(1500);
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The kernel does not know this kind.
    NotSupported,
    /// Something else is mounted there.
    InUse,
    NotFound,
    NoAnswer,
    Login,
    NoShare,
    Other(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::NotSupported => "this system cannot mount that type of share",
            Self::InUse => "the local directory is already in use",
            Self::NotFound => "the server was not found",
            Self::NoAnswer => "the server does not answer",
            Self::Login => "the server refused the login",
            Self::NoShare => "the server has no such share",
            Self::Other(text) => text,
        })
    }
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        match e.raw_os_error() {
            Some(libc::EACCES | libc::EPERM | libc::EKEYREJECTED) => Self::Login,
            Some(libc::ENOENT) => Self::NoShare,
            Some(libc::ETIMEDOUT | libc::EHOSTUNREACH | libc::ENETUNREACH | libc::ECONNREFUSED) => Self::NoAnswer,
            Some(libc::ENODEV) => Self::NotSupported,
            Some(libc::EBUSY) => Self::InUse,
            _ => Self::Other(e.to_string()),
        }
    }
}

/// What the kernel calls the share, as it stands among its mounts.
pub fn device(share: &Share) -> String {
    match share.kind {
        ShareKind::Nfs => format!("{}:{}", share.host, share.remote_dir),
        ShareKind::Cifs => format!("//{}/{}", share.host, share.remote_dir.trim_start_matches('/')),
    }
}

/// Only root may.
pub fn is_allowed() -> bool {
    // SAFETY: it only returns a number
    unsafe { libc::geteuid() == 0 }
}

pub fn address_of(host: &str) -> Option<Ipv4Addr> {
    (host, 0).to_socket_addrs().ok()?.find_map(|address| match address.ip() {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    })
}

fn is_known(kind: &str) -> bool {
    let has = || {
        let all = fs::read_to_string("/proc/filesystems").unwrap_or_default();
        all.lines().any(|line| line.split_whitespace().last() == Some(kind))
    };
    has() || {
        let mut load = Command::new("modprobe");
        let _ = load.arg(kind).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        has()
    }
}

/// `mount` takes the general options itself and hands the rest on; the kernel wants the two apart.
fn split_options(options: &str) -> (libc::c_ulong, Vec<String>) {
    let (mut flags, mut data) = (0, Vec::new());
    for option in options.split(',').map(str::trim).filter(|option| !option.is_empty()) {
        let (set, clear) = match option {
            "ro" => (libc::MS_RDONLY, 0),
            "rw" => (0, libc::MS_RDONLY),
            "nosuid" => (libc::MS_NOSUID, 0),
            "suid" => (0, libc::MS_NOSUID),
            "nodev" => (libc::MS_NODEV, 0),
            "dev" => (0, libc::MS_NODEV),
            "noexec" => (libc::MS_NOEXEC, 0),
            "exec" => (0, libc::MS_NOEXEC),
            "sync" => (libc::MS_SYNCHRONOUS, 0),
            "async" => (0, libc::MS_SYNCHRONOUS),
            "noatime" => (libc::MS_NOATIME, 0),
            "atime" => (0, libc::MS_NOATIME),
            "nodiratime" => (libc::MS_NODIRATIME, 0),
            "relatime" => (libc::MS_RELATIME, 0),
            "strictatime" => (libc::MS_STRICTATIME, 0),
            "defaults" | "auto" | "noauto" | "user" | "nouser" | "_netdev" | "nofail" => (0, 0),
            _ => {
                data.push(option.to_owned());
                continue;
            }
        };
        flags = (flags | set) & !clear;
    }
    (flags, data)
}

fn has(data: &[String], key: &str) -> bool {
    data.iter().any(|option| option.split('=').next() == Some(key))
}

/// The flags, and what to try one after the other.
fn options(share: &Share, password: &str, server: Ipv4Addr, own: Option<Ipv4Addr>) -> (libc::c_ulong, Vec<String>) {
    let given = share.options.join(",");
    let is_empty = share.options.iter().all(|options| options.trim().is_empty());
    let default = if share.kind == ShareKind::Nfs { "soft,nolock" } else { "ro" };
    let (flags, mut data) = split_options(if is_empty { default } else { &given });
    let mut versions = Vec::new();
    match share.kind {
        ShareKind::Nfs => {
            data.push(format!("addr={server}"));
            if !has(&data, "nolock") && !has(&data, "lock") {
                data.push("nolock".into());
            }
            let is_four = data.iter().any(|o| o.starts_with("vers=4") || o.starts_with("nfsvers=4"));
            if let Some(own) = own.filter(|_| is_four && !has(&data, "clientaddr")) {
                data.push(format!("clientaddr={own}"));
            }
        }
        ShareKind::Cifs => {
            // options end at a comma; one in a value is doubled
            let escape = |text: &str| text.replace(',', ",,");
            if share.user.is_empty() {
                data.push("guest".into());
            } else {
                data.push(format!("username={}", escape(&share.user)));
                data.push(format!("password={}", escape(password)));
            }
            data.push(format!("ip={server}"));
            if !has(&data, "iocharset") {
                data.push("iocharset=utf8".into());
            }
            if !has(&data, "vers") {
                versions.extend(["3.0", "2.1", "2.0", "1.0"]);
            }
        }
    }
    let data = data.join(",");
    if versions.is_empty() {
        return (flags, vec![data]);
    }
    (flags, versions.iter().map(|version| format!("{data},vers={version}")).collect())
}

/// The address the server sees.
fn own_address(server: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect((server, NFS_PORT)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(own) => Some(own),
        IpAddr::V6(_) => None,
    }
}

/// The kernel cannot be interrupted, so a thread waits for it.
fn mount_now(source: &str, target: &Path, kind: &str, flags: libc::c_ulong, data: &str) -> Result<(), Fault> {
    let text = |text: &[u8]| CString::new(text).map_err(|_| Fault::NoShare);
    let (source, target) = (text(source.as_bytes())?, text(target.as_os_str().as_bytes())?);
    let (kind, data) = (text(kind.as_bytes())?, text(data.as_bytes())?);
    let (done, result) = mpsc::channel();
    std::thread::Builder::new().name("mount".into()).spawn(move || {
        // SAFETY: all of them are texts that live until it returns
        let code = unsafe {
            libc::mount(source.as_ptr(), target.as_ptr(), kind.as_ptr(), flags, data.as_ptr().cast::<libc::c_void>())
        };
        let _ = done.send(if code == 0 { Ok(()) } else { Err(Error::last_os_error()) });
    })?;
    result
        .recv_timeout(PATIENCE)
        .unwrap_or_else(|_| Err(Error::from_raw_os_error(libc::ETIMEDOUT)))
        .map_err(Fault::from)
}

/// `points` are the places where something is mounted.
pub fn mount<'a>(share: &Share, password: &str, points: impl IntoIterator<Item = &'a Path>) -> Result<(), Fault> {
    let (kind, port) = match share.kind {
        ShareKind::Nfs => ("nfs", NFS_PORT),
        ShareKind::Cifs => ("cifs", SMB_PORT),
    };
    if !is_known(kind) {
        return Err(Fault::NotSupported);
    }
    let local = Path::new(&share.local_dir);
    fs::create_dir_all(local)?;
    let local = local.canonicalize()?;
    if points.into_iter().any(|point| point == local) {
        return Err(Fault::InUse);
    }
    let server = address_of(&share.host).ok_or(Fault::NotFound)?;
    let (flags, tries) = options(share, password, server, own_address(server));
    let is_udp = tries.iter().any(|data| data.split(',').any(|option| option == "udp"));
    if !is_udp && TcpStream::connect_timeout(&SocketAddr::from((server, port)), KNOCK).is_err() {
        return Err(Fault::NoAnswer);
    }
    let mut done = Err(Fault::NoAnswer);
    for data in tries {
        done = mount_now(&device(share), &local, kind, flags, &data);
        // another version of the protocol does not help with the rest
        if !matches!(done, Err(Fault::Other(_) | Fault::NotSupported)) {
            break;
        }
    }
    done
}

/// One that is in use goes with `later` as soon as it is free, else it fails.
pub fn unmount(point: &Path, later: bool) -> std::io::Result<()> {
    let point = CString::new(point.as_os_str().as_bytes())?;
    let end = |flags| {
        // SAFETY: the text lives until it returns
        if unsafe { libc::umount2(point.as_ptr(), flags) } == 0 { Ok(()) } else { Err(Error::last_os_error()) }
    };
    if later { end(0).or_else(|_| end(libc::MNT_DETACH)) } else { end(libc::MNT_FORCE) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 9);

    fn share(kind: ShareKind, options: [&str; 2]) -> Share {
        Share {
            host: "nas".into(),
            remote_dir: "/films".into(),
            options: options.map(str::to_owned),
            kind,
            ..Share::empty(0)
        }
    }

    #[test]
    fn names_of_the_kernel() {
        assert_eq!(device(&share(ShareKind::Nfs, ["", ""])), "nas:/films");
        assert_eq!(device(&share(ShareKind::Cifs, ["", ""])), "//nas/films");
    }

    #[test]
    fn options_of_nfs() {
        let of = |given| options(&share(ShareKind::Nfs, given), "", SERVER, Some(Ipv4Addr::new(192, 168, 1, 5)));
        assert_eq!(of(["", ""]), (0, vec!["soft,nolock,addr=192.168.1.9".into()]));
        let (flags, tries) = of([" ro , noatime,vers=4.2", "lock"]);
        assert_eq!(flags, libc::MS_RDONLY | libc::MS_NOATIME);
        assert_eq!(tries, ["vers=4.2,lock,addr=192.168.1.9,clientaddr=192.168.1.5"]);
    }

    #[test]
    fn options_of_cifs() {
        let mut of = share(ShareKind::Cifs, ["rw", ""]);
        let (flags, tries) = options(&of, "x", SERVER, None);
        assert_eq!((flags, tries.len()), (0, 4));
        assert_eq!(tries[0], "guest,ip=192.168.1.9,iocharset=utf8,vers=3.0");
        of.user = "me".into();
        of.options[1] = "vers=2.1".into();
        // nothing in a password becomes an option
        let (_, tries) = options(&of, "a,uid=0", SERVER, None);
        assert_eq!(tries, ["vers=2.1,username=me,password=a,,uid=0,ip=192.168.1.9,iocharset=utf8"]);
    }

    #[test]
    fn what_goes_wrong() {
        let of = |code| Fault::from(Error::from_raw_os_error(code));
        assert_eq!(of(libc::EACCES), Fault::Login);
        assert_eq!(of(libc::ENOENT), Fault::NoShare);
        assert!(matches!(of(libc::EINVAL), Fault::Other(_)));
    }
}
