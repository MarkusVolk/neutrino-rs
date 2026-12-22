//! A program that has the whole display, a game for instance.

use nn_hal::{ExitKey, child};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Some take a while for what they have to write.
const PATIENCE: Duration = Duration::from_secs(15);
const STEP: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Start {
        script: PathBuf,
        args: Vec<OsString>,
        /// The viewer ends it with the exit key, which it does not know itself.
        exit_key: bool,
    },
    /// It may ask before it ends.
    AskToEnd,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    ExitKey,
    /// With its exit code, None if a signal has ended it.
    Ended(Option<i32>),
}

pub struct Programs {
    running: Option<(Sender<bool>, JoinHandle<()>)>,
}

impl Programs {
    pub fn new() -> Self {
        Self { running: None }
    }

    pub fn start(
        &mut self,
        script: PathBuf,
        args: Vec<OsString>,
        exit_key: bool,
        tell: impl Fn(News) + Send + 'static,
    ) -> io::Result<()> {
        self.finish();
        let mut command = Command::new("/bin/sh");
        command.arg(script).args(args).stdin(Stdio::null());
        child::in_own_session(&mut command);
        let child = command.spawn()?;
        let (sender, orders) = mpsc::channel();
        let keys = exit_key.then(ExitKey::open);
        let watcher = std::thread::Builder::new().name("program".into());
        self.running = Some((sender, watcher.spawn(move || watch(child, keys, &orders, tell))?));
        Ok(())
    }

    /// By force after a while, if it must not ask.
    pub fn end(&self, may_ask: bool) {
        if let Some((orders, _)) = &self.running {
            let _ = orders.send(may_ask);
        }
    }

    /// Ends it and waits for that.
    pub fn finish(&mut self) {
        self.end(false);
        if let Some((_, watcher)) = self.running.take() {
            let _ = watcher.join();
        }
    }
}

fn watch(mut child: std::process::Child, mut keys: Option<ExitKey>, orders: &Receiver<bool>, tell: impl Fn(News)) {
    let mut kill_at = None;
    loop {
        // its number is its own until it was waited for, which happens nowhere else
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => return tell(News::Ended(status.code())),
            Err(e) => {
                eprintln!("[program] {e}");
                return tell(News::Ended(None));
            }
        }
        if keys.as_mut().is_some_and(ExitKey::was_pressed) {
            tell(News::ExitKey);
        }
        match orders.recv_timeout(STEP) {
            Ok(may_ask) => {
                child::end_group(child.id(), false);
                if !may_ask {
                    kill_at.get_or_insert(Instant::now() + PATIENCE);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(STEP),
        }
        if kill_at.is_some_and(|at| at <= Instant::now()) {
            eprintln!("[program] did not end, killed");
            child::end_group(child.id(), true);
            kill_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(name: &str, script: &str) -> (Programs, Receiver<News>, PathBuf) {
        let file = std::env::temp_dir().join(format!("nn-program-{}-{name}.sh", std::process::id()));
        std::fs::write(&file, script).unwrap();
        let (sender, news) = mpsc::channel();
        let mut programs = Programs::new();
        let tell = move |n| {
            let _ = sender.send(n);
        };
        programs.start(file.clone(), vec!["a b".into()], false, tell).unwrap();
        (programs, news, file)
    }

    fn next(news: &Receiver<News>) -> News {
        news.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn ends_by_itself_and_with_what_it_started() {
        let (_programs, news, file) = start("itself", "test \"$1\" = 'a b' && exit 3");
        assert_eq!(next(&news), News::Ended(Some(3)));
        std::fs::remove_file(file).unwrap();

        let (mut programs, news, file) = start("told", "sleep 60 & wait");
        programs.end(true);
        assert_eq!(next(&news), News::Ended(None));
        programs.finish();
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn may_go_on_when_asked() {
        // the trap needs a moment to be set
        let script = "trap 'n=$((n+1)); [ $n = 2 ] && exit 7' TERM; while :; do sleep 0.05; done";
        let (programs, news, file) = start("asked", script);
        std::thread::sleep(Duration::from_millis(500));
        programs.end(true);
        assert!(news.recv_timeout(Duration::from_millis(500)).is_err());
        programs.end(true);
        assert_eq!(next(&news), News::Ended(Some(7)));
        std::fs::remove_file(file).unwrap();
    }
}
