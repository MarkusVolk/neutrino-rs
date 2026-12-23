//! The lists of web channels: which ones there are, and the thread that loads those from the network.

use crate::plugins::directory;
use nn_config::lists::Sources;
use nn_config::{Settings, table};
use nn_dvb::webchannels::{WebList, ending};
use nn_epg::xmltv::Cache;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

const ENDINGS: [&str; 4] = ["xml", "m3u", "m3u8", "tv"];
/// Where the last download of an address is kept.
pub const KEPT: &str = "/var/cache/neutrino";
/// The setting with the directory of the scripts that several others use.
pub const SCRIPTS: &str = "livestreamScriptPath";
/// When to try again what could not be loaded, for a network that comes later than the program.
const AGAIN: [u64; 3] = [10, 30, 300];

/// The user's directory and that of the system.
pub fn folders(radio: bool) -> [PathBuf; 2] {
    let names = if radio { ["WEBRADIODIR_VAR", "WEBRADIODIR"] } else { ["WEBTVDIR_VAR", "WEBTVDIR"] };
    names.map(|name| directory(name, Path::new("")).unwrap_or_default().into())
}

pub fn of(radio: bool) -> Sources {
    if radio { Sources::WebRadio } else { Sources::WebTv }
}

fn is_remote(source: &str) -> bool {
    source.contains("://")
}

/// The lists that lie in the directories, those of the user first.
pub fn found(folders: &[PathBuf]) -> Vec<String> {
    let mut all = Vec::new();
    for folder in folders {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let paths = entries.map(|entry| entry.path().to_string_lossy().into_owned());
        let mut paths: Vec<String> = paths.filter(|path| ENDINGS.contains(&ending(path).as_str())).collect();
        paths.sort();
        all.extend(paths);
    }
    all
}

/// Every list once; one from the directories only if there is no other with its name before it.
fn sources(own: Vec<String>, found: Vec<String>) -> Vec<String> {
    let name = |source: &String| source.rsplit('/').next().unwrap_or("").to_owned();
    let mut all: Vec<String> = Vec::new();
    for source in own {
        if !all.contains(&source) {
            all.push(source);
        }
    }
    for source in found {
        if !all.iter().any(|known| name(known) == name(&source)) {
            all.push(source);
        }
    }
    all
}

/// The lists of the settings, of other boxes and of the directories, with whether they are for the radio.
pub fn wanted(settings: &Settings, boxes: &[String]) -> Vec<(String, bool)> {
    let of_mode = |radio: bool| {
        let auto = if radio { table::WEBRADIO_XML_AUTO } else { table::WEBTV_XML_AUTO };
        let found = if settings.get(auto) { found(&folders(radio)) } else { Vec::new() };
        let mode = if radio { "radio" } else { "tv" };
        let mut own = settings.sources(of(radio));
        if settings.get(table::WEBTV_BOX_TUNERS) {
            own.extend(boxes.iter().map(|host| format!("http://{host}/control/xmltv.m3u?mode={mode}&dvb=1")));
        }
        sources(own, found).into_iter().map(move |source| (source, radio))
    };
    of_mode(false).chain(of_mode(true)).collect()
}

/// Those of one page.
pub fn wanted_of(settings: &Settings, of: Sources) -> Vec<String> {
    match of {
        Sources::Guides => settings.sources(of),
        _ => wanted(settings, &[])
            .into_iter()
            .filter(|(_, radio)| *radio == (of == Sources::WebRadio))
            .map(|(s, _)| s)
            .collect(),
    }
}

/// What came from the network since the start.
#[derive(Default)]
pub struct Loaded {
    lists: HashMap<String, Vec<u8>>,
    /// Ends the thread that loads them.
    stop: Arc<AtomicBool>,
}

/// A list from the network, new or other than before.
#[derive(Debug)]
pub struct News(pub String, pub Vec<u8>);

/// Fetches an address, within so many seconds and with at most this size.
pub fn curl(address: &str, seconds: u32, size: &str) -> Command {
    let mut command = Command::new("curl");
    command.args(["-sSfLg", "--compressed", "--proto", "=http,https", "--max-redirs", "10", "--connect-timeout", "10"]);
    command.args(["--max-filesize", size, "--max-time", &seconds.to_string(), "-A", "neutrino-rs", "--url", address]);
    command.stdin(Stdio::null());
    command
}

