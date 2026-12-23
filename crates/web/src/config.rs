//! `nhttpd.conf`. Keys and versions: docs/contracts/files.md, section 1.7.

use crate::http::Files;
use crate::text::trim;
use nn_config::KeyValues;
use std::collections::HashMap;
use std::io::Result;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

pub const HTTP_PORT: u16 = 80;
/// Tried when the usual one is taken.
pub const HTTP_FALLBACK: u16 = 8080;
pub const HTTPS_PORT: u16 = 443;
pub const HTTPS_FALLBACK: u16 = 8443;

const VERSION: i64 = 7;
const ALL_ADDRESSES: &str = "0.0.0.0";
const TYPES: &str = "htm:text/html,html:text/html,xml:application/xml,txt:text/plain,json:application/json,\
    webmanifest:application/manifest+json,svg:image/svg+xml,woff2:font/woff2,crt:application/x-x509-ca-cert,\
    jpg:image/jpeg,jpeg:image/jpeg,gif:image/gif,png:image/png,bmp:image/x-ms-bmp,css:text/css,js:text/javascript,\
    mjs:text/javascript,img:application/octet-stream,ico:image/x-icon,m3u:audio/x-mpegURL,\
    m3u8:application/x-mpegURL,tar:application/x-tar,gz:application/gzip,ts:video/MP2T,mkv:video/x-matroska,\
    avi:video/x-msvideo,mp3:audio/mpeg,ogg:audio/ogg";

/// Where the installation has its directories.
#[derive(Clone, Debug, Default)]
pub struct Directories {
    /// The pages that come with the program.
    pub own: PathBuf,
    /// Files of the user that replace them.
    pub replacing: PathBuf,
    /// What is served below `/hosted/`.
    pub hosted: PathBuf,
}

/// The settings of the web server. A change counts from its next start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub port: u16,
    /// An address, or a name of one; `0.0.0.0` for all.
    pub host: String,
    pub https: bool,
    pub https_port: u16,
    /// Clients that get a new connection for each request.
    pub no_keep_alive: Vec<String>,
    pub own: PathBuf,
    pub replacing: PathBuf,
    pub hosted: PathBuf,
    pub types: HashMap<String, String>,
    pub authenticate: bool,
    pub user: String,
    pub password: String,
    /// The address that needs no password.
    pub trusted_client: String,
    /// `level:secret`, with commas between.
    pub tokens: String,
    /// More names of the box, with commas between.
    pub host_names: String,
    pub logos: String,
}

impl Config {
    /// Reads the file, brings an old one up to date and writes it if that changed something.
    pub fn load(path: &Path, dirs: &Directories) -> Result<Self> {
        let file = KeyValues::load(path)?;
        let is_new = file.is_none();
        let mut file = file.unwrap_or_default();
        let mut changed = is_new | (!is_new && migrate(&mut file, dirs));
        if file.get("WebsiteMain.host").unwrap_or_default().is_empty() {
            changed |= file.set("WebsiteMain.host", ALL_ADDRESSES);
        }
        if is_new {
            write_defaults(&mut file, dirs);
        }
        let mut config = Self::read(&file, dirs);
        if config.logos.is_empty() {
            let places = [&config.replacing, &config.own, &config.hosted];
            let found = places.iter().map(|place| place.join("logos")).find(|logos| logos.exists());
            if let Some(logos) = found.as_deref().and_then(Path::to_str) {
                changed |= file.set("Tuxbox.LogosURL", logos);
                config.logos = logos.into();
            }
        }
        if changed {
            file.save(path)?;
        }
        Ok(config)
    }

