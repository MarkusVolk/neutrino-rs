//! A host that answers from a list, and programs that only pretend to run.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nn_script::{
    Abort, Button, Chosen, Commands, Hint, Host, Input, Key, Menu, MessageBox, Outcome, Output, Page, Panel, Played,
    Plugin, Progress, Reply, Video, View,
};

/// What the viewer does with the menu or dialog that comes next.
#[derive(Clone, Copy, Debug)]
// not every test needs all of them
#[allow(dead_code)]
pub enum Do {
    Choose(&'static str),
    Type(&'static str),
    Press(Button),
    /// A key of the menu, with the item of this number selected.
    Key(Key, usize),
    Cancel,
}

pub struct Viewer {
    pub language: &'static str,
    pub steps: VecDeque<Do>,
    /// Everything shown, one line each.
    pub seen: Vec<String>,
    pub menus: Vec<Menu>,
    pub hints_open: i32,
    pub menus_open: Vec<u32>,
    pub panels_open: i32,
}

impl Viewer {
    pub fn new(language: &'static str, steps: impl IntoIterator<Item = Do>) -> Self {
        let steps = steps.into_iter().collect();
        Self {
            language,
            steps,
            seen: Vec::new(),
            menus: Vec::new(),
            hints_open: 0,
            menus_open: Vec::new(),
            panels_open: 0,
        }
    }

    fn next(&mut self) -> Do {
        self.steps.pop_front().unwrap_or_else(|| panic!("no step left; seen: {:#?}", self.seen))
    }
}

impl Host for Viewer {
    fn language(&mut self) -> String {
        self.language.into()
    }

    fn screen(&mut self) -> (i32, i32) {
        (1280, 720)
    }

    fn directory(&mut self, name: &str) -> Option<String> {
        (name == "CONFIGDIR").then(|| "/config".into())
    }

    fn menu(&mut self, menu: Menu, reply: Reply<Chosen>) {
        self.seen.push(format!("menu {}", menu.title));
        if !self.menus_open.contains(&menu.id) {
            self.menus_open.push(menu.id);
        }
        match self.next() {
            Do::Choose(name) => {
                let index = menu.items.iter().position(|i| i.name == name && i.selectable());
                reply.send(Chosen::Item(index.unwrap_or_else(|| panic!("no {name} in {menu:#?}"))));
            }
            Do::Key(key, at) => {
                assert!(menu.keys.contains(&key), "{key:?} in {menu:#?}");
                reply.send(Chosen::Key(key, Some(at)));
            }
            Do::Cancel => drop(reply),
            step => panic!("{step:?} in menu {}", menu.title),
        }
        self.menus.push(menu);
    }

    fn menu_closed(&mut self, id: u32) {
        // a script may hide a menu more than once
        self.menus_open.retain(|open| *open != id);
    }

    fn input(&mut self, input: Input, reply: Reply<String>) {
        self.seen.push(format!("input {} [{}]", input.title, input.text));
        match self.next() {
            Do::Type(text) => reply.send(text.into()),
            Do::Cancel => drop(reply),
            step => panic!("{step:?} in input {}", input.title),
        }
    }

    fn message(&mut self, message: MessageBox, reply: Reply<Button>) {
        self.seen.push(format!("message {}: {}", message.title, message.text));
        match self.next() {
            Do::Press(button) => {
                assert!(message.buttons.contains(&button), "{button:?} in {message:?}");
                reply.send(button);
            }
            Do::Cancel => drop(reply),
            step => panic!("{step:?} in message {}", message.text),
        }
    }

    fn hint(&mut self, hint: Hint) {
        self.hints_open += 1;
        self.seen.push(format!("hint {}", hint.text));
    }

    fn hint_closed(&mut self, _id: u32) {
        self.hints_open -= 1;
    }

    fn panel(&mut self, panel: Panel) {
        self.panels_open += 1;
        self.seen.push(format!("panel {panel:?}"));
    }

    fn progress(&mut self, progress: Progress) {
        self.seen.push(format!("progress {} {} {}", progress.title, progress.done, progress.text));
    }

    fn panel_closed(&mut self, _id: u32) {
        self.panels_open -= 1;
    }

    fn view(&mut self, view: Option<View>) {
        self.seen.push(format!("view {:?}", view.map(|view| (view.title, view.text, view.for_viewer))));
    }

    fn listen(&mut self, time: Duration) {
        self.seen.push(format!("listen {}", time.as_millis()));
    }

    fn play(&mut self, video: Video, reply: Reply<Played>) {
        self.seen.push(format!("play {video:?}"));
        reply.send(Played::Stopped);
    }

    fn start_plugin(&mut self, name: String, reply: Reply<()>) {
        self.seen.push(format!("start {name}"));
        reply.send(());
    }

    fn has_browser(&mut self) -> bool {
        true
    }

    fn page(&mut self, page: Page, reply: Reply<bool>) {
        self.seen.push(format!("page {page:?}"));
        reply.send(true);
    }
}

/// Answers commands with a function and starts nothing.
pub struct Pretend<F> {
    pub answer: F,
    pub ran: Arc<Mutex<Vec<String>>>,
}

impl<F: Fn(&str) -> String + Send> Commands for Pretend<F> {
    fn run(&self, command: &OsStr, _: &Abort) -> io::Result<Output> {
        let command = command.to_str().unwrap();
        self.ran.lock().unwrap().push(command.into());
        Ok(Output { stdout: (self.answer)(command).into_bytes(), code: 0 })
    }

    fn execute(&self, command: &OsStr, abort: &Abort) -> io::Result<i32> {
        self.run(command, abort).map(|output| output.code)
    }
}

/// A started plugin and the channel its thread rings on.
pub fn start(script: &Path, commands: impl Commands + 'static) -> (Plugin, Receiver<()>) {
    let (ring, bell) = channel();
    (Plugin::start(script, commands, move || ring.send(()).unwrap_or(())).unwrap(), bell)
}

pub fn finish((mut plugin, bell): (Plugin, Receiver<()>), host: &mut Viewer) -> Outcome {
    loop {
        bell.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|e| panic!("{e}; seen: {:#?}", host.seen));
        if let Some(outcome) = plugin.pump(host) {
            return outcome;
        }
    }
}
