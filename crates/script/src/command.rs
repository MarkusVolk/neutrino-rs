use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};

use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

use crate::Abort;

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub stdout: Vec<u8>,
    /// The exit code, or 128 and the signal, as the shell counts.
    pub code: i32,
}

/// Runs the programs a script starts, on the thread of the plugin.
pub trait Commands: Send {
    /// Runs a shell command to its end, or until the abort.
    fn run(&self, command: &OsStr, abort: &Abort) -> io::Result<Output>;

    /// The same without its output. What it has put into the background goes on afterwards.
    fn execute(&self, command: &OsStr, abort: &Abort) -> io::Result<i32>;
}

pub struct Shell;

impl Commands for Shell {
    fn run(&self, command: &OsStr, abort: &Abort) -> io::Result<Output> {
        run(command, abort, Stdio::piped())
    }

    fn execute(&self, command: &OsStr, abort: &Abort) -> io::Result<i32> {
        run(command, abort, Stdio::inherit()).map(|output| output.code)
    }
}

fn run(command: &OsStr, abort: &Abort, stdout: Stdio) -> io::Result<Output> {
    // a group of its own, so that an abort also ends what the shell has started
    let mut child =
        Command::new("/bin/sh").arg("-c").arg(command).stdin(Stdio::null()).stdout(stdout).process_group(0).spawn()?;
    let pid = Pid::from_child(&child);
    let kill = move || {
        let _ = kill_process_group(pid, Signal::KILL);
    };
    let waiting = abort.during(kill);
    if waiting.is_none() {
        kill();
    }
    let mut stdout = Vec::new();
    let read = child.stdout.take().map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut stdout));
    // the child stays a zombie until the abort has let go of its pid
    while let Err(rustix::io::Errno::INTR) = waitid(WaitId::Pid(pid), WaitIdOptions::EXITED | WaitIdOptions::NOWAIT) {}
    drop(waiting);
    let status = child.wait()?;
    read?;
    let code = status.code().or_else(|| status.signal().map(|s| 128 + s)).unwrap_or(-1);
    Ok(Output { stdout, code })
}

#[cfg(test)]
mod tests {
    use super::*;

    // these start /bin/sh with its builtins only
    #[test]
    fn output_and_code() {
        let out = Shell.run(OsStr::new("echo one; exit 3"), &Abort::default()).unwrap();
        assert_eq!((out.stdout.as_slice(), out.code), (b"one\n".as_slice(), 3));
    }

    #[test]
    fn the_background_goes_on() {
        let begun = std::time::Instant::now();
        assert_eq!(Shell.execute(OsStr::new("sleep 2 & exit 4"), &Abort::default()).unwrap(), 4);
        assert!(begun.elapsed().as_secs() < 2);
    }

    #[test]
    fn abort_before_and_during() {
        let abort = std::sync::Arc::new(Abort::default());
        let other = abort.clone();
        let firing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            other.fire();
        });
        assert_eq!(Shell.run(OsStr::new("while :; do :; done"), &abort).unwrap().code, 128 + 9);
        firing.join().unwrap();
        assert_eq!(Shell.run(OsStr::new("while :; do :; done"), &abort).unwrap().code, 128 + 9);
    }
}
