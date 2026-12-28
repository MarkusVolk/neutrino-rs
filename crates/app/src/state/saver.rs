//! The screensaver: after a time without a key it covers what would burn in, until the next one.

use super::live::time_of_day;
use super::{Content, Effect, State};
use nn_config::table;
use nn_ui::{Action, Canvas, PhotoScreen, SaverScreen, Screen};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(super) struct Saver {
    /// The last key.
    pub(super) touched: Instant,
    on: Option<Box<On>>,
}

impl Default for Saver {
    fn default() -> Self {
        Self { touched: Instant::now(), on: None }
    }
}

struct On {
    clock: SaverScreen,
    /// Instead of the clock, where there are pictures.
    photo: PhotoScreen,
    pictures: Vec<PathBuf>,
    at: usize,
    /// When it came to its place, and when it goes to another one, if it does.
    begun: Instant,
    next: Option<Instant>,
    /// When something moves on the clock.
    frame: Option<Instant>,
    seed: u32,
}

impl On {
    fn random(&mut self) -> u32 {
        for (left, by) in [(true, 13), (false, 17), (true, 5)] {
            self.seed ^= if left { self.seed << by } else { self.seed >> by };
        }
        self.seed
    }

    /// One that is bright enough to be read.
    fn colour(&mut self) -> u32 {
        loop {
            let colour = self.random() & 0xff_ff_ff;
            let [_, r, g, b] = colour.to_be_bytes().map(u32::from);
            if r * 19595 + g * 38469 + b * 7471 >= 80 << 16 {
                return colour;
            }
        }
    }
}

impl State {
    /// Something is on that has no picture or one that stands, and the viewer does nothing else.
    fn may_save(&self) -> bool {
        if self.is_in_standby() || self.is_away() || self.has_page() || self.depth > 0 || !self.over.is_empty() {
            return false;
        }
        let is_bare = self.layers.is_empty();
        if let Some(film) = &self.film {
            return film.about().3 && (is_bare || self.bar_shown());
        }
        let has_music = matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Music(_)));
        self.jukebox_plays() && (is_bare || has_music)
            || is_bare && (self.radio && self.current().is_some() || self.is_held())
    }

    /// It may be over without a key, when a message comes.
    pub(super) fn is_saving(&self) -> bool {
        self.saver.on.is_some() && self.may_save()
    }

    /// When it comes, moves, or goes on to the next picture.
    pub(super) fn saver_due(&self) -> Option<Instant> {
        if let Some(on) = &self.saver.on {
            return on.next.into_iter().chain(on.frame).min();
        }
        let delay = u64::try_from(self.settings.get(table::SCREENSAVER_DELAY)).ok().filter(|delay| *delay > 0)?;
        self.may_save().then(|| self.saver.touched + Duration::from_secs(delay * 60))
    }

    /// The viewer has pressed a key. Whether that was only to see the screen again.
    pub(super) fn touch(&mut self, action: &Action) -> bool {
        self.saver.touched = Instant::now();
        let was_on = self.saver.on.take().is_some();
        self.rearranged |= was_on;
        let was_on = self.leave_deck(action) || was_on;
        was_on
            && !matches!(
                action,
                Action::VolumeUp | Action::VolumeDown | Action::Mute | Action::Standby | Action::PowerMenu
            )
    }

    pub(super) fn run_saver(&mut self, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(on) = &mut self.saver.on
            && on.next.is_none_or(|next| next > now)
        {
            on.clock.go_on(now - on.begun);
            on.frame = on.clock.rests().map(|rests| now + rests);
            return vec![Effect::Draw];
        }
        if self.saver.on.is_none() {
            self.rest_deck();
            let seed = self.moment.now as u32 | 1;
            let photo = PhotoScreen::new(self.skin.clone(), self.screen, String::new());
            let clock = SaverScreen::new(self.skin.clone(), self.screen);
            self.saver.on = Some(Box::new(On {
                clock,
                photo,
                pictures: Vec::new(),
                at: 0,
                begun: now,
                next: None,
                frame: None,
                seed,
            }));
            if self.settings.get(table::SCREENSAVER_MODE) == 0 {
                match self.cover_on().filter(|_| self.settings.get(table::AUDIOPLAYER_COVER_AS_SCREENSAVER)) {
                    Some(cover) => self.saver_pictures(vec![cover]),
                    None => {
                        let dir = self.settings.get(table::SCREENSAVER_DIR).into();
                        effects.push(Effect::Media(crate::media::Job::Saver(dir)));
                    }
                }
            }
        }
        let time = u64::try_from(self.settings.get(table::SCREENSAVER_TIMEOUT)).ok().filter(|time| *time > 0);
        let time = time.map(Duration::from_secs);
        let is_coloured = self.settings.get(table::SCREENSAVER_MODE) == 2;
        let is_random = self.settings.get(table::SCREENSAVER_RANDOM);
        self.tell_saver();
        let Some(on) = &mut self.saver.on else { return effects };
        (on.begun, on.next) = (now, time.map(|time| now + time));
        let place = (on.random(), on.random());
        let colour = if is_coloured { on.colour() } else { self.skin.theme.clock_text };
        on.clock.go(place, colour, time);
        on.frame = on.clock.rests().filter(|_| on.pictures.is_empty()).map(|rests| now + rests);
        if !on.pictures.is_empty() {
            on.at = if is_random { on.random() as usize } else { on.at + 1 } % on.pictures.len();
            let next = if is_random { None } else { on.pictures.get((on.at + 1) % on.pictures.len()).cloned() };
            on.photo.set(on.pictures.get(on.at).cloned(), next);
        }
        effects.push(Effect::Draw);
        effects
    }

    /// The pictures of the folder.
    pub(super) fn saver_pictures(&mut self, pictures: Vec<PathBuf>) {
        if let Some(on) = &mut self.saver.on {
            on.photo.set(pictures.first().cloned(), pictures.get(1).cloned());
            on.frame = on.frame.filter(|_| pictures.is_empty());
            (on.pictures, on.at) = (pictures, 0);
        }
    }

    /// One of them has been read. Whether they are what is seen.
    pub(super) fn saver_picture_read(&mut self) -> bool {
        let Some(on) = self.saver.on.as_mut().filter(|on| !on.pictures.is_empty()) else { return false };
        on.photo.renew();
        true
    }

    /// Time and title.
    fn tell_saver(&mut self) {
        let has_text = self.settings.get(table::SCREENSAVER_MODE_TEXT);
        let text = if has_text { self.title_on() } else { String::new() };
        let time = if self.moment.right { time_of_day(self.moment.now) } else { String::new() };
        if let Some(on) = &mut self.saver.on {
            on.clock.set(time, text);
        }
    }

    fn title_on(&self) -> String {
        if let Some(film) = &self.film {
            return film.about().0.to_owned();
        }
        if let Some(title) = self.music_on() {
            return title;
        }
        let info = self.info();
        let title = info.current.map(|programme| programme.title).filter(|title| !title.is_empty());
        title.map_or_else(|| info.name.clone(), |title| format!("{}: {title}", info.name))
    }

    /// Whether it has the screen.
    pub(super) fn draw_saver(&mut self, canvas: &mut Canvas) -> bool {
        if self.saver.on.is_some() && !self.may_save() {
            self.saver.on = None;
            self.rearranged = true;
        }
        self.tell_saver();
        let Some(on) = &mut self.saver.on else { return false };
        let screen: &mut dyn Screen = if on.pictures.is_empty() { &mut on.clock } else { &mut on.photo };
        if std::mem::take(&mut self.rearranged) {
            screen.invalidate();
        }
        screen.draw(canvas);
        true
    }
}
