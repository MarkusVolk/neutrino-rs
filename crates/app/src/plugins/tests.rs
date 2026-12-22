use super::*;
use crate::state::Content;
use nn_script::{Abort, Commands, Output, Shell};
use nn_ui::Action;
use std::ffi::OsStr;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

const PATIENCE: Duration = Duration::from_secs(20);

/// The program without its picture and tuner.
struct Bench {
    state: State,
    plugins: Plugins,
    rings: Receiver<()>,
    /// One more than there are plugin threads.
    alive: Arc<()>,
    dir: PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    /// None where the font of the old program is not at hand.
    fn new<C: Commands + 'static>(name: &str, commands: impl Fn() -> C + 'static) -> Option<Self> {
        let state = crate::state::tests::state(&format!("plugins-{name}"))?;
        let dir = std::env::temp_dir().join(format!("nn-plugins-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ring, rings) = channel();
        let alive = Arc::new(());
        let thread = alive.clone();
        let plugins = Plugins::new(Vec::new(), move |script| {
            let (ring, thread) = (ring.clone(), thread.clone());
            Plugin::start(script, commands(), move || {
                let _ = (&thread, ring.send(()));
            })
        });
        Some(Self { state, plugins, rings, alive, dir })
    }

    fn write(&mut self, name: &str, script: &str) -> PathBuf {
        let file = self.dir.join(name).with_extension("lua");
        std::fs::write(&file, script).unwrap();
        std::fs::write(file.with_extension("cfg"), format!("type=4\nname={name}\nname.deutsch=Das {name}\n")).unwrap();
        self.plugins.found = find(&self.dir, self.state.language()).unwrap();
        file
    }

    /// As the main loop does; returns what is left for the picture and the sound.
    fn run(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        let mut rest = Vec::new();
        for effect in effects {
            match effect {
                Effect::StartPlugin(script) => {
                    let effects = self.plugins.start(&script, &mut self.state);
                    rest.extend(self.run(effects));
                }
                Effect::Answer(answer) => self.plugins.answer(answer),
                Effect::AbortPlugin => self.plugins.abort(),
                other => rest.push(other),
            }
        }
        rest
    }

    fn start(&mut self, script: &Path) {
        self.run(vec![Effect::StartPlugin(script.into())]);
    }

    fn act(&mut self, action: Action) -> Vec<Effect> {
        let effects = self.state.act(action);
        self.run(effects)
    }

    /// Until the top of the screen reads like this, and answers are wanted if it asks.
    fn wait(&mut self, top: &str) {
        let deadline = Instant::now() + PATIENCE;
        let works = top.is_empty() || top.starts_with("hint");
        while self.top() != top || self.state.asks() == works {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(self.rings.recv_timeout(left).is_ok(), "waited for `{top}`, there is `{}`", self.top());
            let effects = self.plugins.pump(&mut self.state);
            self.run(effects);
        }
    }

    fn top(&self) -> String {
        let first = |face: &str| face.lines().next().unwrap_or_default().to_owned();
        match self.state.top() {
            None => String::new(),
            Some(Content::Menu { face, .. }) => format!("menu {}", first(face)),
            Some(Content::Message { screen, .. }) => format!("message {}", screen.text()),
            Some(Content::Hint { screen, .. }) => format!("hint {}", screen.text()),
            Some(Content::Notice(screen)) => format!("notice {}: {}", screen.title(), screen.text()),
            Some(Content::Input(screen)) => format!("input {}", screen.text()),
            Some(_) => "other".into(),
        }
    }

    /// Goes down to an item and presses OK, as with a small remote.
    fn choose(&mut self, name: &str) {
        for _ in 0..30 {
            let Some(Content::Menu { screen, .. }) = self.state.top() else { panic!("no menu but {}", self.top()) };
            if screen.selected().is_some_and(|i| screen.items()[i].name == name) {
                self.act(Action::Confirm);
                return;
            }
            self.act(Action::Down);
        }
        panic!("no {name} in {}", self.top());
    }

    fn threads_end(&self) {
        let deadline = Instant::now() + PATIENCE;
        // the launcher and the bench have one each
        while Arc::strong_count(&self.alive) > 2 {
            assert!(Instant::now() < deadline, "the plugin still runs");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// `neutrino-moonlight` for a network with two computers.
#[derive(Clone)]
struct Moonlight {
    paired: Arc<Mutex<bool>>,
    /// Pairing takes until this is rung.
    entered: Arc<Mutex<Receiver<()>>>,
}

impl Commands for Moonlight {
    fn run(&self, command: &OsStr, _: &Abort) -> io::Result<Output> {
        let command = command.to_str().unwrap().strip_suffix(" 2>&1; echo \"rc=$?\"").unwrap();
        let mut paired = self.paired.lock().unwrap();
        let (out, rc) = match command.strip_prefix("neutrino-moonlight ").unwrap() {
            "find" => ("192.0.2.1\tattic\n192.0.2.2\tdesk\n", 0),
            "paired" => ("", i32::from(!*paired)),
            "apps" | "sync" if *paired => ("Desktop\nIt's a game\n", 0),
            "host" | "apps" => ("", 0),
            "pair '192.0.2.9'" => ("1234\n", 0),
            "pair '192.0.2.2'" => ("no route", 1),
            "pair-wait" => {
                self.entered.lock().unwrap().recv_timeout(PATIENCE).unwrap();
                *paired = true;
                ("", 0)
            }
            "unpair" => {
                *paired = false;
                ("", 0)
            }
            other => panic!("unexpected command {other}"),
        };
        Ok(Output { stdout: format!("{out}rc={rc}\n").into_bytes(), code: 0 })
    }
}

#[test]
fn moonlight_runs_unmodified() {
    let layer = "bitbake-builds/master/layers/meta-neutrino/recipes-neutrino";
    let script = std::env::home_dir().unwrap_or_default().join(layer);
    let script = script.join("neutrino-plugins-games/files/moonlight/moonlight.lua");
    let Ok(source) = std::fs::read_to_string(&script) else {
        return eprintln!("skipped: no {}", script.display());
    };
    // the fake program has to be the only way out
    for other in ["io.open", "io.output", "os.", "require", "loadfile", "dofile", "curl"] {
        assert!(!source.contains(other), "the plugin now uses {other}: stub it first");
    }

    let (enter, entered): (Sender<()>, _) = channel();
    let program = Moonlight { paired: Arc::default(), entered: Arc::new(Mutex::new(entered)) };
    let Some(mut b) = Bench::new("moonlight", move || program.clone()) else { return };
    b.state.texts = crate::state::tests::texts("deutsch");
    b.start(&script);

    b.wait("menu Computer suchen");
    b.choose("desk");
    b.wait("menu PC-Streaming");
    b.choose("Koppeln");
    b.wait("message Koppeln fehlgeschlagen: no route");
    b.act(Action::Confirm);
    b.wait("menu PC-Streaming");
    b.choose("Computer");
    b.wait("input 192.0.2.2");
    for a in [Action::SeekBack, Action::Digit(9), Action::Confirm] {
        b.act(a);
    }
    b.wait("menu PC-Streaming");
    b.choose("Koppeln");
    b.wait("hint Die PIN 1234 in Sunshine auf 192.0.2.9 eingeben: Weboberfläche, Seite PIN.");
    // the plugin waits, the television does not
    assert_eq!(b.act(Action::VolumeUp), [Effect::Volume(65)]);
    enter.send(()).unwrap();
    b.wait("message Gefundene Spiele: Desktop, It's a game");
    b.act(Action::Confirm);
    b.wait("menu PC-Streaming");
    b.choose("It's a game");
    b.wait("notice It's a game: Dieses Plugin kann hier nicht gestartet werden.");
    b.act(Action::Confirm);
    b.wait("menu PC-Streaming");
    b.choose("Entkoppeln");
    b.wait("message Kopplung mit 192.0.2.9 entfernen?");
    // "no" is the default
    b.act(Action::Confirm);
    b.wait("menu PC-Streaming");
    b.choose("Entkoppeln");
    b.wait("message Kopplung mit 192.0.2.9 entfernen?");
    b.act(Action::Right);
    b.act(Action::Confirm);
    b.wait("menu PC-Streaming");
    let Some(Content::Menu { screen, .. }) = b.state.top() else { unreachable!() };
    assert!(screen.items().iter().any(|i| i.name == "Nicht gekoppelt" && i.disabled));
    b.act(Action::Back);
    b.wait("");
    b.threads_end();
}

const MENU: &str = "
    local m = menu.new{name = 'Main'}
    m:addItem{type = 'back'}
    m:addItem{type = 'forwarder', name = 'Go', action = 'go'}
    function go() misc.new():startPlugin('Inner') return MENU_RETURN.REPAINT end
";

#[test]
fn abort_while_it_waits_for_an_answer() {
    let Some(mut b) = Bench::new("answer", || Shell) else { return };
    let script = b.write("Main", &format!("{MENU} while true do m:exec() end"));
    b.start(&script);
    b.wait("menu Main");
    b.act(Action::Back);
    b.wait("menu Main");
    assert_eq!(b.act(Action::Back), [Effect::Clear]);
    assert!(b.plugins.running.is_empty());
    b.threads_end();
}

/// Starts `sleep`, which has to go as well.
#[test]
fn abort_while_it_waits_for_a_command() {
    let text = "local h = hintbox.new{text = 'Working'} h:paint() io.popen('sleep 1000'):read('*a')";
    let Some(mut b) = Bench::new("command", || Shell) else { return };
    let script = b.write("Main", text);
    b.start(&script);
    b.wait("hint Working");
    assert_eq!(b.act(Action::Back), [Effect::Clear]);
    b.threads_end();

    // the same when the program ends
    b.start(&script);
    b.wait("hint Working");
    let begun = Instant::now();
    b.plugins.finish(&mut b.state);
    assert!(b.plugins.running.is_empty() && begun.elapsed() < Duration::from_secs(1));
    b.threads_end();
}

#[test]
fn a_plugin_starts_another() {
    let Some(mut b) = Bench::new("nested", || Shell) else { return };
    let script = b.write("Main", &format!("{MENU} m:exec()"));
    b.write("Inner", "messagebox.exec{text = 'Hello', buttons = {'ok'}} error('broken')");
    b.start(&script);
    b.wait("menu Main");
    b.choose("Go");
    b.wait("message Hello");
    assert_eq!(b.plugins.running.len(), 2);
    b.act(Action::Confirm);
    // the first one goes on when the error was read
    let deadline = Instant::now() + PATIENCE;
    while !b.top().starts_with("notice") {
        assert!(b.rings.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok());
        b.plugins.pump(&mut b.state);
    }
    assert!(b.top().contains("broken"));
    b.act(Action::Confirm);
    b.wait("menu Main");

    // an abort of the inner one leaves the outer one
    b.write("Inner", "local h = hintbox.new{text = 'Working'} h:paint() while true do end");
    b.choose("Go");
    b.wait("hint Working");
    b.act(Action::Back);
    b.wait("menu Main");
    b.act(Action::Back);
    b.wait("");
    b.threads_end();
}

/// GUI-HBBTV-10
#[test]
fn a_page_holds_up_its_plugin() {
    let Some(mut b) = Bench::new("page", || Shell) else { return };
    let script = b.write("Main", "assert(browser.open{url = 'http://tv.example/'}) messagebox.exec{text = 'Bye'}");
    b.start(&script);
    // there is no browser
    let deadline = Instant::now() + PATIENCE;
    while !b.top().starts_with("notice") {
        assert!(b.rings.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok());
        b.plugins.pump(&mut b.state);
    }
    b.act(Action::Confirm);
    b.state.set_browser(true);
    b.start(&script);
    let deadline = Instant::now() + PATIENCE;
    while !b.state.has_page() {
        assert!(b.rings.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok());
        let effects = b.plugins.pump(&mut b.state);
        b.run(effects);
    }
    let effects = b.state.browser_gone(1);
    b.run(effects);
    b.wait("message Bye");
}

#[test]
fn a_missing_script_is_told() {
    let Some(mut b) = Bench::new("missing", || Shell) else { return };
    b.start(Path::new("/nowhere/at.lua"));
    let deadline = Instant::now() + PATIENCE;
    while !b.top().starts_with("notice at: ") {
        assert!(b.rings.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok());
        b.plugins.pump(&mut b.state);
    }
    b.act(Action::Back);
    assert_eq!(b.top(), "");
}

#[test]
fn finds_lua_plugins_only() {
    let Some(mut b) = Bench::new("find", || Shell) else { return };
    b.state.texts = crate::state::tests::texts("deutsch");
    b.write("b", "");
    b.write("a", "");
    std::fs::write(b.dir.join("game.cfg"), "type=1\nname=Game\n").unwrap();
    std::fs::write(b.dir.join("lonely.cfg"), "type=4\nname=No script\n").unwrap();
    std::fs::write(b.dir.join("hidden.lua"), "").unwrap();
    std::fs::write(b.dir.join("hidden.cfg"), "type=4\nhide=1\n").unwrap();
    b.plugins.found = find(&b.dir, b.state.language()).unwrap();
    let names: Vec<_> = b.plugins.entries().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["Das a", "Das b"]);
    // another plugin can start the hidden one
    assert_eq!(b.plugins.found.len(), 3);
    assert!(find(&b.dir.join("nowhere"), "english").is_err());
}
