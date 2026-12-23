//! The running plugins: hands what they ask for to the state and the answers of the viewer back.

mod found;

pub use found::{Found, How, find, folders};

use crate::state::{Answer, Effect, State, StreamWanted};
use crate::webchannels;
use nn_script::{
    Abort, Button, Chosen, Commands, Hint, Host, Input, Key, Menu, MessageBox, Outcome, Page, Panel, Played, Plugin,
    Progress, Reply, Shell, Video, View, quoted,
};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The icons of the system, and those that go before them.
pub const ICONS: &str = "/usr/share/tuxbox/neutrino/icons";
pub const ICONS_BEFORE: &str = "/var/tuxbox/icons";

/// Where the program has its files, by the names the old one gave the places.
pub fn directory(name: &str, config: &Path) -> Option<String> {
    let known = match name {
        "CONFIGDIR" => return Some(config.to_string_lossy().into_owned()),
        "ZAPITDIR" => return Some(config.join("zapit").to_string_lossy().into_owned()),
        "DATADIR" => "/usr/share/tuxbox",
        "DATADIR_VAR" => "/var/tuxbox",
        "CONTROLDIR" => "/usr/share/tuxbox/neutrino/control",
        "CONTROLDIR_VAR" => "/var/tuxbox/control",
        "FONTDIR" => "/usr/share/tuxbox/fonts",
        "FONTDIR_VAR" => "/var/tuxbox/fonts",
        "LIBDIR" => "/usr/lib/tuxbox",
        "PLUGINDIR" => "/usr/share/tuxbox/neutrino/plugins",
        "PLUGINDIR_VAR" | "GAMESDIR" => "/etc/neutrino/plugins",
        "PLUGINDIR_MNT" => "/mnt/plugins",
        "LUAPLUGINDIR" => "/usr/share/tuxbox/neutrino/luaplugins",
        "LUAPLUGINDIR_VAR" => "/var/tuxbox/luaplugins",
        "ICONSDIR" => ICONS,
        "ICONSDIR_VAR" => ICONS_BEFORE,
        "LOGODIR" => "/usr/share/tuxbox/neutrino/icons/logo",
        "LOGODIR_VAR" => "/var/tuxbox/icons/logo",
        "LOCALEDIR" => "/usr/share/tuxbox/neutrino/locale",
        "LOCALEDIR_VAR" => "/var/tuxbox/locale",
        "THEMESDIR" => "/usr/share/tuxbox/neutrino/themes",
        "THEMESDIR_VAR" => "/var/tuxbox/themes",
        "WEBRADIODIR" => "/usr/share/tuxbox/neutrino/plugins/webradio",
        "WEBRADIODIR_VAR" => "/etc/neutrino/plugins/webradio",
        "WEBTVDIR" => "/usr/share/tuxbox/neutrino/webtv",
        "WEBTVDIR_VAR" => "/etc/neutrino/webtv",
        "PRIVATE_HTTPDDIR" => "/usr/share/tuxbox/neutrino/httpd",
        "PUBLIC_HTTPDDIR" => "/var/tuxbox/httpd",
        "HOSTED_HTTPDDIR" => "/mnt/hosted",
        "FLAGDIR" => "/var/etc",
        _ => return None,
    };
    Some(known.to_owned())
}

/// Who gets the next answer.
enum Waiting {
    Menu(Reply<Chosen>),
    Input(Reply<String>),
    Message(Reply<Button>),
    /// For the end of the page.
    Page(Reply<bool>),
    Video(Reply<Played>),
    /// For the end of the plugin it started.
    Plugin(Reply<()>),
}

struct Running {
    /// As the viewer knows it.
    name: String,
    body: Body,
    waiting: Option<Waiting>,
    /// It looks for the stream of a web channel.
    finds: bool,
}

enum Body {
    Lua(Plugin),
    Script(Script),
    /// The state has it on its screen, and it ends with that.
    Terminal,
}

/// A script that says something at its end.
struct Script {
    abort: Arc<Abort>,
    said: Receiver<io::Result<String>>,
}

impl Script {
    fn start(script: &Path, wake: Wake) -> io::Result<Self> {
        let abort = Arc::new(Abort::default());
        let (sender, said) = channel();
        let (command, ends) = (quoted(&script.to_string_lossy()), abort.clone());
        std::thread::Builder::new().name("script".into()).spawn(move || {
            let output = Shell.run(command.as_ref(), &ends);
            let _ = sender.send(output.map(|output| String::from_utf8_lossy(&output.stdout).trim_end().to_owned()));
            wake();
        })?;
        Ok(Self { abort, said })
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        self.abort.fire();
    }
}

/// Has the main loop look at what the plugins want.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Starts a Lua script with its arguments on a thread of its own.
type Launch = Box<dyn Fn(&Path, Vec<String>, Wake) -> io::Result<Plugin>>;

