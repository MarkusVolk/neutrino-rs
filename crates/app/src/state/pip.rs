//! Picture in picture: another channel, small and without sound, while the viewer zaps.

use super::{Content, Effect, State};
use crate::tuner::Failure;
use nn_config::table;
use nn_dvb::ChannelId;
use nn_dvb::allocate::Refusal;
use nn_ui::Rect;

/// What the places below are measured in.
pub const SCREEN: (i32, i32) = (1280, 720);
/// To the edge of the screen.
const MARGIN: i32 = 50;

/// What the viewer can do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PipOrder {
    /// Opens it with the channel that is on, or closes it.
    Turn,
    Swap,
}

impl State {
    pub fn set_can_pip(&mut self, can: bool) {
        self.can_pip = can;
    }

    pub(super) fn can_pip(&self) -> bool {
        self.can_pip
    }

    /// The yellow key is for it, unless the viewer has given it another one.
    pub(super) fn yellow_is_pip(&self) -> bool {
        self.pip_fits() && self.profile.keys_for(&nn_ui::Action::Command("pip".into())).is_empty()
    }

    /// Whether there is a picture of a tuner to go with it. Anything else that plays needs the memory.
    pub fn pip_fits(&self) -> bool {
        self.can_pip
            && !self.radio
            && self.film.is_none()
            && self.stream.is_none()
            && self.depth == 0
            && !self.has_page()
            && !self.is_elsewhere()
            && !self.is_in_standby()
    }

    /// For a client. Why not, if it cannot be.
    pub fn pip_from_outside(&mut self, channel: Option<ChannelId>) -> Result<Vec<Effect>, String> {
        self.may_answer()?;
        match channel {
            None if self.pip.is_none() => Err("there is no small picture".into()),
            Some(_) if !self.pip_fits() => Err("a small picture goes with live TV of a tuner only".into()),
            Some(id) if self.is_web(id) || self.lists.channel(id).is_none_or(|channel| channel.is_radio()) => {
                Err("a small picture is there for TV channels of a tuner only".into())
            }
            channel => Ok(self.set_pip(channel)),
        }
    }

    pub fn pip(&self) -> Option<ChannelId> {
        self.pip
    }

    pub(super) fn turn_pip(&mut self) -> Vec<Effect> {
        match self.current() {
            _ if self.pip.is_some() => self.set_pip(None),
            Some(channel) if self.playing.is_some() => self.set_pip(Some(channel)),
            _ => Vec::new(),
        }
    }

    /// The channel that is marked in the list, or none if it is that already.
    pub(super) fn turn_pip_marked(&mut self) -> Vec<Effect> {
        let Some(channel) = self.listed_now().map(|at| self.channels[at]) else { return Vec::new() };
        self.set_pip(Some(channel).filter(|channel| self.pip != Some(*channel)))
    }

    /// The channel that is on becomes the small one, and the small one is on.
    pub(super) fn swap_pip(&mut self) -> Vec<Effect> {
        let (Some(small), Some(large)) = (self.pip, self.current()) else { return Vec::new() };
        if small == large {
            return Vec::new();
        }
        // first the zap: the tuner of the small picture has that channel already
        let mut effects = self.zap_to_channel(small);
        if self.current() == Some(small) {
            effects.extend(self.set_pip(Some(large)));
        }
        effects
    }

    pub(super) fn next_pip_corner(&mut self) -> Vec<Effect> {
        let corner = (self.settings.get(table::PIP_CORNER) + 1) % 4;
        self.set_number(table::PIP_CORNER.info(), corner)
    }

    fn set_pip(&mut self, channel: Option<ChannelId>) -> Vec<Effect> {
        if channel.is_some_and(|id| !self.pip_fits() || self.is_web(id)) {
            return Vec::new();
        }
        let mut effects = vec![Effect::Pip(channel)];
        effects.extend(self.pip_is(channel));
        effects
    }