fn load(address: &str) -> io::Result<Vec<u8>> {
    let output = curl(address, 60, "32M").output()?;
    if output.status.success() && !output.stdout.is_empty() {
        return Ok(output.stdout);
    }
    Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim_end().to_owned()))
}

impl Loaded {
    /// All that can be read without the network. One that is broken is left out.
    pub fn read(&self, wanted: &[(String, bool)]) -> Vec<WebList> {
        let cache = Cache::open(Path::new(KEPT));
        let read = |(source, radio): &(String, bool)| {
            let data = if is_remote(source) {
                // one that is still to come is no problem
                let kept = || std::fs::read(cache.as_ref()?.path(source)).ok();
                self.lists.get(source).cloned().or_else(kept)?
            } else {
                match std::fs::read(source) {
                    Err(e) => {
                        eprintln!("[web channels] {source}: {e}");
                        return None;
                    }
                    Ok(data) => data,
                }
            };
            WebList::read(source, data, *radio).inspect_err(|e| eprintln!("[web channels] {source}: {e}")).ok()
        };
        wanted.iter().filter_map(read).collect()
    }

    /// Loads those of the network, in place of what is still being loaded.
    pub fn load(&mut self, wanted: &[(String, bool)], tell: impl Fn(News) + Send + 'static) -> io::Result<()> {
        self.stop.store(true, Relaxed);
        self.stop = Arc::default();
        let stop = self.stop.clone();
        let mut missing: Vec<String> =
            wanted.iter().map(|(source, _)| source).filter(|s| is_remote(s)).cloned().collect();
        missing.sort();
        missing.dedup();
        if missing.is_empty() {
            return Ok(());
        }
        let load = move || {
            for wait in AGAIN.map(Some).into_iter().chain([None]) {
                missing.retain(|source| {
                    if stop.load(Relaxed) {
                        return false;
                    }
                    let loaded = load(source).inspect_err(|e| eprintln!("[web channels] {source}: {e}"));
                    let Ok(data) = loaded else { return true };
                    if !stop.load(Relaxed) {
                        tell(News(source.clone(), data));
                    }
                    false
                });
                let Some(wait) = wait.filter(|_| !missing.is_empty()) else { return };
                std::thread::sleep(Duration::from_secs(wait));
            }
        };
        std::thread::Builder::new().name("web channels".into()).spawn(load).map(drop)
    }

    /// Whether it says something new.
    pub fn take(&mut self, News(source, data): News) -> bool {
        let cache = Cache::open(Path::new(KEPT));
        let before = self.lists.get(&source).cloned();
        let before = before.or_else(|| std::fs::read(cache.as_ref()?.path(&source)).ok());
        let is_new = before.as_ref() != Some(&data);
        if let Some(cache) = cache.filter(|_| is_new)
            && let Err(e) = cache.keep(&source, &data)
        {
            eprintln!("[web channels] {source}: {e}");
        }
        self.lists.insert(source, data);
        is_new
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// The script with this name, that of the user before that of the system.
pub fn script(name: &str, radio: bool) -> Option<PathBuf> {
    let of_mode = |radio| folders(radio).into_iter();
    let mut places: Vec<PathBuf> = of_mode(radio).chain(of_mode(!radio)).map(|folder| folder.join(name)).collect();
    if name.contains('/') {
        places = vec![name.into()];
    }
    places.into_iter().find(|path| path.extension().is_some_and(|ending| ending == "lua") && path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_the_user_goes_before_one_of_the_system() {
        let texts = |list: &[&str]| list.iter().map(|text| (*text).to_owned()).collect::<Vec<_>>();
        let own = texts(&["http://x/a.m3u", "/mine/sport.xml", "http://x/a.m3u"]);
        let found = texts(&["/etc/a.xml", "/usr/a.xml", "/usr/sport.xml", "/usr/b.xml"]);
        assert_eq!(sources(own, found), ["http://x/a.m3u", "/mine/sport.xml", "/etc/a.xml", "/usr/b.xml"]);
    }
}
