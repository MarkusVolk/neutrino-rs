//! Settings that come in numbers: `name_0`, `name_1` and so on. A slot keeps its number for as long as it is
//! there, because the secret that belongs to it is stored under that number.

use crate::{Settings, table};

/// As many shares as the old program has.
pub const SHARES: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShareKind {
    #[default]
    Nfs,
    Cifs,
}

/// A directory of another computer. Its password is the secret `password_key()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub host: String,
    /// To wake the other computer.
    pub mac: String,
    pub remote_dir: String,
    pub local_dir: String,
    pub mount_at_start: bool,
    pub options: [String; 2],
    pub kind: ShareKind,
    pub user: String,
}

impl Share {
    pub fn password_key(slot: usize) -> String {
        format!("network_nfs_password_{slot}")
    }

    /// What an empty slot offers.
    pub fn empty(slot: usize) -> Self {
        Self {
            host: String::new(),
            mac: "11:22:33:44:55:66".into(),
            remote_dir: String::new(),
            local_dir: format!("/mnt/mnt{slot}"),
            mount_at_start: false,
            options: ["rw,soft".into(), "nolock".into()],
            kind: ShareKind::Nfs,
            user: String::new(),
        }
    }
}

/// Another box that takes timers. Its password is the secret `password_key()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteBox {
    pub address: String,
    pub name: String,
    pub port: u16,
    pub user: String,
    pub enabled: bool,
}

impl RemoteBox {
    pub fn password_key(slot: usize) -> String {
        format!("timer_remotebox_pass_{slot}")
    }
}

/// Lists of paths and addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sources {
    WebTv,
    WebRadio,
    /// XMLTV guides.
    Guides,
}

impl Sources {
    fn key(self) -> &'static str {
        match self {
            Self::WebTv => "webtv_xml",
            Self::WebRadio => "webradio_xml",
            Self::Guides => "xmltv_xml",
        }
    }
}

const MCP_SERVERS: usize = 4;

impl Settings {
    /// All slots, the empty ones too: they have no host.
    pub fn shares(&self) -> Vec<Share> {
        (0..SHARES).map(|slot| self.share(slot)).collect()
    }

    fn share(&self, slot: usize) -> Share {
        let get = |name: &str| self.file().get(&format!("network_nfs_{name}_{slot}")).map(str::to_owned);
        let empty = Share::empty(slot);
        Share {
            host: get("ip").unwrap_or(empty.host),
            mac: get("mac").unwrap_or(empty.mac),
            remote_dir: get("dir").unwrap_or(empty.remote_dir),
            local_dir: get("local_dir").filter(|dir| !dir.is_empty()).unwrap_or(empty.local_dir),
            mount_at_start: get("automount").is_some_and(|text| is_on(&text)),
            options: ["mount_options1", "mount_options2"]
                .map(get)
                .into_iter()
                .zip(empty.options)
                .map(|(found, default)| found.unwrap_or(default))
                .collect::<Vec<_>>()
                .try_into()
                .expect("two of two"),
            kind: if get("type").as_deref() == Some("1") { ShareKind::Cifs } else { ShareKind::Nfs },
            user: get("username").unwrap_or(empty.user),
        }
    }

    pub fn set_share(&mut self, slot: usize, share: &Share) {
        assert!(slot < SHARES);
        let values = [
            ("ip", share.host.as_str()),
            ("mac", &share.mac),
            ("dir", &share.remote_dir),
            ("local_dir", &share.local_dir),
            ("automount", if share.mount_at_start { "1" } else { "0" }),
            ("mount_options1", &share.options[0]),
            ("mount_options2", &share.options[1]),
            ("type", if share.kind == ShareKind::Cifs { "1" } else { "0" }),
            ("username", &share.user),
        ];
        for (name, value) in values {
            self.set_raw(&format!("network_nfs_{name}_{slot}"), value);
        }
    }

    /// The names and addresses of the servers the assistant uses, the empty ones too.
    pub fn mcp_servers(&self) -> Vec<(String, String)> {
        let get =
            |name: &str, slot| self.file().get(&format!("assistant_mcp_{name}_{slot}")).unwrap_or_default().to_owned();
        (0..MCP_SERVERS).map(|slot| (get("name", slot), get("url", slot))).collect()
    }

    pub fn set_mcp_server(&mut self, slot: usize, name: &str, url: &str) {
        self.set_raw(&format!("assistant_mcp_name_{slot}"), name);
        self.set_raw(&format!("assistant_mcp_url_{slot}"), url);
    }

    /// Where the token for it is among the secrets.
    pub fn mcp_token_key(slot: usize) -> String {
        format!("assistant_mcp_token_{slot}")
    }

