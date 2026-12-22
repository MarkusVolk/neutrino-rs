//! Errors, gaps and the abort, with small scripts in the target directory.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Do, Pretend, Viewer, finish, start};
use nn_script::{Button, Commands, Hint, Host, Input, Menu, MessageBox, Outcome, Page, Plugin, Reply, Shell};

fn script(name: &str, text: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.lua"));
    std::fs::write(&path, text).unwrap();
    path
}

fn nothing() -> impl Commands {
    Pretend { answer: |c: &str| panic!("unexpected command {c}"), ran: Arc::new(Mutex::new(Vec::new())) }
}

fn run(name: &str, text: &str, steps: impl IntoIterator<Item = Do>) -> (Outcome, Viewer) {
    let mut viewer = Viewer::new("english", steps);
    let outcome = finish(start(&script(name, text), nothing()), &mut viewer);
    (outcome, viewer)
}

fn fails(name: &str, text: &str, with: &str) {
    match run(name, text, []).0 {
        Outcome::Failed(error) => assert!(error.contains(with), "{error}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn gaps_and_errors_are_reported() {
    fails("syntax", "local = 1", "syntax.lua:1");
    fails("global", "local n = neutrino()", "neutrino");
    fails("function", "menu.bar()", "menu: bar is not provided");
    fails("constant", "local k = RC.www", "RC: www is not provided");
    fails("method", "menu.new{name = 'a'}:setFooter{}", "setFooter");
    fails("parameter", "messagebox.exec{text = 'a', timeout = 4}", "messagebox: timeout is not provided");
    fails("item", "menu.new{}:addItem{type = 'chooser'}", "type chooser is not provided");
    fails("execute", "os.execute('true')", "os: execute is not provided");
    fails("writing", "io.popen('true', 'w')", "writing is not provided");
}

/// The plugins ask this way whether a function exists.
#[test]
fn missing_method_reads_as_nil() {
    assert_eq!(run("probe", "assert(menu.new{}.setFooter == nil)", []).0, Outcome::Finished);
}

#[test]
fn failing_action_leaves_the_menu_open() {
    let text = "
        function bad() error('broken') end
        function good(id) seen = id; return MENU_RETURN.EXIT_ALL end
        local m = menu.new{title = 'M'}
        m:addItem{type = 'forwarder', name = 'bad', action = 'bad'}
        m:addItem{type = 'forwarder', name = 'none', action = 'none'}
        m:addItem{type = 'forwarder', name = 'good', action = 'good', id = 7}
        m:exec()
        assert(seen == '7')";
    let ok = Do::Press(Button::Ok);
    let steps = [Do::Choose("bad"), ok, Do::Choose("none"), ok, Do::Choose("good")];
    let (outcome, viewer) = run("action", text, steps);
    assert_eq!(outcome, Outcome::Finished);
    assert!(viewer.seen[1].contains("broken"), "{:?}", viewer.seen);
    assert_eq!(viewer.menus[1].selected, Some(0));
}

#[test]
fn cancelled_dialogs() {
    let text = "
        function set(id, value) got = (got or '') .. id .. value .. ' ' end
        assert(messagebox.exec{caption = 'c', text = 't'} == 'cancel')
        local m = menu.new{name = 'M'}
        m:addItem{type = 'keyboardinput', name = 'k', value = 'old', action = 'set', id = 'k'}
        m:exec()
        assert(got == 'knew knew ')
        hintbox.new{text = 'left open'}:paint()";
    let k = Do::Choose("k");
    let steps = [Do::Cancel, k, Do::Type("new"), k, Do::Cancel, Do::Cancel];
    let (outcome, viewer) = run("cancel", text, steps);
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(viewer.hints_open, 0);
}

#[test]
fn pages_in_the_browser() {
    let text = "
        assert(browser and browser.available())
        assert(browser.open{name = 'no address'} == false)
        assert(browser.open{url = 'http://tv.example/', name = 'TV', resolver = 'find', hbbtv = true})";
    let (outcome, viewer) = run("page", text, []);
    assert_eq!(outcome, Outcome::Finished);
    let (url, name, resolver) = ("http://tv.example/".into(), "TV".into(), "find".into());
    let page = Page { url, name, resolver, is_app: true, ..Page::default() };
    assert_eq!(viewer.seen, [format!("page {page:?}")]);
}

/// Keeps the replies, as an app does while a menu is open.
#[derive(Default)]
struct Waiting(Vec<Reply<usize>>);

impl Host for Waiting {
    fn language(&mut self) -> String {
        "english".into()
    }
    fn menu(&mut self, _: Menu, reply: Reply<usize>) {
        self.0.push(reply);
    }
    fn menu_closed(&mut self, _: u32) {}
    fn input(&mut self, _: Input, _: Reply<String>) {}
    fn message(&mut self, _: MessageBox, _: Reply<Button>) {}
    fn hint(&mut self, _: Hint) {}
    fn hint_closed(&mut self, _: u32) {}
    fn start_plugin(&mut self, _: String, _: Reply<()>) {}
    fn has_browser(&mut self) -> bool {
        false
    }
    fn page(&mut self, _: Page, _: Reply<bool>) {}
}

fn aborts(name: &str, text: &str, commands: impl Commands + 'static) {
    let (mut plugin, bell) = start(&script(name, text), commands);
    let mut host = Waiting::default();
    // the first ring says that the script runs
    bell.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(plugin.pump(&mut host), None);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(plugin.pump(&mut host), None);
    plugin.abort();
    let outcome = loop {
        bell.recv_timeout(Duration::from_secs(10)).expect(name);
        if let Some(outcome) = plugin.pump(&mut host) {
            break outcome;
        }
    };
    assert_eq!(outcome, Outcome::Aborted, "{name}");
}

#[test]
fn abort_ends_every_wait() {
    aborts("in-menu", "menu.new{name = 'M'}:exec() while true do end", nothing());
    aborts("in-loop", "misc.new():getLanguage() while true do end", nothing());
    aborts("in-pcall", "misc.new():getLanguage() while true do pcall(function() while true do end end) end", nothing());
    aborts("in-thread", "misc.new():getLanguage() coroutine.wrap(function() while true do end end)()", nothing());
    // the shell runs a loop of its own, no program
    aborts("in-program", "misc.new():getLanguage() io.popen('while :; do :; done')", Shell);
}

#[test]
fn dropping_the_plugin_ends_its_thread() {
    let (plugin, bell): (Plugin, _) = start(&script("dropped", "while true do end"), nothing());
    drop(plugin);
    // the last ring, then the sender goes with the thread
    while bell.recv_timeout(Duration::from_secs(10)).is_ok() {}
    assert_eq!(bell.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
}
