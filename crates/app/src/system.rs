//! What the program and the scripts that start and stop the box tell each other.

use crate::state::Exit;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

/// There while the box is in standby.
const STANDBY: &str = "/tmp/.standby";
/// When the box has to start again.
const NEXT_START: &str = "/tmp/.timer";
/// Made by the init process when the clock has started the box.
const WOKEN: &str = "/tmp/.timer_wakeup";
const START_IN_STANDBY: &str = "/var/etc/.power_standby";
const FRONT: &str = "/proc/stb/fp";
/// The one of the viewer goes first.
const SCRIPTS: [&str; 2] = ["/var/tuxbox/control", "/usr/share/tuxbox/neutrino/control"];

pub fn mark_standby(on: bool) {
    let _ = if on { std::fs::write(STANDBY, "") } else { std::fs::remove_file(STANDBY) };
}

/// The clock of the box has started it. To be asked once.
pub fn woken_by_clock() -> bool {
    match std::fs::read_to_string(Path::new(FRONT).join("was_timer_wakeup")) {
        Ok(text) => text.trim().parse::<u32>().is_ok_and(|woken| woken > 0),
        Err(_) => std::fs::remove_file(WOKEN).is_ok(),
    }
}

/// Somebody wants the box to start in standby this time.
pub fn standby_wanted() -> bool {
    std::fs::remove_file(START_IN_STANDBY).is_ok()
}

/// Has the box start at a time, 0 for never.
pub fn set_next_start(at: i64, now: i64) {
    let front = Path::new(FRONT);
    if at > 0 && front.exists() {
        for (name, value) in [("wakeup_time", at), ("rtc", now), ("rtc_offset", nn_hal::zone_offset(now))] {
            if let Err(e) = std::fs::write(front.join(name), value.to_string()) {
                eprintln!("[power] {name}: {e}");
            }
        }
    }
    // the lamps and their brightness are for other boxes
    if let Err(e) = write(NEXT_START.as_ref(), &format!("{at}\n0\n0\n")) {
        eprintln!("[power] {NEXT_START}: {e}");
    }
}

/// Never through a link that somebody else left under this name.
fn write(path: &Path, text: &str) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o644).custom_flags(nn_hal::NO_LINK);
    options.open(path)?.write_all(text.as_bytes())
}

fn action_file() -> PathBuf {
    let named = std::env::var_os("NEUTRINO_EXIT_ACTION_FILE").filter(|name| !name.is_empty());
    named.map_or_else(|| "/tmp/neutrino.exit-action".into(), PathBuf::from)
}

pub fn forget_exit() {
    let _ = std::fs::remove_file(action_file());
}

/// Tells the script that started the program what to do now. The answer is the status to end with.
pub fn tell_exit(exit: Exit) -> u8 {
    let (name, code) = match exit {
        Exit::Quit => ("none", 0),
        Exit::PowerOff => ("poweroff", 1),
        Exit::Reboot => ("reboot", 2),
        Exit::Restart => ("restart", 3),
    };
    let told = write(&action_file(), &format!("{name}\n")).inspect_err(|e| {
        eprintln!("[power] {}: {e}", action_file().display());
        forget_exit();
    });
    let posix = std::env::var("NEUTRINO_EXIT_CODES").is_ok_and(|mode| mode == "posix");
    if told.is_ok() && posix { 0 } else { code }
}

/// Where the sound goes, by the number of the setting. WirePlumber switches to it and keeps it.
pub fn choose_output(data: &Path, number: i64) {
    const KINDS: [&str; 6] = ["auto", "hdmi", "spdif", "analog", "usb", "bt"];
    let Some(kind) = usize::try_from(number).ok().and_then(|at| KINDS.get(at)) else { return };
    // otherwise it is the choice of the desktop
    if !nn_hal::is_root() {
        return;
    }
    let mut command = Command::new("wpexec");
    command.arg(data.join("scripts/audio-output.lua")).arg(format!("{{\"output\":\"{kind}\"}}"));
    // another profile of a card takes a moment
    std::thread::spawn(move || match command.stdin(Stdio::null()).status() {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("[sound] output: {status}"),
        Err(e) => eprintln!("[sound] output: {e}"),
    });
}

/// Runs the scripts of the box, one after the other.
pub struct Scripts {
    names: Option<Sender<&'static str>>,
    thread: Option<JoinHandle<()>>,
}

impl Scripts {
    pub fn start() -> io::Result<Self> {
        let (names, wanted) = mpsc::channel::<&str>();
        let thread = std::thread::Builder::new().name("scripts".into()).spawn(move || {
            for name in wanted {
                let Some(script) = SCRIPTS.iter().map(|dir| Path::new(dir).join(name)).find(|path| path.exists())
                else {
                    continue;
                };
                match Command::new(&script).status() {
                    Ok(status) if status.success() => {}
                    Ok(status) => eprintln!("[script] {name}: {status}"),
                    Err(e) => eprintln!("[script] {name}: {e}"),
                }
            }
        })?;
        Ok(Self { names: Some(names), thread: Some(thread) })
    }

    pub fn run(&self, name: &'static str) {
        if let Some(names) = &self.names {
            let _ = names.send(name);
        }
    }
}

/// Waits until all have run.
impl Drop for Scripts {
    fn drop(&mut self) {
        self.names = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