    /// With their slots.
    pub fn remote_boxes(&self) -> Vec<(usize, RemoteBox)> {
        (0..self.count("timer_remotebox_ip"))
            .filter_map(|slot| {
                let get = |name: &str| self.file().get(&format!("timer_remotebox_{name}_{slot}"));
                let address = get("ip").filter(|ip| !ip.is_empty())?.to_owned();
                let name = get("rbname").filter(|name| !name.is_empty()).unwrap_or(&address).to_owned();
                let port = get("port").and_then(|port| port.parse().ok()).unwrap_or(80);
                let user = get("user").unwrap_or_default().to_owned();
                Some((slot, RemoteBox { address, name, port, user, enabled: get("enabled").is_none_or(is_on) }))
            })
            .collect()
    }

    /// Returns the slot, which names the password.
    pub fn add_remote_box(&mut self, remote: &RemoteBox) -> usize {
        let used: Vec<usize> = self.remote_boxes().into_iter().map(|(slot, _)| slot).collect();
        let slot = (0..).find(|slot| !used.contains(slot)).expect("a number is free");
        self.set_remote_box(slot, remote);
        slot
    }

    pub fn set_remote_box(&mut self, slot: usize, remote: &RemoteBox) {
        let count = self.count("timer_remotebox_ip").max(slot + 1);
        self.set_raw("timer_remotebox_ip_count", &count.to_string());
        let port = remote.port.to_string();
        let values = [
            ("ip", remote.address.as_str()),
            ("rbname", &remote.name),
            ("port", &port),
            ("user", &remote.user),
            ("enabled", if remote.enabled { "true" } else { "false" }),
        ];
        for (name, value) in values {
            self.set_raw(&format!("timer_remotebox_{name}_{slot}"), value);
        }
    }

    /// The password is the caller's to delete.
    pub fn remove_remote_box(&mut self, slot: usize) {
        for name in ["ip", "rbname", "port", "user", "enabled"] {
            self.remove_raw(&format!("timer_remotebox_{name}_{slot}"));
        }
        let count = self.remote_boxes().last().map_or(0, |(slot, _)| slot + 1);
        self.set_raw("timer_remotebox_ip_count", &count.to_string());
    }

    pub fn sources(&self, sources: Sources) -> Vec<String> {
        let key = sources.key();
        match self.count(key) {
            // there was one file only
            0 => self.file().get(key).filter(|one| !one.is_empty()).map(str::to_owned).into_iter().collect(),
            count => self.numbered(key, count),
        }
    }

    pub fn set_sources(&mut self, sources: Sources, list: &[String]) {
        self.remove_raw(sources.key());
        self.set_numbered(sources.key(), &format!("{}_count", sources.key()), list);
    }

    /// What was searched for in the guide, the newest first.
    pub fn searches(&self) -> Vec<String> {
        let max = self.get(table::EPG_SEARCH_HISTORY_MAX) as usize;
        let size = self.number("epg_search_history_size");
        self.numbered("epg_search_history", size.min(max))
    }

    pub fn add_search(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut list = self.searches();
        list.retain(|old| old != text);
        list.insert(0, text.to_owned());
        list.truncate(self.get(table::EPG_SEARCH_HISTORY_MAX) as usize);
        self.set_searches(&list);
    }

    pub fn clear_searches(&mut self) {
        self.set_searches(&[]);
    }

    fn set_searches(&mut self, list: &[String]) {
        self.set_numbered("epg_search_history", "epg_search_history_size", list);
    }

    fn count(&self, key: &str) -> usize {
        self.number(&format!("{key}_count"))
    }

    /// A number of entries; no file has a thousand, a broken number may say so.
    fn number(&self, key: &str) -> usize {
        self.file().get(key).and_then(|text| text.parse().ok()).unwrap_or(0).min(1000)
    }

    fn numbered(&self, key: &str, count: usize) -> Vec<String> {
        let entry = |n| self.file().get(&format!("{key}_{n}")).filter(|text| !text.is_empty());
        (0..count).filter_map(entry).map(str::to_owned).collect()
    }

    fn set_numbered(&mut self, key: &str, count_key: &str, list: &[String]) {
        for n in list.len()..self.number(count_key) {
            self.remove_raw(&format!("{key}_{n}"));
        }
        for (n, text) in list.iter().enumerate() {
            self.set_raw(&format!("{key}_{n}"), text);
        }
        self.set_raw(count_key, &list.len().to_string());
    }
}

fn is_on(text: &str) -> bool {
    !matches!(text, "false" | "0")
}
