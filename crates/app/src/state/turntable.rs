//! The cover beside the list of titles, and the record that fills the screen when the viewer only listens.

use super::jukebox::clock;
use super::{Action, Content, State};
use nn_config::table;
use nn_hal::listen::Listener;
use nn_ui::pictures::Known;
use nn_ui::turntable::{POINTS, STEP};
use nn_ui::{Canvas, Image, Rect, Turntable};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// After so long without a key the record comes.
const LISTENS: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(super) struct Deck {
    table: Option<Box<Turntable>>,
    next: Option<Instant>,
    /// When the music began.
    since: Option<Instant>,
    is_full: bool,
    /// Whether the sound may be read at all.
    pub(super) hears: bool,
    /// None within, if that failed.
    listener: Option<Option<Listener>>,
    /// How loud it was lately.
    peak: f32,
    /// The sound is drawn at every second step.
    is_odd: bool,
    /// What is drawn beside the list, and whether it was there already.
    beside: Option<(Beside, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Beside {
    place: Rect,
    pub(super) path: PathBuf,
}

/// So many samples are one point of the line.
const SAMPLES: usize = 6;
const SMOOTH: usize = 12;

/// The sound as a line that fills its room, and stands still where it repeats itself.
fn wave_of(samples: &[f32; 2 * POINTS * SAMPLES], peak: &mut f32) -> [f32; POINTS] {
    let mut points = [0.0; 2 * POINTS];
    for (point, some) in points.iter_mut().zip(samples.as_chunks::<SAMPLES>().0) {
        *point = some.iter().sum::<f32>() / SAMPLES as f32;
    }
    // a tube has no sharp corners
    for _ in 0..SMOOTH {
        let mut before = points[0];
        for i in 1..points.len() - 1 {
            let now = points[i];
            points[i] = (before + 2.0 * now + points[i + 1]) / 4.0;
            before = now;
        }
    }
    let loud = points.iter().fold(0.0_f32, |loud, point| loud.max(point.abs()));
    *peak = loud.max(*peak * 0.99).max(0.01);
    let from = (1..POINTS).find(|&i| points[i - 1] < 0.0 && points[i] >= 0.0).unwrap_or(0);
    std::array::from_fn(|i| points[from + i] / *peak)
}

impl Deck {
    fn turn(&mut self) {
        let Some(table) = &mut self.table else { return };
        table.turn();
        self.is_odd = !self.is_odd;
        if self.is_odd {
            return;
        }
        if !self.hears {
            return;
        }
        let listener = self.listener.get_or_insert_with(Listener::new);
        let mut samples = [0.0; 2 * POINTS * SAMPLES];
        let hears = listener.as_ref().is_some_and(|listener| listener.latest(&mut samples));
        table.set_wave(hears.then(|| wave_of(&samples, &mut self.peak)).as_ref());
    }
}

impl State {
    /// The sound can be read, so it is drawn.
    pub fn draw_sound(&mut self) {
        self.deck.hears = true;
    }

    /// Nothing is drawn any more that would notice.
    pub(super) fn stop_listening(&mut self) {
        self.deck.listener = None;
        self.radio_glow = Default::default();
    }

    fn has_deck(&self) -> bool {
        self.settings.get(table::AUDIOPLAYER_TURNTABLE) && self.radio_picture.is_some()
    }

    /// It moves, which is as good as a screensaver.
    pub(super) fn deck_turns(&self) -> bool {
        self.has_deck() && self.title_runs()
    }

    /// The list of titles is what the viewer looks at, and one of them is on.
    fn listens(&self) -> bool {
        self.has_deck()
            && self.jukebox_plays()
            && matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Music(_)))
            && self.over.is_empty()
            && !self.is_saving()
            && !(self.is_in_standby() || self.is_away() || self.has_page())
    }

    pub(super) fn music_begins(&mut self) {
        self.deck.since = Some(Instant::now());
    }

    fn listens_from(&self) -> Instant {
        self.saver.touched.max(self.deck.since.unwrap_or(self.saver.touched)) + LISTENS
    }

    pub(super) fn deck_is_full(&self) -> bool {
        self.deck.is_full && self.listens()
    }

    /// When the record goes on, or fills the screen.
    pub(super) fn deck_due(&self) -> Option<Instant> {
        if !self.listens() {
            return None;
        }
        if !self.deck.is_full {
            return self.title_runs().then(|| self.listens_from());
        }
        let is_coming = self.deck.table.as_ref().is_some_and(|table| table.is_coming());
        (self.title_runs() || is_coming).then(|| self.deck.next.unwrap_or_else(Instant::now))
    }

    pub(super) fn turn_deck(&mut self, now: Instant) {
        if !self.deck.is_full {
            self.deck.is_full = true;
            self.rearranged = true;
        }
        if self.deck.next.is_some_and(|next| next > now) {
            return;
        }
        // one that comes late is not made up for
        let next = self.deck.next.map_or(now, |next| next + STEP);
        self.deck.next = Some(if next <= now { now + STEP } else { next });
        if self.title_runs() {
            self.deck.turn();
        }
    }

    /// A key was pressed; whether it only brings the list back.
    pub(super) fn leave_deck(&mut self, action: &Action) -> bool {
        if matches!(action, Action::PlayPause | Action::Stop | Action::SeekForward | Action::SeekBack) {
            return false;
        }
        let was_full = self.deck_is_full();
        self.rearranged |= std::mem::take(&mut self.deck.is_full);
        was_full
    }

    /// Tells the record what is on.
    fn tell_deck(&mut self, place: Rect) {
        let Some((title, by, done, lines)) = self.title_playing().map(|on| {
            let time = if on.length.is_zero() {
                clock(on.place)
            } else {
                format!("{} / {}", clock(on.place), clock(on.length))
            };
            let of = on.place.as_millis() * 1000 / on.length.as_millis().max(1);
            // nobody knows how far a station is
            let done = if on.length.is_zero() { 300 } else { of.min(1000) as i32 };
            let (title, by) = if on.station.is_empty() { (on.title, on.by) } else { (on.station, on.name) };
            // some files have it in the title once more
            let bare = title.split_once(" - ").filter(|(name, _)| name.to_lowercase() == by.to_lowercase());
            let title = bare.map_or(title.as_str(), |(_, rest)| rest).to_owned();
            (title, by, done, time)
        }) else {
            return;
        };
        let cover = self.cover_on();
        let stands = !self.title_runs();
        let Some(dir) = self.radio_picture.as_ref().and_then(|path| path.parent()) else { return };
        let skin = &self.skin;
        let table = self.deck.table.get_or_insert_with(|| Box::new(Turntable::new(skin.clone(), dir)));
        table.set_place(place);
        table.set_cover(cover);
        table.set_done(done);
        table.set_lines([title, by, lines]);
        if stands {
            table.set_wave(Some(&[0.0; POINTS]));
            self.deck.listener = None;
        }
    }

    /// The large cover, where the list leaves room for it.
    pub(super) fn cover_beside(&mut self) -> Option<(Beside, Option<Rc<Image>>)> {
        let place = self.layers.iter().rev().find_map(|layer| match &layer.content {
            Content::Music(screen) => screen.video(),
            _ => None,
        });
        let place = place.filter(|_| self.jukebox_plays())?;
        let own = self.radio_picture.as_ref()?.with_file_name("turntable_label.png");
        for path in self.cover_on().into_iter().chain([own]) {
            let image = match self.skin.pictures.get(&path, (place.w, place.h)) {
                Known::There(image) => Some(image),
                Known::Not => None,
                Known::Unreadable => continue,
            };
            return Some((Beside { place, path }, image));
        }
        None
    }

    pub(super) fn draw_beside(
        deck: &mut Deck,
        canvas: &mut Canvas,
        wanted: Option<&(Beside, Option<Rc<Image>>)>,
        is_new: bool,
    ) {
        let now = wanted.map(|(beside, image)| (beside.clone(), image.is_some()));
        if !is_new && deck.beside == now {
            return;
        }
        if let Some((before, _)) = &deck.beside
            && now.is_none()
            && !is_new
        {
            canvas.fill(before.place, 0);
        }
        if let Some((Beside { place, .. }, image)) = wanted {
            canvas.fill(*place, 0xff00_0000);
            if let Some(image) = image {
                let (x, y) = ((place.w - image.width()) / 2, (place.h - image.height()) / 2);
                canvas.blit(image, place.x + x, place.y + y);
            }
        }
        deck.beside = now;
    }

    /// Over everything; whether it is.
    pub(super) fn draw_deck(&mut self, canvas: &mut Canvas) -> bool {
        if !self.deck_is_full() {
            self.rearranged |= std::mem::take(&mut self.deck.is_full);
            // the pictures are large
            self.deck.table = None;
            self.deck.listener = None;
            return false;
        }
        self.tell_deck(Rect::new(0, 0, self.screen.0, self.screen.1));
        let is_new = std::mem::take(&mut self.rearranged);
        let Some(table) = &mut self.deck.table else { return false };
        if is_new {
            canvas.fill(canvas.bounds(), 0xff00_0000);
            table.invalidate();
        }
        table.draw(canvas);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_stands_still() {
        let tone =
            |shift: usize| std::array::from_fn(|i| 0.1 * ((i + shift) as f32 / 480.0 * std::f32::consts::TAU).sin());
        let mut peak = 0.0;
        let first = wave_of(&tone(0), &mut peak);
        assert!(first.iter().fold(0.0_f32, |most, point| most.max(*point)) > 0.95);
        let next = wave_of(&tone(126), &mut peak);
        assert!(first.iter().zip(&next).all(|(a, b)| (a - b).abs() < 0.1));
        assert!(wave_of(&[0.0; 2 * POINTS * SAMPLES], &mut peak).iter().all(|point| *point == 0.0));
    }
}
