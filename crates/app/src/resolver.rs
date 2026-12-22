//! Finds the streams of what a page wants to play. The command of the plugin takes seconds for it, so it runs beside
//! the main loop.

use nn_script::{Abort, Commands, Shell};
use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;

/// What the command has found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The video, and the sound if it comes from elsewhere.
    pub addresses: Vec<String>,
    pub title: Option<String>,
    /// The heights of the picture there are to choose from.
    pub heights: Vec<String>,
    /// The parts to leave out.
    pub skips: Vec<(Duration, Duration)>,
}

impl Found {
    pub fn parse(text: &str) -> Self {
        let mut found = Self::default();
        for line in text.lines().filter(|line| !line.is_empty()) {
            if line.starts_with("http") {
                found.addresses.push(line.into());
            } else if let Some(title) = line.strip_prefix("title ") {
                found.title = Some(title.into());
            } else if line.bytes().all(|b| b.is_ascii_digit()) {
                found.heights.push(line.into());
            } else {
                found.skips.extend(part(line));
            }
        }
        found
    }
}

/// Two numbers of seconds.
fn part(line: &str) -> Option<(Duration, Duration)> {
    let mut numbers = line.split_whitespace().map(|n| Duration::try_from_secs_f64(n.parse().ok()?).ok());
    let (from, to) = (numbers.next()??, numbers.next()??);
    (from < to).then_some((from, to))
}

/// As one word of the shell, whatever is in it.
pub fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// One command at a time.
#[derive(Default)]
pub struct Resolver(Option<Arc<Abort>>);

impl Resolver {
    /// Ends the one before. `tell` runs on a thread of its own, and not at all when the command was ended.
    pub fn run(&mut self, command: String, tell: impl FnOnce(String) + Send + 'static) -> std::io::Result<()> {
        self.stop();
        let abort = Arc::new(Abort::default());
        self.0 = Some(abort.clone());
        let work = move || {
            let output = Shell.run(OsStr::new(&command), &abort).unwrap_or_else(|e| {
                eprintln!("[resolver] {e}");
                nn_script::Output::default()
            });
            if !abort.is_set() {
                tell(String::from_utf8_lossy(&output.stdout).into_owned());
            }
        };
        std::thread::Builder::new().name("resolver".into()).spawn(work).map(drop)
    }

    pub fn stop(&mut self) {
        if let Some(abort) = self.0.take() {
            abort.fire();
        }
    }
}

impl Drop for Resolver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{RecvTimeoutError, channel};

    #[test]
    fn reads_what_the_command_says() {
        let text =
            "http://tv.example/v\nhttps://tv.example/a\ntitle A film\n\n1080\n720\n1.5 20\n9 3\nnan 4\nwarning 5\n";
        let found = Found::parse(text);
        assert_eq!(found.addresses, ["http://tv.example/v", "https://tv.example/a"]);
        assert_eq!((found.title.as_deref(), found.heights.len()), (Some("A film"), 2));
        assert_eq!(found.skips, [(Duration::from_millis(1500), Duration::from_secs(20))]);
        assert_eq!(Found::parse(""), Found::default());
    }

    #[test]
    fn runs_one_command_at_a_time() {
        let (sender, told) = channel();
        let mut resolver = Resolver::default();
        let first = sender.clone();
        resolver.run("sleep 1000".into(), move |_| first.send("first".into()).unwrap()).unwrap();
        // the page chooses the words, but not the command
        let command = format!("echo {}", quoted("it's $HOME; `id`"));
        resolver.run(command, move |text| sender.send(text).unwrap()).unwrap();
        let wait = Duration::from_secs(10);
        assert_eq!(told.recv_timeout(wait).unwrap(), "it's $HOME; `id`\n");
        assert_eq!(told.recv_timeout(wait), Err(RecvTimeoutError::Disconnected));
    }
}
