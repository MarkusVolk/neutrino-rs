//! The browser for HbbTV, a program of its own. It gets the remote and sends its pictures to libstb-hal; a socket
//! carries lines of text both ways.

use crate::state::hbbtv::Launch;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long it may take to end.
const PATIENCE: Duration = Duration::from_secs(2);
const LOOK: Duration = Duration::from_millis(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Said(String),
    /// It has closed its side, and is as good as gone.
    Gone,
}

/// What does not change from one application to the next.
#[derive(Clone, Debug)]
pub struct Setup {
    program: PathBuf,
    /// Where logins and consents are.
    data: PathBuf,
    render_node: String,
    is_windowed: bool,
}

impl Setup {
    /// None without a browser on this box.
    pub fn find(config: &Path, render_node: String, is_windowed: bool) -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        let program = std::env::split_paths(&path).map(|dir| dir.join("neutrino-hbbtv")).find(|file| file.is_file())?;
        Some(Self { program, data: config.join("hbbtv"), render_node, is_windowed })
    }

    fn command(&self, launch: &Launch, language: &str) -> Command {
        let mut command = Command::new(&self.program);
        command.args([&launch.url, &launch.channel]).stdin(Stdio::null());
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("NEUTRINO_HBBTV_") && name != "NEUTRINO_HBBTV_DEBUG" {
                command.env_remove(name);
            }
        }
        let mut set = |name: &str, value: &OsStr| {
            if !value.is_empty() {
                command.env(name, value);
            }
        };
        let own = launch.own.as_ref();
        let data = own.map(|own| &own.data).filter(|data| !data.is_empty());
        set("XDG_DATA_HOME", data.map_or(self.data.as_os_str(), OsStr::new));
        set("NEUTRINO_HBBTV_PAGE_KEYS", if own.is_some_and(|own| own.is_app) { "hbbtv" } else { "" }.as_ref());
        set("NEUTRINO_HBBTV_APPS", launch.others.as_ref());
        set("NEUTRINO_HBBTV_RENDER_NODE", self.render_node.as_ref());
        set("NEUTRINO_HBBTV_KEYS", if self.is_windowed { "forward" } else { "" }.as_ref());
        set("NEUTRINO_HBBTV_START_KEY", launch.start_key.map(|key| key.to_string()).unwrap_or_default().as_ref());
        set("NEUTRINO_HBBTV_BAR", launch.bar.as_ref());
        let languages = if language == "en" { "en".to_owned() } else { format!("{language},en") };
        set("NEUTRINO_HBBTV_LANGUAGES", languages.as_ref());
        // also without a script it tells a page from an application of the channel
        if let Some(own) = own {
            command.env("NEUTRINO_HBBTV_PAGE", &own.script);
        }
        command
    }
}

pub struct Browser {
    child: Child,
    control: UnixStream,
    reader: Option<JoinHandle<()>>,
}

impl Browser {
    /// `display` is where its pictures go. `tell` runs on a thread of its own.
    pub fn start(
        setup: &Setup,
        launch: &Launch,
        language: &str,
        display: Option<OwnedFd>,
        tell: impl Fn(News) + Send + 'static,
    ) -> io::Result<Self> {
        let (control, theirs) = UnixStream::pair()?;
        // a browser that hangs is not to hold up the box
        control.set_write_timeout(Some(Duration::from_millis(50)))?;
        let mut command = setup.command(launch, language);
        command.env("NEUTRINO_HBBTV_FD", theirs.as_raw_fd().to_string());
        let mut files = vec![OwnedFd::from(theirs)];
        if let Some(display) = display {
            command.env("NEUTRINO_HBBTV_DISPLAY", display.as_raw_fd().to_string());
            files.push(display);
        }
        nn_hal::child::hand_to(&mut command, files);
        let lines = BufReader::new(control.try_clone()?);
        let child = command.spawn()?;
        // its ends of the sockets are to be only with it
        drop(command);
        let read = move || {
            for line in lines.split(b'\n').map_while(Result::ok) {
                tell(News::Said(String::from_utf8_lossy(&line).into_owned()));
            }
            tell(News::Gone);
        };
        let mut browser = Self { child, control, reader: None };
        browser.reader = Some(std::thread::Builder::new().name("browser".into()).spawn(read)?);
        Ok(browser)
    }

    pub fn say(&self, line: &str) {
        if let Err(e) = (&self.control).write_all(format!("{line}\n").as_bytes()) {
            println!("[hbbtv] {e}");
        }
    }
}

/// It ends when its socket does.
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.control.shutdown(Shutdown::Both);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        for _ in 0..PATIENCE.as_millis() / LOOK.as_millis() {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(LOOK);
        }
        println!("[hbbtv] the browser did not end by itself");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc;

    #[test]
    fn speaks_with_the_program() {
        let dir = std::env::temp_dir().join(format!("nn-browser-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("neutrino-hbbtv");
        let script = "#!/bin/bash\nexec 7<&$NEUTRINO_HBBTV_FD 8>&$NEUTRINO_HBBTV_FD\n\
            echo \"$1|$2|$NEUTRINO_HBBTV_LANGUAGES|$NEUTRINO_HBBTV_START_KEY|$NEUTRINO_HBBTV_KEYS|$NEUTRINO_HBBTV_BAR\" >&8\n\
            read -r line <&7; echo \"got $line\" >&8\nread -r line <&7\n";
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let setup = Setup { program, data: dir.clone(), render_node: String::new(), is_windowed: true };
        let launch = Launch {
            url: "http://tv.example/".into(),
            channel: "1.2.3:One".into(),
            others: String::new(),
            start_key: Some(403),
            bar: "look".into(),
            own: None,
        };
        let (sender, news) = mpsc::channel();
        let browser = Browser::start(&setup, &launch, "de", None, move |n| sender.send(n).unwrap()).unwrap();
        let next = || news.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), News::Said("http://tv.example/|1.2.3:One|de,en|403|forward|look".into()));
        browser.say("key 28");
        assert_eq!(next(), News::Said("got key 28".into()));
        // the end of the socket ends it
        let begun = std::time::Instant::now();
        drop(browser);
        assert!(begun.elapsed() < Duration::from_secs(1));
        assert_eq!(next(), News::Gone);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