    /// Writes what the menus on the TV can change; all else in the file stays.
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut file = KeyValues::load(path)?.unwrap_or_default();
        for (key, value) in [
            ("WebsiteMain.port", self.port.to_string()),
            ("WebsiteMain.host", self.host.clone()),
            ("WebsiteMain.https", self.https.to_string()),
            ("WebsiteMain.https_port", self.https_port.to_string()),
            ("mod_auth.authenticate", self.authenticate.to_string()),
            ("mod_auth.username", self.user.clone()),
            ("mod_auth.password", self.password.clone()),
            ("mod_auth.no_auth_client", self.trusted_client.clone()),
        ] {
            file.set(key, &value);
        }
        file.save(path)
    }

    fn read(file: &KeyValues, dirs: &Directories) -> Self {
        let text = |key: &str, default: &str| file.get(key).unwrap_or(default).to_owned();
        let on = |key: &str, default| file.get(key).map_or(default, |value| value != "false" && value != "0");
        // a port nobody can listen on is taken for the usual one
        let port =
            |key: &str, default| file.get(key).and_then(|v| trim(v).parse().ok()).filter(|p| *p > 0).unwrap_or(default);
        let dir = |key: &str, default: &Path| file.get(key).map_or(default.to_owned(), PathBuf::from);
        // one that an update moved away falls back to where the pages are now
        let own = Some(dir("WebsiteMain.directory", &dirs.own)).filter(|own| own.exists());
        Self {
            port: port("WebsiteMain.port", HTTP_PORT),
            host: text("WebsiteMain.host", ALL_ADDRESSES),
            https: on("WebsiteMain.https", true),
            https_port: port("WebsiteMain.https_port", HTTPS_PORT),
            no_keep_alive: list(&text("server.no_keep-alive_ips", "")),
            own: own.unwrap_or(dirs.own.clone()),
            replacing: dir("WebsiteMain.override_directory", &dirs.replacing),
            hosted: dir("WebsiteMain.hosted_directory", &dirs.hosted),
            types: Files::parse_types(&text("mod_sendfile.mime_types", TYPES)),
            authenticate: on("mod_auth.authenticate", false),
            user: text("mod_auth.username", "root"),
            password: text("mod_auth.password", ""),
            trusted_client: text("mod_auth.no_auth_client", ""),
            tokens: text("api.tokens", ""),
            host_names: text("server.host_names", ""),
            logos: text("Tuxbox.LogosURL", ""),
        }
    }

    /// The address to listen on, None for all of them, also when the name leads nowhere.
    pub fn address(&self) -> Option<IpAddr> {
        if ["", "*", ALL_ADDRESSES].contains(&self.host.as_str()) {
            return None;
        }
        // the old program listens on IPv4 only then
        (self.host.as_str(), 0).to_socket_addrs().ok()?.map(|address| address.ip()).find(IpAddr::is_ipv4)
    }

    pub fn files(&self) -> Files {
        Files {
            own: self.own.clone(),
            replacing: self.replacing.clone(),
            hosted: self.hosted.clone(),
            types: self.types.clone(),
            ..Files::default()
        }
    }
}

pub(crate) fn list(text: &str) -> Vec<String> {
    text.split(',').map(|item| trim(item).to_owned()).filter(|item| !item.is_empty()).collect()
}

/// The first file of a box shows what there is to set.
fn write_defaults(file: &mut KeyValues, dirs: &Directories) {
    let dir = |dir: &Path| dir.to_string_lossy().into_owned();
    for (key, value) in [
        ("configfile.version", VERSION.to_string()),
        ("WebsiteMain.port", HTTP_PORT.to_string()),
        ("WebsiteMain.https", "true".into()),
        ("WebsiteMain.https_port", HTTPS_PORT.to_string()),
        ("WebsiteMain.directory", dir(&dirs.own)),
        ("WebsiteMain.override_directory", dir(&dirs.replacing)),
        ("WebsiteMain.hosted_directory", dir(&dirs.hosted)),
        ("mod_auth.authenticate", "false".into()),
        ("mod_auth.username", "root".into()),
        ("mod_auth.password", String::new()),
        ("mod_auth.no_auth_client", String::new()),
        ("mod_sendfile.mime_types", TYPES.into()),
        ("server.no_keep-alive_ips", String::new()),
    ] {
        if !file.contains(key) {
            file.set(key, &value);
        }
    }
}

