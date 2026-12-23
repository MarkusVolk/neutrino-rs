//! A window that says what is being done, while something takes its time.

use super::{Content, Effect, State};
use nn_ui::{Action, Fact, FactsScreen};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum With {
    Update,
    Network,
    Media,
    Drives,
    Films,
}

impl State {
    /// `title` and what is done.
    pub(super) fn show_busy(&mut self, with: With, title: &str, facts: Vec<Fact>) -> Vec<Effect> {
        let title = self.text(title).trim_end_matches(':').to_owned();
        let mut screen = FactsScreen::new(self.skin.clone(), self.profile.clone(), self.size, title);
        screen.set_clock(self.clock());
        screen.set(facts);
        self.push(Content::Busy(with, Box::new(screen)))
    }

    /// Says something else in the window, if it is still there.
    pub(super) fn say_busy(&mut self, of: With, facts: Vec<Fact>) -> Vec<Effect> {
        for layer in &mut self.layers {
            if let Content::Busy(with, screen) = &mut layer.content
                && *with == of
            {
                screen.set(facts);
                return vec![Effect::Draw];
            }
        }
        Vec::new()
    }

    /// What was under it is there again.
    pub(super) fn close_busy(&mut self, of: With) -> Vec<Effect> {
        let before = self.layers.len();
        self.layers.retain(|layer| !matches!(layer.content, Content::Busy(with, _) if with == of));
        self.rearranged |= self.layers.len() != before;
        self.refresh()
    }

    pub(super) fn act_on_busy(&mut self, with: With, action: Action) -> Vec<Effect> {
        match (with, action) {
            (With::Update, Action::Back) => self.stop_update(),
            // it goes on, and what it finds is on its page then
            (With::Network, Action::Back) => self.close_busy(With::Network),
            (With::Media, Action::Back) => self.stop_waiting(),
            (With::Films, Action::Back) => self.stop_cut(),
            (_, action) => self.act_on_sound(action),
        }
    }
}
