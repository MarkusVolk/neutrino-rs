//! The running plugins: hands what they ask for to the state and the answers of the viewer back.

use crate::state::{Answer, Effect, PluginEntry, State};
use nn_script::{
    Button, Chosen, Description, Hint, Host, Input, Key, Kind, Menu, MessageBox, Outcome, Page, Panel, Played, Plugin,
    Progress, Reply, Video, View,
};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A Lua plugin in the folder of the plugins.
#[derive(Clone, Debug)]
pub struct Found {
    /// The name of its files, which stays the same in every language.
    stem: String,
    script: PathBuf,
    description: Description,
}

/// The Lua plugins of a folder, by name. What cannot be read is left out.
pub fn find(dir: &Path, language: &str) -> io::Result<Vec<Found>> {
    let mut found = Vec::new();
    for file in std::fs::read_dir(dir)? {
        let cfg = file?.path();
        let script = cfg.with_extension("lua");
        if cfg.extension().is_none_or(|e| e != "cfg") || !script.is_file() {
            continue;
        }
        match Description::load(&cfg, language) {
            Ok(description) if description.kind == Kind::Lua => {
                let stem = cfg.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                found.push(Found { stem, script, description });
            }
            Ok(_) => {}
            Err(e) => eprintln!("[plugins] left out: {}: {e}", cfg.display()),
        }
    }
    found.sort_by_cached_key(|f| f.description.name.to_lowercase());
    Ok(found)
}

/// Where the program has its files, by the names the old one gave the places.
fn directory(name: &str, config: &Path) -> Option<String> {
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
        "ICONSDIR" => "/usr/share/tuxbox/neutrino/icons",
        "ICONSDIR_VAR" => "/var/tuxbox/icons",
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
    /// The file of the script without its folder and ending.
    name: String,
    plugin: Plugin,
    waiting: Option<Waiting>,
}

/// Starts a script on a thread of its own, which wakes the main loop.
type Launch = Box<dyn Fn(&Path) -> io::Result<Plugin>>;

pub struct Plugins {
    launch: Launch,
    config: PathBuf,
    found: Vec<Found>,
    /// Each was started by the one before, which waits for it.
    running: Vec<Running>,
}

impl Plugins {
    pub fn new(found: Vec<Found>, config: &Path, launch: impl Fn(&Path) -> io::Result<Plugin> + 'static) -> Self {
        Self { launch: Box::new(launch), config: config.to_owned(), found, running: Vec::new() }
    }

    pub fn entries(&self) -> Vec<PluginEntry> {
        let shown = self.found.iter().filter(|f| !f.description.hide);
        let entry = |f: &Found| PluginEntry {
            name: f.description.name.clone(),
            description: f.description.description.clone(),
            script: f.script.clone(),
        };
        shown.map(entry).collect()
    }

    pub fn start(&mut self, script: &Path, state: &mut State) -> Vec<Effect> {
        let name = script.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        match (self.launch)(script) {
            Ok(plugin) => {
                self.running.push(Running { name, plugin, waiting: None });
                state.plugin_started();
            }
            Err(e) => state.show_notice(&name, &e.to_string()),
        }
        state.refresh()
    }

    /// Does what the plugins have asked for since the last time, without waiting.
    pub fn pump(&mut self, state: &mut State) -> Vec<Effect> {
        let Some(last) = self.running.last_mut() else { return Vec::new() };
        let mut desk = Desk { state: &mut *state, config: &self.config, waiting: &mut last.waiting, next: None };
        let outcome = last.plugin.pump(&mut desk);
        let next = desk.next;
        if let Some(outcome) = outcome {
            let ended = self.running.pop();
            state.plugin_ended();
            match outcome {
                // the plugin that started it goes on when this was read
                Outcome::Failed(error) => {
                    let name = ended.map(|r| r.name).unwrap_or_default();
                    state.show_notice(&name, &error);
                }
                Outcome::Finished | Outcome::Aborted => self.answer(Answer::Cancel),
            }
            return state.refresh();
        }
        let begun = match next {
            None => return state.refresh(),
            Some(Next::Plugin(name)) => {
                match self.found.iter().find(|f| f.description.name == name || f.stem == name) {
                    Some(found) => return self.start(&found.script.clone(), state),
                    None => {
                        let text = state.text("plugins.not_here").to_owned();
                        state.show_notice(&name, &text);
                        return state.refresh();
                    }
                }
            }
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
        if let Some(running) = self.running.last() {
            running.plugin.press(key);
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
            running.plugin.abort();
        }
        for mut running in self.running.drain(..).rev() {
            let mut desk = Desk { state: &mut *state, config: &self.config, waiting: &mut None, next: None };
            while running.plugin.pump(&mut desk).is_none() && Instant::now() < deadline {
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