/// Whether that changed anything.
fn migrate(file: &mut KeyValues, dirs: &Directories) -> bool {
    let version = file.get("configfile.version").and_then(|v| trim(v).parse().ok()).unwrap_or(0);
    if version >= VERSION {
        return false;
    }
    if version == 0 {
        // from here on the keys have the names of today
        let old = std::mem::take(file);
        let own = dirs.own.to_string_lossy();
        file.set("webserver.websites", "WebsiteMain");
        for (key, before, default) in [
            ("server.log.loglevel", "LogLevel", Some("0")),
            ("WebsiteMain.port", "Port", Some("80")),
            ("WebsiteMain.directory", "PrivatDocRoot", Some(&*own)),
            ("WebsiteMain.override_directory", "PublicDocRoot", None),
            ("mod_auth.username", "AuthUser", Some("root")),
            ("mod_auth.password", "AuthPassword", Some("")),
            ("mod_auth.no_auth_client", "NoAuthClient", Some("")),
            ("mod_auth.authenticate", "Authenticate", Some("false")),
        ] {
            let given = old.get(before).filter(|value| default.is_some() || !value.is_empty());
            if let Some(value) = given.or(default) {
                file.set(key, value);
            }
        }
    }
    if (1..4).contains(&version) && file.get("WebsiteMain.hosted_directory").unwrap_or_default().is_empty() {
        file.set("WebsiteMain.hosted_directory", &dirs.hosted.to_string_lossy());
    }
    // the new web interface has files of more types
    file.set("mod_sendfile.mime_types", TYPES);
    for gone in ["mod_sendfile.sendAll", "Language.selected", "Language.directory"] {
        file.remove(gone);
    }
    file.set("configfile.version", &VERSION.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    fn load(dir: &TestDir, text: Option<&str>) -> (Config, KeyValues) {
        let path = dir.path().join("nhttpd.conf");
        let _ = std::fs::remove_file(&path);
        if let Some(text) = text {
            dir.write("nhttpd.conf", text);
        }
        let dirs = Directories { own: dir.path().join("own"), replacing: "/r".into(), hosted: "/h".into() };
        std::fs::create_dir_all(&dirs.own).unwrap();
        (Config::load(&path, &dirs).unwrap(), KeyValues::load(&path).unwrap().unwrap())
    }

    #[test]
    fn first_start() {
        let dir = TestDir::new();
        let (config, file) = load(&dir, None);
        assert_eq!((config.port, config.https, config.https_port, config.address()), (80, true, 443, None));
        assert_eq!((config.authenticate, config.user.as_str(), config.password.as_str()), (false, "root", ""));
        assert_eq!(config.types["webmanifest"], "application/manifest+json");
        assert_eq!((file.get("configfile.version"), file.get("WebsiteMain.host")), (Some("7"), Some("0.0.0.0")));
        assert_eq!(Config::read(&file, &Directories::default()), config);
    }

    #[test]
    fn values_and_unknown_keys() {
        let dir = TestDir::new();
        let text = "configfile.version=7\nWebsiteMain.host=127.0.0.1\nWebsiteMain.port=8081\nWebsiteMain.https=false\n\
                    WebsiteMain.directory=/none\nmod_auth.authenticate=1\nserver.no_keep-alive_ips=192.0.2.1, 192.0.2.2\n\
                    WebsiteMain.https_port=99999\nserver.chroot=/x\n";
        let (config, file) = load(&dir, Some(text));
        assert_eq!((config.port, config.https, config.https_port, config.authenticate), (8081, false, 443, true));
        assert_eq!(config.address(), Some([127, 0, 0, 1].into()));
        assert_eq!(config.own, dir.path().join("own"));
        assert_eq!(config.no_keep_alive, ["192.0.2.1", "192.0.2.2"]);
        // nothing to change, so the file is as it was
        assert_eq!(file, KeyValues::parse(text.as_bytes()));
    }

    #[test]
    fn old_files() {
        let dir = TestDir::new();
        let (config, file) = load(&dir, Some("Port=81\nAuthUser=me\nAuthPassword=x\nAuthenticate=true\nLogLevel=2\n"));
        assert_eq!((config.port, config.authenticate, config.user.as_str()), (81, true, "me"));
        assert_eq!((file.get("server.log.loglevel"), file.get("Port")), (Some("2"), None));

        let (config, file) = load(
            &dir,
            Some("configfile.version=5\nmod_sendfile.mime_types=a:b\nLanguage.selected=x\nWebsiteMain.host=\nk=v\n"),
        );
        assert!(config.types.contains_key("svg"));
        let get = |key| file.get(key);
        assert_eq!((get("Language.selected"), get("k"), get("WebsiteMain.host")), (None, Some("v"), Some("0.0.0.0")));
    }

    #[test]
    fn logos_are_found() {
        let dir = TestDir::new();
        dir.write("own/logos/x.png", "");
        let (config, file) = load(&dir, None);
        assert_eq!(config.logos, dir.path().join("own/logos").to_str().unwrap());
        assert_eq!(file.get("Tuxbox.LogosURL"), Some(config.logos.as_str()));
    }

    #[test]
    fn saving_keeps_all_else() {
        let dir = TestDir::new();
        let (mut config, _) = load(&dir, Some("configfile.version=7\napi.tokens=abc\nWebsiteMain.port=80\n"));
        (config.port, config.authenticate, config.password) = (8081, true, "a=b".into());
        let path = dir.path().join("nhttpd.conf");
        config.save(&path).unwrap();
        let file = KeyValues::load(&path).unwrap().unwrap();
        assert_eq!((file.get("api.tokens"), file.get("mod_auth.password")), (Some("abc"), Some("a=b")));
        assert_eq!(Config::read(&file, &Directories::default()).port, 8081);
    }
}
