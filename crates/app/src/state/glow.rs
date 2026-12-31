//! The picture of the radio mode moves with the sound.

use super::{Content, State};
use nn_config::table;
use nn_hal::listen::{Listener, RATE};
use nn_ui::pictures::Known;
use nn_ui::{Canvas, Glow, Rect};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(20);
/// The sound is looked at every second frame.
const SOUND: Duration = Duration::from_millis(40);
const SAMPLES: usize = RATE as usize / 25;
/// Quieter than this is silence.
const SILENCE: f32 = 0.002;
/// The beat is in what is lower than this, in hertz.
const LOW: f32 = 180.0;

/// How loud the low tones are, compared with the last seconds.
#[derive(Default)]
struct Beat {
    most: f32,
    least: f32,
    level: f32,
}

impl Beat {
    fn hear(&mut self, samples: &[f32]) -> u8 {
        let share = std::f32::consts::TAU * LOW / RATE as f32;
        let (mut low, mut sum) = (samples.first().copied().unwrap_or(0.0), 0.0);
        for sample in samples {
            low += (sample - low) * share;
            sum += low * low;
        }
        let loud = (sum / samples.len().max(1) as f32).sqrt();
        self.most = loud.max(self.most * 0.995);
        self.least = loud.min(self.least + (self.most - self.least) * 0.01);
        let room = self.most - self.least;
        let wanted = if self.most < SILENCE || room <= 0.0 { 0.0 } else { (loud - self.least) / room };
        // it comes at once and goes slowly
        self.level = wanted.max(self.level - 0.09);
        (self.level * 255.0) as u8
    }
}

#[derive(Default)]
pub(super) struct Radio {
    glow: Option<Glow>,
    next: Option<Instant>,
    since: Option<Instant>,
    heard: Option<Instant>,
    /// None within, if that failed.
    listener: Option<Option<Listener>>,
    beat: Beat,
    level: u8,
    /// The next drawing is one of these.
    is_due: bool,
}

impl State {
    /// The picture is there, and nothing but the infobar lies over it.
    fn glows(&self) -> bool {
        self.settings.get(table::RADIO_GLOW)
            && self.has_radio_picture()
            && !self.has_wizard()
            && self.layers.iter().all(|layer| matches!(layer.content, Content::Info(_)))
            && self.over.is_empty()
            && !(self.is_saving() || self.is_away() || self.has_page())
    }

    pub(super) fn glow_due(&self) -> Option<Instant> {
        // the first time at once
        self.glows().then(|| self.radio_glow.next.unwrap_or(self.saver.touched))
    }

    pub(super) fn go_on_glowing(&mut self, now: Instant) {
        let hears = self.deck.hears;
        let radio = &mut self.radio_glow;
        let since = *radio.since.get_or_insert(now);
        if hears && radio.heard.is_none_or(|heard| now >= heard + SOUND) {
            radio.heard = Some(now);
            let mut samples = [0.0; SAMPLES];
            let listener = radio.listener.get_or_insert_with(Listener::new);
            if !listener.as_ref().is_some_and(|listener| listener.latest(&mut samples)) {
                samples.fill(0.0);
            }
            radio.level = radio.beat.hear(&samples);
        }
        let step = if Glow::is_lit(now - since) { FRAME } else { SOUND };
        // one that comes late is not made up for
        let next = radio.next.map_or(now, |next| next + step);
        radio.next = Some(if next <= now { now + step } else { next });
        radio.is_due = true;
    }

    /// Draws only what moves, if nothing else is new; whether that was all.
    pub(super) fn draw_glow(&mut self, canvas: &mut Canvas) -> bool {
        if !self.glows() {
            self.radio_glow = Radio::default();
            return false;
        }
        if !std::mem::take(&mut self.radio_glow.is_due) || self.rearranged {
            return false;
        }
        let mut holes: Vec<Rect> = match self.places_of_marks() {
            Some(places) => places.to_vec(),
            None => return false,
        };
        for layer in &self.layers {
            if let Content::Info(bar) = &layer.content {
                if bar.is_stale() {
                    return false;
                }
                holes.extend(bar.places());
            }
        }
        let Some(path) = self.backdrop() else { return false };
        let Known::There(scene) = self.skin.pictures.get(path, self.size) else { return false };
        let corner = ((self.size.0 - scene.width()) / 2, (self.size.1 - scene.height()) / 2);
        if self.glow_of(&scene).is_none() {
            let plain = match self.skin.pictures.tint() {
                None => None,
                Some(tint) => match self.skin.pictures.take_plain(path, self.size) {
                    Known::There(plain) => Some((plain, tint)),
                    // until then it stands still
                    _ => return true,
                },
            };
            self.radio_glow.glow = Some(Glow::new(scene, plain));
        }
        let radio = &mut self.radio_glow;
        let since = radio.since.map(|since| since.elapsed()).unwrap_or_default();
        if let Some(glow) = &mut radio.glow {
            glow.go(canvas, corner, since, radio.level, &holes);
        }
        true
    }

    /// The picture as it is at the moment.
    pub(super) fn glow_of(&self, scene: &std::rc::Rc<nn_ui::Image>) -> Option<&Glow> {
        self.radio_glow.glow.as_ref().filter(|glow| glow.is_of(scene))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(loud: f32, hertz: f32) -> Vec<f32> {
        let at = |i: usize| loud * (i as f32 / RATE as f32 * hertz * std::f32::consts::TAU).sin();
        (0..SAMPLES).map(at).collect()
    }

    #[test]
    fn the_beat_is_in_the_low_tones() {
        let mut beat = Beat::default();
        assert_eq!(beat.hear(&[0.0; SAMPLES]), 0);
        for _ in 0..50 {
            beat.hear(&tone(0.05, 60.0));
        }
        assert!(beat.hear(&tone(0.5, 60.0)) > 240);
        // it fades within half a second, and a high tone does not count
        let after: Vec<u8> = (0..12).map(|_| beat.hear(&tone(0.05, 5_000.0))).collect();
        assert!(after.is_sorted_by(|a, b| a >= b) && after[0] > 200 && after[11] < 10, "{after:?}");
        // the same beat is as bright in a quiet piece
        let mut quiet = Beat::default();
        for _ in 0..50 {
            quiet.hear(&tone(0.005, 60.0));
        }
        assert!(quiet.hear(&tone(0.05, 60.0)) > 240);
    }
}
