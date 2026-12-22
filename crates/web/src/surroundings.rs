use nn_record::LocalTime;
use std::fs;
use std::net::{IpAddr, Ipv6Addr};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

/// What Linux says about the box.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct System {
    pub image_version: String,
    pub kernel: String,
    /// Seconds.
    pub uptime: u64,
    /// Bytes; what programs can still get counts as free.
    pub memory_total: u64,
    pub memory_free: u64,
    pub root_total: u64,
    pub root_free: u64,
}

/// The time and the machine the server lives in.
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
    /// A time as the clock on the wall shows it.
    fn local(&self, at: i64) -> LocalTime;
    fn system(&self) -> System;
}

/// As Linux tells them in its files.
pub struct Linux {
    root: PathBuf,
    started: Instant,
    public_url: Box<dyn Fn() -> String + Send + Sync>,
    local: Box<dyn Fn(i64) -> LocalTime + Send + Sync>,
}

impl Linux {
    /// Below that directory are `proc` and `etc`. `public_url` asks the settings, `local` knows the time zone.
    pub fn new(
        root: impl Into<PathBuf>,
        public_url: impl Fn() -> String + Send + Sync + 'static,
        local: impl Fn(i64) -> LocalTime + Send + Sync + 'static,
    ) -> Self {
        let (public_url, local) = (Box::new(public_url), Box::new(local));
        Self { root: root.into(), started: Instant::now(), public_url, local }
    }

    /// The value of a line `key=value` or `key="value"`.
    fn value(&self, name: &str, key: &str) -> Option<String> {
        let text = self.read(name);
        let value = text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='))?;
        let inside = value.strip_prefix('"').and_then(|value| value.strip_suffix('"'));
        Some(inside.unwrap_or(value).to_owned()).filter(|value| !value.is_empty())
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

    fn local(&self, at: i64) -> LocalTime {
        (self.local)(at)
    }

    fn system(&self) -> System {
        let image = self.value(".version", "imageversion").or_else(|| self.value("etc/os-release", "PRETTY_NAME"));
        let memory = self.read("proc/meminfo");
        let memory = |name: &str| {
            let line = memory.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
            line.and_then(|line| line.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok()).map(|kb| kb * 1024)
        };
        let uptime = self.read("proc/uptime");
        let uptime = uptime.split('.').next().and_then(|seconds| seconds.trim().parse().ok());
        let root = rustix::fs::statvfs(&self.root).ok();
        let (root_total, root_free) = root.map_or((0, 0), |fs| (fs.f_blocks * fs.f_frsize, fs.f_bavail * fs.f_frsize));
        System {
            image_version: image.unwrap_or_default(),
            kernel: self.read("proc/sys/kernel/osrelease").trim().into(),
            uptime: uptime.unwrap_or(0),
            memory_total: memory("MemTotal").unwrap_or(0),
            memory_free: memory("MemAvailable").or_else(|| memory("MemFree")).unwrap_or(0),
            root_total,
            root_free,
        }
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use crate::date::Date;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI64, Ordering};

    /// A box at 192.168.0.7 whose clock only moves when told to.
    pub struct Fake {
        pub time: AtomicI64,
        pub url: Mutex<String>,
    }

    pub fn utc(at: i64) -> LocalTime {
        let Date { year, month, day, hour, minute, second, .. } = Date::new(at);
        let [month, day, hour, minute, second] = [month, day, hour, minute, second].map(|n| n as u8);
        LocalTime { year: year as u16, month, day, hour, minute, second }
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

        /// It lives in Greenwich.
        fn local(&self, at: i64) -> LocalTime {
            utc(at)
        }

        fn system(&self) -> System {
            System { image_version: "image".into(), kernel: "7.0".into(), uptime: 5, ..System::default() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::utc;
    use super::*;
    use crate::testdir::TestDir;

    #[test]
    fn from_the_files_of_linux() {
        let dir = TestDir::new();
        let empty = Linux::new(dir.path(), String::new, utc);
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
    fn what_linux_says() {
        let dir = TestDir::new();
        let linux = Linux::new(dir.path(), String::new, utc);
        assert_eq!((linux.system().uptime, linux.system().image_version.as_str()), (0, ""));
        dir.write("proc/uptime", "123.45 99.0\n");
        dir.write("proc/meminfo", "MemTotal:        2000 kB\nMemFree: 10 kB\nMemAvailable:    1000 kB\n");
        dir.write("proc/sys/kernel/osrelease", "7.0-box\n");
        dir.write("etc/os-release", "NAME=x\nPRETTY_NAME=\"The Image\"\n");
        let system = linux.system();
        assert_eq!((system.uptime, system.memory_total, system.memory_free), (123, 2_048_000, 1_024_000));
        assert_eq!((system.kernel.as_str(), system.image_version.as_str()), ("7.0-box", "The Image"));
        assert!(system.root_total > system.root_free);
        dir.write(".version", "imageversion=1.2\n");
        assert_eq!(linux.system().image_version, "1.2");
    }

    #[test]
    fn this_machine_has_an_address() {
        assert!(Linux::new("/", String::new, utc).addresses().contains(&IpAddr::from([127, 0, 0, 1])));
    }
}