    /// The list of the channels shows which one it is.
    fn pip_is(&mut self, channel: Option<ChannelId>) -> Vec<Effect> {
        let old = std::mem::replace(&mut self.pip, channel);
        for (at, index) in self.shelf.clone().channels().iter().enumerate() {
            if [old, channel].contains(&Some(self.channels[*index])) {
                let row = self.row(*index);
                self.list.set_row(at, row);
            }
        }
        let is_listed = matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Channels));
        is_listed.then_some(Effect::Draw).into_iter().collect()
    }

    /// Somebody else has its tuner, or something else plays.
    pub fn pip_gone(&mut self) -> Vec<Effect> {
        self.pip_is(None)
    }

    /// It did not come on; without a reason there was no picture.
    pub fn pip_failed(&mut self, why: Option<&Failure>) -> Vec<Effect> {
        let reason = match why {
            None => self.text("pip.no_picture").to_owned(),
            Some(Failure::Refused(Refusal::Busy)) => self.text("pip.busy").to_owned(),
            Some(_) => self.text("infoviewer.notavailable").to_owned(),
        };
        let mut effects = self.pip_gone();
        effects.extend(self.say_shortly("pip.failed", &reason));
        effects
    }

    /// Where it is on a screen of the size `SCREEN`.
    pub fn pip_place(&self) -> Rect {
        let w = SCREEN.0 * self.settings.get(table::PIP_SIZE) as i32 / 100;
        let h = w * 9 / 16;
        let corner = self.settings.get(table::PIP_CORNER);
        let x = if matches!(corner, 1 | 2) { SCREEN.0 - MARGIN - w } else { MARGIN };
        let y = if matches!(corner, 2 | 3) { SCREEN.1 - MARGIN - h } else { MARGIN };
        Rect::new(x, y, w, h)
    }

    /// Screens with a small picture of live TV would lie below it.
    pub fn shows_pip(&self) -> bool {
        self.window().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{TUNER, pmt, state};
    use super::*;
    use nn_dvb::psi::AudioCodec;
    use nn_ui::{Action, Colour};

    fn live(name: &str) -> Option<State> {
        let mut s = state(name)?;
        s.set_can_pip(true);
        s.start();
        on(&mut s);
        s.layers.clear();
        Some(s)
    }

    fn on(s: &mut State) {
        let channel = s.current().unwrap();
        s.found(channel, TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false)]));
    }

    fn press(s: &mut State, name: &str) -> Vec<Effect> {
        s.act(Action::Command(name.into()))
    }

    #[test]
    fn yellow_opens_and_closes_it() {
        let Some(mut s) = live("pip") else { return };
        let first = s.current().unwrap();
        assert_eq!(s.key_label(Colour::Yellow).unwrap(), s.text("pip.title"));
        assert_eq!(press(&mut s, "yellow"), [Effect::Pip(Some(first))]);
        s.act(Action::ChannelUp);
        assert!(s.pip() == Some(first) && s.current() != Some(first));
        assert!(s.channel_symbols(first).contains(&"marker_pip"));
        s.layers.clear();
        assert_eq!(press(&mut s, "yellow"), [Effect::Pip(None)]);
        assert_eq!(s.pip(), None);
    }

    #[test]
    fn a_key_of_its_own_gives_yellow_back() {
        let Some(mut s) = live("pip-key") else { return };
        s.take_keys("KEY_F9 = command pip\n");
        assert!(!s.yellow_is_pip());
        s.set_can_pip(false);
        assert_eq!(press(&mut s, "pip"), []);
    }

    #[test]
    fn the_pictures_are_swapped() {
        let Some(mut s) = live("pip-swap") else { return };
        let first = s.current().unwrap();
        assert_eq!(press(&mut s, "next"), []);
        press(&mut s, "yellow");
        assert_eq!(press(&mut s, "next"), []);
        s.act(Action::ChannelUp);
        on(&mut s);
        s.layers.clear();
        let second = s.current().unwrap();
        let effects = press(&mut s, "next");
        let at = |wanted: Effect| effects.iter().position(|effect| *effect == wanted).unwrap();
        assert!(at(Effect::Zap(first)) < at(Effect::Pip(Some(second))));
        assert_eq!((s.current(), s.pip()), (Some(first), Some(second)));
    }

    #[test]
    fn the_list_opens_what_is_marked() {
        let Some(mut s) = live("pip-list") else { return };
        s.act(Action::Confirm);
        s.act(Action::Down);
        let marked = s.channels[s.listed_now().unwrap()];
        assert_eq!(s.act(Action::PlayPause), [Effect::Pip(Some(marked)), Effect::Draw]);
        assert_eq!(s.act(Action::PlayPause), [Effect::Pip(None), Effect::Draw]);
        assert!(!s.pip_failed(None).is_empty());
    }

    #[test]
    fn it_goes_where_there_is_no_live_picture() {
        let Some(mut s) = live("pip-ends") else { return };
        press(&mut s, "yellow");
        assert!(s.pip_fits());
        s.go_to_standby(false);
        assert!(!s.pip_fits());
    }

    #[test]
    fn it_stands_in_its_corner() {
        let Some(mut s) = live("pip-corner") else { return };
        assert_eq!(s.pip_place(), Rect::new(50, 50, 320, 180));
        press(&mut s, "pip-corner");
        press(&mut s, "pip-corner");
        assert_eq!(s.pip_place(), Rect::new(910, 490, 320, 180));
    }
}
