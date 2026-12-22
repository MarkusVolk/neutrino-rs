use std::fs;
use std::net::{IpAddr, Ipv6Addr};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

/// The time and the network the server lives in.
pub trait Surroundings: Send + Sync {
    /// Seconds since 1970.
    fn now(&self) -> i64;
    /// Seconds that only ever go up; the time of a box may jump by decades when it learns it.
    fn steady(&self) -> i64;
    /// The addresses of all interfaces.
    fn addresses(&self) -> Vec<IpAddr>;
    fn host_name(&self) -> String;
    /// The domains the router gave.
    fn domains(&self) -> Vec<String>;
    /// The address under which a tunnel shows the box on the internet, as it is set; empty without one.
    fn public_url(&self) -> String;
}

/// As Linux tells them in its files.
pub struct Linux {
    root: PathBuf,
    started: Instant,
    public_url: Box<dyn Fn() -> String + Send + Sync>,
}

impl Linux {
    /// Below that directory are `proc` and `etc`. `public_url` asks the settings.
    pub fn new(root: impl Into<PathBuf>, public_url: impl Fn() -> String + Send + Sync + 'static) -> Self {
        Self { root: root.into(), started: Instant::now(), public_url: Box::new(public_url) }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap_or_default()
    }
}

impl Surroundings for Linux {
    fn now(&self) -> i64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs() as i64
    }

    fn steady(&self) -> i64 {
        self.started.elapsed().as_secs() as i64
    }

    fn addresses(&self) -> Vec<IpAddr> {
        let mut addresses: Vec<IpAddr> = Vec::new();
        // an address stands in one line, that it is one of the box in the next one
        let routes = self.read("proc/net/fib_trie");
        let mut last: Option<IpAddr> = None;
        for line in routes.lines().map(str::trim) {
            if let Some(address) = line.strip_prefix("|-- ") {
                last = address.parse().ok();
            } else if line.starts_with("/32 host LOCAL") {
                addresses.extend(last);
            }
        }
        let v6 = self.read("proc/net/if_inet6");
        let hex = v6.lines().filter_map(|line| u128::from_str_radix(line.split(' ').next()?, 16).ok());
        addresses.extend(hex.map(|bits| IpAddr::V6(Ipv6Addr::from_bits(bits))));
        addresses.sort();
        addresses.dedup();
        addresses
    }

    fn host_name(&self) -> String {
        let name = self.read("proc/sys/kernel/hostname").trim().to_owned();
        if name.is_empty() { "neutrino".into() } else { name }
    }

    fn domains(&self) -> Vec<String> {
        let resolv = self.read("etc/resolv.conf");
        let mut domains = Vec::new();
        for line in resolv.lines() {
            let mut words = line.split_whitespace();
            if matches!(words.next(), Some("search" | "domain")) {
                domains.extend(words.filter(|word| *word != ".").map(str::to_owned));
            }
        }
        domains
    }

    fn public_url(&self) -> String {
        (self.public_url)()
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI64, Ordering};

    /// A box at 192.168.0.7 whose clock only moves when told to.
    pub struct Fake {
        pub time: AtomicI64,
        pub url: Mutex<String>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self { time: AtomicI64::new(1_800_000_000), url: Mutex::default() }
        }
    }

    impl Fake {
        pub fn pass(&self, seconds: i64) {
            self.time.fetch_add(seconds, Ordering::Relaxed);
        }
    }

    impl Surroundings for Fake {
        fn now(&self) -> i64 {
            self.time.load(Ordering::Relaxed)
        }

        fn steady(&self) -> i64 {
            self.now() - 1_800_000_000
        }

        fn addresses(&self) -> Vec<IpAddr> {
            ["127.0.0.1", "192.168.0.7", "10.0.0.7", "fd00::7"].map(|a| a.parse().unwrap()).into()
        }

        fn host_name(&self) -> String {
            "box".into()
        }

        fn domains(&self) -> Vec<String> {
            vec!["router.example".into()]
        }

        fn public_url(&self) -> String {
            self.url.lock().unwrap().clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    #[test]
    fn from_the_files_of_linux() {
        let dir = TestDir::new();
        let empty = Linux::new(dir.path(), String::new);
        assert_eq!((empty.addresses(), empty.host_name(), empty.domains()), (vec![], "neutrino".into(), vec![]));
        dir.write(
            "proc/net/fib_trie",
            "Local:\n  +-- 0.0.0.0/0 3 0 5\n     |-- 127.0.0.1\n        /32 host LOCAL\n     |-- 192.0.2.0\n\
                     \x20       /24 link UNICAST\n     |-- 192.0.2.7\n        /32 host LOCAL\n     |-- 192.0.2.255\n\
                     \x20       /32 link BROADCAST\n     |-- 192.0.2.7\n        /32 host LOCAL\n",
        );
        dir.write("proc/net/if_inet6", "20010db8000000000000000000000007 02 40 00 80 eth0\nbroken\n");
        dir.write("proc/sys/kernel/hostname", "box\n");
        dir.write("etc/resolv.conf", "# x\nnameserver 192.0.2.1\nsearch home.example .\ndomain other.example\n");
        let addresses: Vec<String> = empty.addresses().iter().map(IpAddr::to_string).collect();
        assert_eq!(addresses, ["127.0.0.1", "192.0.2.7", "2001:db8::7"]);
        assert_eq!(
            (empty.host_name().as_str(), empty.domains()),
            ("box", vec!["home.example".into(), "other.example".into()])
        );
    }

    #[test]
    fn this_machine_has_an_address() {
        assert!(Linux::new("/", String::new).addresses().contains(&IpAddr::from([127, 0, 0, 1])));
    }
}
