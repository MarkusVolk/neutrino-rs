//! While another program has the whole display: what needs the screen ends it first and waits for that.

use super::quick::Order;
use super::{Answer, Effect, Exit, State};
use crate::plugins::Found;
use crate::programs;
use nn_dvb::ChannelId;
use std::time::{Duration, Instant};

/// The exit key twice within this time is for a program that does not listen.
const TWICE: Duration = Duration::from_secs(2);

/// What waits for the end of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Later {
    Standby { cec: bool },
    Zap(ChannelId),
    Exit(Exit),
}

pub(super) struct Away {
    name: String,
    /// The game it is, by its name among those played last.
    game: Option<String>,
    /// When the exit key has told it to end.
    asked: Option<Instant>,
    ending: bool,
    later: Option<Later>,
}

impl State {
    pub fn is_away(&self) -> bool {
        self.away.is_some()
    }

    pub(super) fn away_name(&self) -> Option<&str> {
        self.away.as_ref().map(|away| away.name.as_str())
    }

    /// The display or the tuners are for something that has to end first.
    pub(super) fn is_elsewhere(&self) -> bool {
        self.is_away() || self.is_scanning()
    }

    /// Everything that plays ends.
    pub(super) fn end_all(&mut self, why: &'static str) -> Vec<Effect> {
        let mut effects = self.drop_page(why);
        effects.extend(self.end_film());
        effects.extend(self.end_shift());
        self.drop_info();
        effects.extend(self.forget_playing());
        effects.extend(self.forget_teletext());
        self.zaps += 1;
        effects
    }

    /// Everything that plays ends, and the program begins. Without its data the viewer learns of that instead.
    pub fn start_program(&mut self, found: &Found) -> Vec<Effect> {
        if !found.has_data() {
            return self.tell_of_missing_data(&found.about.name);
        }
        // only the games of the list do not know the exit key
        let exit_key = found.about.kind == nn_script::Kind::Game && found.is_listed();
        let start = programs::Order::Start { script: found.script.clone(), args: Vec::new(), exit_key };
        self.go_away(&found.about.name, None, start)
    }

    pub(super) fn go_away(&mut self, name: &str, game: Option<String>, start: programs::Order) -> Vec<Effect> {
        let mut effects = self.end_all("a program was started");
        self.away = Some(Away { name: name.to_owned(), game, asked: None, ending: false, later: None });
        effects.push(Effect::LeaveLive);
        effects.push(Effect::Program(start));
        effects
    }

    fn tell_of_missing_data(&mut self, name: &str) -> Vec<Effect> {
        const INSTALLER: &str = "game-installer";
        let text = self.text("plugins.no_data").to_owned();
        self.show_kept();
        // a plugin that waits needs its answer
        if self.depth == 0 && self.plugin(INSTALLER).is_some() {
            let text = format!("{name}\n\n{text}\n{}", self.text("plugins.install_data"));
            return self.ask(&text, true, Order::Plugin(INSTALLER.into()));
        }
        self.show_notice(name, &text);
        self.refresh()
    }

    /// Has the program or the channel search end, and does this afterwards. None if there is neither.
    pub(super) fn after_program(&mut self, later: Later) -> Option<Vec<Effect>> {
        if self.is_scanning() {
            return Some(self.end_scan(Some(later)));
        }
        self.away.as_mut()?.later = Some(later);
        Some(self.end_program())
    }

    pub fn end_program(&mut self) -> Vec<Effect> {
        let begins = self.away.as_mut().is_some_and(|away| !std::mem::replace(&mut away.ending, true));
        begins.then_some(Effect::Program(programs::Order::End)).into_iter().collect()
    }

    /// The exit key, which the program has not seen.
    pub fn exit_key_pressed(&mut self, now: Instant) -> Vec<Effect> {
        self.stay_awake();
        let Some(away) = &mut self.away else { return Vec::new() };
        match away.asked.replace(now) {
            Some(before) if now - before < TWICE => self.end_program(),
            _ => vec![Effect::Program(programs::Order::AskToEnd)],
        }
    }

    /// The display is ours again. Without a code a signal has ended it.
    pub fn program_ended(&mut self, code: Option<i32>) -> Vec<Effect> {
        let Some(away) = self.away.take() else { return Vec::new() };
        self.rearranged = true;
        let failed = away.game.is_some() && code.is_some_and(|code| code > 0);
        let mut effects: Vec<_> = away.game.filter(|_| !failed).map(|game| self.played(game)).into_iter().collect();
        match away.later {
            Some(later) => {
                effects.extend(self.do_later(later));
                return effects;
            }
            None => {
                // first, as the infobar does not come over a menu
                self.show_kept();
                effects.extend(self.tune_in_again());
                if self.depth > 0 {
                    effects.push(Effect::Answer(Answer::Ended));
                }
                if failed {
                    effects.extend(self.tell_of("gamewall.failed"));
                }
            }
        }
        effects.extend(self.refresh());
        effects
    }

    pub(super) fn do_later(&mut self, later: Later) -> Vec<Effect> {
        let channel = match later {
            Later::Standby { cec } => return self.go_to_standby(cec),
            Later::Exit(exit) => return vec![Effect::Exit(exit)],
            Later::Zap(channel) => channel,
        };
        self.kept.clear();
        let mut effects = self.end_plugins();
        // a search may have found it on another frequency, or not at all
        let channel = self.lists.find_moved(channel);
        match channel.and_then(|id| Some((id, self.place_of(id)?))) {
            Some((channel, at)) => {
                self.mark(at);
                effects.extend(self.tune_in(channel));
            }
            None => effects.extend(self.tune_in_again()),
        }
        effects.extend(self.refresh());
        effects
    }
}