pub struct Plugins {
    launch: Launch,
    wake: Wake,
    config: PathBuf,
    /// Each was started by the one before, which waits for it.
    running: Vec<Running>,
}

impl Plugins {
    pub fn new(
        config: &Path,
        wake: Wake,
        launch: impl Fn(&Path, Vec<String>, Wake) -> io::Result<Plugin> + 'static,
    ) -> Self {
        Self { launch: Box::new(launch), wake, config: config.to_owned(), running: Vec::new() }
    }

    pub fn start(&mut self, found: &Found, state: &mut State) -> Vec<Effect> {
        let name = found.about.name.clone();
        let begun = match found.how() {
            How::Fullscreen => return state.start_program(found),
            _ if !found.script.is_file() => Err(io::ErrorKind::NotFound.into()),
            How::Terminal { reads } => {
                state.plugin_started();
                match state.show_terminal(&name, &found.script, reads, self.wake.clone()) {
                    Ok(()) => self.running.push(Running { name, body: Body::Terminal, waiting: None, finds: false }),
                    Err(e) => state.terminal_failed(&name, &e),
                }
                return state.refresh();
            }
            How::Lua => (self.launch)(&found.script, Vec::new(), self.wake.clone()).map(Body::Lua),
            How::Script => Script::start(&found.script, self.wake.clone()).map(Body::Script),
        };
        match begun {
            Ok(body) => {
                state.plugin_started();
                if matches!(body, Body::Script(_)) {
                    let text = state.text("plugins.wait").to_owned();
                    state.show_hint(Hint { id: 0, title: name.clone(), text });
                }
                self.running.push(Running { name, body, waiting: None, finds: false });
            }
            Err(e) => {
                state.show_kept();
                state.show_notice(&name, &format!("{}: {e}", found.script.display()));
            }
        }
        state.refresh()
    }

    /// Has a script look for the stream of a web channel.
    pub fn find_stream(&mut self, wanted: StreamWanted, state: &mut State) -> Vec<Effect> {
        let Some(script) = webchannels::script(&wanted.script, wanted.radio) else {
            return state.stream_found(Err(format!("{}: {}", wanted.script, io::Error::from(io::ErrorKind::NotFound))));
        };
        match (self.launch)(&script, vec![wanted.address], self.wake.clone()) {
            Ok(plugin) => {
                state.plugin_started();
                let text = state.text("livestream.read_data").to_owned();
                state.show_hint(Hint { id: 0, title: wanted.name.clone(), text });
                self.running.push(Running { name: wanted.name, body: Body::Lua(plugin), waiting: None, finds: true });
                state.refresh()
            }
            Err(e) => state.stream_found(Err(format!("{}: {e}", script.display()))),
        }
    }

    /// Does what the plugins have asked for since the last time, without waiting.
    pub fn pump(&mut self, state: &mut State) -> Vec<Effect> {
        let Some(last) = self.running.last_mut() else { return Vec::new() };
        let plugin = match &mut last.body {
            Body::Lua(plugin) => plugin,
            Body::Terminal => {
                return state.terminal_news().unwrap_or_else(|| {
                    self.running.pop();
                    state.plugin_ended();
                    self.answer(Answer::Cancel);
                    state.refresh()
                });
            }
            Body::Script(script) => {
                let Ok(said) = script.said.try_recv() else { return Vec::new() };
                let name = std::mem::take(&mut last.name);
                self.running.pop();
                state.plugin_ended();
                let (title, text) = match said {
                    Ok(text) => (state.text("plugins.result").to_owned(), text),
                    Err(e) => (name, e.to_string()),
                };
                // the plugin that started it goes on when this was read
                if text.is_empty() {
                    self.answer(Answer::Cancel)
                } else {
                    state.show_notice(&title, &text)
                }
                return state.refresh();
            }
        };
        let mut desk = Desk { state: &mut *state, config: &self.config, waiting: &mut last.waiting, next: None };
        let outcome = plugin.pump(&mut desk);
        let next = desk.next;
        if let Some(outcome) = outcome {
            let ended = self.running.pop();
            state.plugin_ended();
            if ended.as_ref().is_some_and(|running| running.finds) {
                return state.stream_found(match outcome {
                    Outcome::Said(text) => Ok(text),
                    Outcome::Failed(error) => Err(error),
                    Outcome::Finished | Outcome::Aborted => Err(String::new()),
                });
            }
            match outcome {
                // the plugin that started it goes on when this was read
                Outcome::Failed(error) => {
                    let name = ended.map(|r| r.name).unwrap_or_default();
                    state.show_notice(&name, &error);
                }
                Outcome::Finished | Outcome::Said(_) | Outcome::Aborted => self.answer(Answer::Cancel),
            }
            return state.refresh();
        }
        let begun = match next {
            None => return state.refresh(),
            Some(Next::Plugin(name)) => match state.plugin(&name).cloned() {
                Some(found) => return self.start(&found, state),
                None => {
                    let text = state.text("plugins.not_here").to_owned();
                    state.show_notice(&name, &text);
                    return state.refresh();
                }
            },
            Some(Next::Page(page)) => state.open_page(page),
            Some(Next::Video(video)) => state.play_video(video),
        };
        begun.unwrap_or_else(|| {
            self.answer(Answer::Cancel);
            state.refresh()
        })
    }

