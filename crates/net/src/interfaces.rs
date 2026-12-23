//! What the network looks like now.

use std::ffi::CStr;
use std::fs;
use std::net::Ipv4Addr;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Up,
    NoCable,
    /// To no wireless network.
    NotConnected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    /// How the kernel counts it.
    pub index: u32,
    pub mac: String,
    pub wireless: bool,
    pub link: Link,
    /// With its mask.
    pub address: Option<(Ipv4Addr, Ipv4Addr)>,
}

/// All that have hardware.
pub fn list() -> Vec<Interface> {
    list_in("/sys/class/net".as_ref(), &addresses())
}

fn list_in(dir: &Path, addresses: &[(String, Ipv4Addr, Ipv4Addr)]) -> Vec<Interface> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    names.retain(|name| dir.join(name).join("device").exists());
    names.sort();
    let interface = |name: String| {
        let read = |file| fs::read_to_string(dir.join(&name).join(file)).unwrap_or_default().trim().to_owned();
        let wireless = dir.join(&name).join("wireless").exists();
        let link = match (read("carrier") == "1", wireless) {
            (true, _) => Link::Up,
            (false, true) => Link::NotConnected,
            (false, false) => Link::NoCable,
        };
        let address = addresses.iter().find(|(of, ..)| *of == name).map(|(_, address, mask)| (*address, *mask));
        Interface { index: read("ifindex").parse().unwrap_or(0), mac: read("address"), wireless, link, address, name }
    };
    names.into_iter().map(interface).collect()
}

fn addresses() -> Vec<(String, Ipv4Addr, Ipv4Addr)> {
    let (mut found, mut first) = (Vec::new(), std::ptr::null_mut());
    // SAFETY: fills in the list, which is freed below
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return found;
    }
    let ip = |address: *const libc::sockaddr| {
        // SAFETY: null or an address whose family says what it is
        unsafe {
            let is_v4 = !address.is_null() && i32::from((*address).sa_family) == libc::AF_INET;
            is_v4.then(|| Ipv4Addr::from(u32::from_be((*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr)))
        }
    };
    let mut next = first;
    // SAFETY: a list that ends with null; the names in it are texts
    while let Some(entry) = unsafe { next.as_ref() } {
        if let (Some(address), Some(mask)) = (ip(entry.ifa_addr), ip(entry.ifa_netmask)) {
            let name = unsafe { CStr::from_ptr(entry.ifa_name) };
            found.push((name.to_string_lossy().into_owned(), address, mask));
        }
        next = entry.ifa_next;
    }
    // SAFETY: the list from above, not used any more
    unsafe { libc::freeifaddrs(first) };
    found
}

/// The interface all else goes through, and the gateway there. The one that is preferred.
pub fn default_route() -> Option<(String, Ipv4Addr)> {
    read_routes(&fs::read_to_string("/proc/net/route").ok()?)
}

fn read_routes(text: &str) -> Option<(String, Ipv4Addr)> {
    let route = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [name, "00000000", gateway, _, _, _, metric, "00000000", ..] = words[..] else { return None };
        let gateway = u32::from_str_radix(gateway, 16).ok()?;
        Some((metric.parse::<u32>().ok()?, name.to_owned(), Ipv4Addr::from(u32::from_be(gateway))))
    };
    text.lines().filter_map(route).min().map(|(_, name, gateway)| (name, gateway))
}

/// The first one that is asked for names.
pub fn name_server() -> Option<Ipv4Addr> {
    // the usual file may only name a resolver on the box
    let files = ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"];
    files.iter().find_map(|file| read_name_server(&fs::read_to_string(file).ok()?))
}

fn read_name_server(text: &str) -> Option<Ipv4Addr> {
    text.lines().find_map(|line| line.trim().strip_prefix("nameserver")?.trim().parse().ok())
}

pub fn broadcast(address: Ipv4Addr, mask: Ipv4Addr) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(address) | !u32::from(mask))
}

pub fn host_name() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_owned()
}

/// Letters, digits, hyphens and underscores between dots. The kernel and systemd take underscores, too.
pub fn is_host_name(name: &str) -> bool {
    let is_label = |label: &str| {
        let good = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        (1..=63).contains(&label.len()) && label.chars().all(good) && !label.starts_with('-') && !label.ends_with('-')
    };
    name.len() <= 64 && name.split('.').all(is_label)
}

pub fn set_host_name(name: &str) -> std::io::Result<()> {
    // SAFETY: the kernel copies the name
    if unsafe { libc::sethostname(name.as_ptr().cast(), name.len()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    fs::write("/etc/hostname", format!("{name}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interfaces_with_hardware() {
        let dir = std::env::temp_dir().join(format!("nn-net-list-{}", std::process::id()));
        for made in ["wlan0/device", "wlan0/wireless", "eth0/device", "tun0"] {
            fs::create_dir_all(dir.join(made)).unwrap();
        }
        fs::write(dir.join("wlan0/carrier"), "1\n").unwrap();
        fs::write(dir.join("wlan0/ifindex"), "5\n").unwrap();
        fs::write(dir.join("eth0/address"), "00:11:22:33:44:55\n").unwrap();
        let address = (Ipv4Addr::new(10, 0, 0, 2), Ipv4Addr::new(255, 255, 0, 0));
        let list = list_in(&dir, &[("wlan0".into(), address.0, address.1)]);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].name.as_str(), list[0].link, list[0].address), ("eth0", Link::NoCable, None));
        assert_eq!(list[0].mac, "00:11:22:33:44:55");
        assert_eq!((list[1].index, list[1].link, list[1].address), (5, Link::Up, Some(address)));
        assert_eq!(broadcast(address.0, address.1), Ipv4Addr::new(10, 0, 255, 255));
        assert!(addresses().iter().any(|(name, address, _)| name == "lo" && address.is_loopback()));
    }

    #[test]
    fn routes_and_name_servers() {
        let text = "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n\
            eth0 00000000 0101A8C0 0003 0 0 1024 00000000 0 0 0\n\
            wlan0 00000000 01B2A8C0 0003 0 0 600 00000000 0 0 0\n\
            wlan0 00B2A8C0 00000000 0001 0 0 0 00FFFFFF 0 0 0\n";
        assert_eq!(read_routes(text), Some(("wlan0".into(), Ipv4Addr::new(192, 168, 178, 1))));
        assert_eq!(read_routes(""), None);
        let servers = "# made\nnameserver fd00::1\nnameserver 192.168.178.1\n";
        assert_eq!(read_name_server(servers), Some(Ipv4Addr::new(192, 168, 178, 1)));
    }

    #[test]
    fn host_names() {
        for good in ["box", "my-box.home", "a_b", "1"] {
            assert!(is_host_name(good), "{good}");
        }
        for bad in ["", "-a", "a-", "a..b", "a b", "ä", "a/b", &"a".repeat(64)] {
            assert!(!is_host_name(bad), "{bad}");
        }
    }
}
