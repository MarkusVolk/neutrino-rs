//! A plugin with a text user interface, and scripts whose output is shown as it comes.

use super::quick::Order;
use super::{Content, Effect, State};
use crate::plugins::Wake;
use nn_config::table;
use nn_terminal::{Press, Sym, TerminalScreen};
use nn_ui::{Action, CellFont, Colour, DialogScreen, InputScreen, MenuItem, Reply, Shortcut};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a program that has failed is left on the screen.
const READING: Duration = Duration::from_secs(30);
const LAYOUT: Duration = Duration::from_millis(1500);

impl State {
    /// Runs the script. The caller has said that a plugin has started.
    pub fn show_terminal(&mut self, name: &str, script: &Path, reads: bool, wake: Wake) -> std::io::Result<()> {
        let mut fonts: Vec<PathBuf> = ["/var/tuxbox/fonts/shell.ttf", "/usr/share/tuxbox/fonts/shell.ttf"]
            .map(PathBuf::from)
            .into_iter()
            .filter(|font| font.exists())
            .collect();
        fonts.push(self.settings.get(table::FONT_FILE_MONOSPACE).into());
        // icons of file managers and the like
        fonts.push("/usr/share/fonts/truetype/SymbolsNerdFontMono-Regular.ttf".into());
        let font = CellFont::load(&fonts)?;
        let screen = TerminalScreen::start(name.to_owned(), script, reads, self.size, font, move || wake())?;
        self.show(Content::Terminal(Box::new(screen)));
        Ok(())
    }

    fn terminal(&mut self) -> Option<&mut TerminalScreen> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Terminal(screen) => Some(&mut **screen),
            _ => None,
        })
    }

    /// There is something new on it. None if it is over and of no use any more.
    pub fn terminal_news(&mut self) -> Option<Vec<Effect>> {
        let Some(screen) = self.terminal() else { return Some(Vec::new()) };
        let before = screen.has_ended();
        if screen.news() {
            return None;
        }
        if screen.has_ended() && !before {
            self.stay();
        }
        let shown = matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Terminal(_)));
        Some(if shown { vec![Effect::Draw] } else { Vec::new() })
    }

    /// How long it stays without a key.
    pub(super) fn time_of_terminal(&self, screen: &TerminalScreen) -> Option<Duration> {
        match (screen.has_ended(), screen.reads()) {
            (false, _) => None,
            (true, true) => Some(READING),
            (true, false) => self.viewing.menu_time,
        }
    }

    /// A shell, maybe one that asks for a password: only the viewer sees it and types.
    pub(super) fn has_shell(&self) -> bool {
        self.layers.iter().any(|layer| matches!(&layer.content, Content::Terminal(screen) if screen.reads()))
    }

    pub(super) fn show_terminal_menu(&mut self) -> Vec<Effect> {
        let entry = |key: &str, command: &str, colour: Option<Colour>| {
            let item = MenuItem { key: colour.map(Shortcut::Colour), ..MenuItem::entry(self.text(key)) };
            (item, Some(Order::Command(command.into())))
        };
        let entries = vec![
            entry("terminal.keyboard", "keyboard", Some(Colour::Red)),
            entry("terminal.interrupt", "interrupt", Some(Colour::Green)),
            entry("terminal.tab", "tab", Some(Colour::Yellow)),
            entry("terminal.scroll", "scroll", None),
            entry("terminal.end", "end", None),
        ];
        let title = self.text("action.options").to_owned();
        self.show_choice(&title, entries, 0)
    }

    pub(super) fn terminal_command(&mut self, name: &str) -> Vec<Effect> {
        let Some(screen) = self.terminal() else { return Vec::new() };
        match name {
            "keyboard" => {
                let (skin, profile) = (self.skin.clone(), self.profile.clone());
                let title = self.text("terminal.keyboard").to_owned();
                let screen = InputScreen::new(skin, profile, self.size, title, String::new(), self.texts.language());
                return self.push(Content::Line(screen));
            }
            "end" => return self.abort(),
            "interrupt" => screen.interrupt(),
            "tab" => {
                screen.typed(Sym::Tab.into());
            }
            "scroll" => screen.scroll(true),
            _ => return Vec::new(),
        }
        vec![Effect::Draw]
    }

    /// The line is for the program as it is, without Enter.
    pub(super) fn send_line(&mut self, text: &str) -> Vec<Effect> {
        let effects = self.pop();
        if let Some(screen) = self.terminal() {
            screen.write(text);
        }
        effects
    }

    /// Back, which the program gets as Escape. `repeats`: it is held.
    pub(super) fn back_in_terminal(&mut self) -> Reply {
        let repeats = self.repeats;
        self.terminal().map_or(Reply::Ignored, |screen| screen.back(repeats, Instant::now()))
    }

    /// The key for `act` is held.
    pub fn set_repeats(&mut self, repeats: bool) {
        self.repeats = repeats;
    }

    // --- whole keyboards ---

    /// What the keys of a keyboard type is of use.
    pub fn wants_typing(&self) -> bool {
        if self.over.last().is_some_and(|over| over.has_answer) || self.is_in_standby() {
            return false;
        }
        match self.layers.last().map(|layer| &layer.content) {
            Some(Content::Terminal(screen)) => screen.reads(),
            Some(
                Content::Line(_)
                | Content::Input(_)
                | Content::Search(_)
                | Content::Value { .. }
                | Content::Number { .. }
                | Content::Write { .. }
                | Content::Named { .. },
            ) => true,
            _ => false,
        }
    }

    pub fn typed(&mut self, press: Press) -> Vec<Effect> {
        let key = match press {
            Press::Key(key) => key,
            Press::Layout(name) => {
                let note = DialogScreen::hint(self.skin.clone(), self.size, String::new(), name);
                return self.note(note, LAYOUT);
            }
        };
        self.stay_awake();
        if let Some(Content::Terminal(screen)) = self.layers.last_mut().map(|layer| &mut layer.content) {
            let reply = screen.typed(key);
            let effects = self.reply(reply, Action::Confirm);
            self.stay();
            return effects;
        }
        let action = match key.sym {
            Sym::Char(c) if !key.ctrl && !key.alt => Action::Text(c),
            Sym::Enter => Action::Confirm,
            Sym::Escape => Action::Back,
            Sym::Backspace => Action::Command("backspace".into()),
            Sym::Up => Action::Up,
            Sym::Down => Action::Down,
            Sym::Left => Action::Left,
            Sym::Right => Action::Right,
            _ => return Vec::new(),
        };
        self.act(action)
    }

    /// The terminal could not be shown.
    pub fn terminal_failed(&mut self, name: &str, error: &std::io::Error) {
        self.plugin_ended();
        self.show_notice(name, &error.to_string());
    }
}