    pub fn answer(&mut self, answer: Answer) {
        let waiting = self.running.last_mut().and_then(|r| r.waiting.take());
        match (waiting, answer) {
            (Some(Waiting::Menu(reply)), Answer::Item(index)) => reply.send(Chosen::Item(index)),
            (Some(Waiting::Menu(reply)), Answer::Key(key, selected)) => reply.send(Chosen::Key(key, selected)),
            (Some(Waiting::Video(reply)), Answer::Played(played)) => reply.send(played),
            (Some(Waiting::Input(reply)), Answer::Text(text)) => reply.send(text),
            (Some(Waiting::Message(reply)), Answer::Button(button)) => reply.send(button),
            (Some(Waiting::Page(reply)), Answer::Ended) => reply.send(true),
            (Some(Waiting::Plugin(reply)), _) => reply.send(()),
            // dropping the reply cancels
            _ => {}
        }
    }

    /// A key for the plugin that listens.
    pub fn press(&self, key: Key) {
        if let Some(Body::Lua(plugin)) = self.running.last().map(|running| &running.body) {
            plugin.press(key);
        }
    }

    /// Ends the plugin started last. The one before goes on.
    pub fn abort(&mut self) {
        self.running.pop();
        self.answer(Answer::Cancel);
    }

    /// Ends all of them and waits a moment for it, so that no program they started outlives this one.
    pub fn finish(&mut self, state: &mut State) {
        let deadline = Instant::now() + Duration::from_secs(1);
        for running in &self.running {
            match &running.body {
                Body::Lua(plugin) => plugin.abort(),
                Body::Script(script) => script.abort.fire(),
                Body::Terminal => {}
            }
        }
        for mut running in self.running.drain(..).rev() {
            let Body::Lua(plugin) = &mut running.body else { continue };
            let mut desk = Desk { state: &mut *state, config: &self.config, waiting: &mut None, next: None };
            while plugin.pump(&mut desk).is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// What needs more than the state, once all requests were looked through.
enum Next {
    Plugin(String),
    Page(Page),
    Video(Video),
}

/// The host of a plugin while its requests are looked through.
struct Desk<'a> {
    state: &'a mut State,
    config: &'a Path,
    waiting: &'a mut Option<Waiting>,
    next: Option<Next>,
}

impl Host for Desk<'_> {
    fn language(&mut self) -> String {
        self.state.language().into()
    }

    fn screen(&mut self) -> (i32, i32) {
        self.state.size()
    }

    fn directory(&mut self, name: &str) -> Option<String> {
        directory(name, self.config)
    }

    fn menu(&mut self, menu: Menu, reply: Reply<Chosen>) {
        self.state.show_menu(menu);
        *self.waiting = Some(Waiting::Menu(reply));
    }

    fn menu_closed(&mut self, id: u32) {
        self.state.close_menu(id);
    }

    fn input(&mut self, input: Input, reply: Reply<String>) {
        self.state.show_input(input);
        *self.waiting = Some(Waiting::Input(reply));
    }

    fn message(&mut self, message: MessageBox, reply: Reply<Button>) {
        self.state.show_message(message);
        *self.waiting = Some(Waiting::Message(reply));
    }

    fn hint(&mut self, hint: Hint) {
        self.state.show_hint(hint);
    }

    fn hint_closed(&mut self, id: u32) {
        self.state.close_hint(id);
    }

    fn panel(&mut self, panel: Panel) {
        self.state.show_panel(panel);
    }

    fn progress(&mut self, progress: Progress) {
        self.state.show_progress(progress);
    }

    fn panel_closed(&mut self, id: u32) {
        self.state.close_panel(id);
    }

    fn view(&mut self, view: Option<View>) {
        self.state.set_view(view);
    }

    fn listen(&mut self, time: Duration) {
        self.state.listen(time);
    }

    fn play(&mut self, video: Video, reply: Reply<Played>) {
        *self.waiting = Some(Waiting::Video(reply));
        self.next = Some(Next::Video(video));
    }

    fn start_plugin(&mut self, name: String, reply: Reply<()>) {
        *self.waiting = Some(Waiting::Plugin(reply));
        self.next = Some(Next::Plugin(name));
    }

    fn has_browser(&mut self) -> bool {
        self.state.has_browser()
    }

    fn page(&mut self, page: Page, reply: Reply<bool>) {
        *self.waiting = Some(Waiting::Page(reply));
        self.next = Some(Next::Page(page));
    }
}

#[cfg(test)]
mod tests;
