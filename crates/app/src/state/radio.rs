//! What the running radio station says about itself.

use super::*;
use nn_dvb::TunerId;
use nn_dvb::psi::AudioCodec;
use nn_text::radiotext::RadioText;

impl State {
    /// The tuner, the PID and whether its sound is in LATM, if radio text is to be read.
    pub fn radio_text_source(&self) -> Option<(TunerId, u16, bool)> {
        if !self.is_radio() || !self.settings.get(table::RADIOTEXT_ENABLE) {
            return None;
        }
        let playing = self.playing.as_ref()?;
        let track = playing.pmt.audio.iter().find(|track| Some(track.pid) == playing.audio)?;
        let latm = match track.codec {
            AudioCodec::Mpeg => false,
            AudioCodec::AacLatm => true,
            _ => return None,
        };
        Some((playing.tuner, track.pid, latm))
    }

    pub fn set_radio_text(&mut self, text: RadioText) -> Vec<Effect> {
        self.radio_text = text;
        self.guide_shown()
    }

    pub(super) fn has_radio_text(&self) -> bool {
        !self.radio_text.lines.is_empty()
    }

    /// For the infobar.
    pub(super) fn radio_lines(&self) -> Option<(String, Vec<String>)> {
        if !self.has_radio_text() {
            return None;
        }
        let RadioText { kind, name, lines } = &self.radio_text;
        let title = self.text("miscsettings.radiotext");
        let kind = match kind {
            0 => name.clone(),
            1..=15 | 31 => self.text(&format!("radio.kind.{kind}")).to_owned(),
            _ => String::new(),
        };
        let title = if kind.is_empty() { title.to_owned() } else { format!("{title} ({kind})") };
        Some((title, lines.iter().cloned().collect()))
    }
}
