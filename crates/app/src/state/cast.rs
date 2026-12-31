//! What a phone or another program at home hands over to be played here. It uses the screens for films, music and
//! pictures; what the viewer has in their lists stays there.

use super::{Content, Effect, State};
use crate::media::{Kind, Track};
use nn_web::tv::{Cast, CastKind, Casting, Stage};
use std::path::Path;
use std::time::{Duration, Instant};

/// The next title or picture may follow; until then live TV stays away.
const GRACE: Duration = Duration::from_secs(8);

/// The last one.
pub(super) struct Handed {
    kind: Kind,
    /// The number of the film or the title.
    id: u64,
    address: String,
    /// When its screen goes, once it is over.
    over: Option<Instant>,
}

/// What it is if nobody says it: what the address ends with, else a film.
fn kind(cast: &Cast) -> Kind {
    match cast.kind {
        Some(CastKind::Film) => Kind::Film,
        Some(CastKind::Music) => Kind::Music,
        Some(CastKind::Picture) => Kind::Picture,
        None => Kind::of(Path::new(cast.address.split(['?', '#']).next().unwrap_or_default())).unwrap_or(Kind::Film),
    }
}

impl State {
    /// False while the viewer has something else on.
    pub fn cast(&mut self, cast: Cast) -> (bool, Vec<Effect>) {
        let film_is_theirs = self.film.is_none() || self.casting().stage != Stage::Stopped;
        if self.is_for_viewer() || self.depth > 0 || self.is_elsewhere() || !film_is_theirs {
            return (false, Vec::new());
        }
        let mut effects = self.forget_cast();
        let kind = kind(&cast);
        let name = if cast.title.is_empty() {
            let last = cast.address.split(['?', '#']).next().and_then(|address| address.rsplit('/').next());
            last.unwrap_or_default().to_owned()
        } else {
            cast.title
        };
        let address = cast.address.clone();
        let (by, logo, length) = (cast.by, cast.cover, cast.length);
        effects.extend(self.play_track(kind, Track { address: cast.address, name, by, logo, length, time: 0 }));
        // the phone says what comes next
        self.media.reel.iter_mut().for_each(|reel| reel.repeat = 0);
        self.media.cast = Some(Handed { kind, id: self.films, address, over: None });
        (true, effects)
    }

    /// The last one ends, and is no longer in the lists of the viewer.
    fn forget_cast(&mut self) -> Vec<Effect> {
        let Some(last) = self.media.cast.take() else { return Vec::new() };
        match last.kind {
            Kind::Film if self.film_with(last.id).is_some() => {
                let reel = self.media.reel.take();
                let effects = self.end_film();
                self.media.reel = reel;
                self.leave_reel();
                effects
            }
            Kind::Film => Vec::new(),
            Kind::Music => {
                let effects = if self.title_with(last.id).is_some() { self.stop_music() } else { Vec::new() };
                self.take_title_out(&last.address);
                effects
            }
            Kind::Picture => {
                self.take_picture_out(&last.address);
                Vec::new()
            }
        }
    }

    pub fn casting(&self) -> Casting {
        let Some(last) = self.media.cast.as_ref().filter(|last| last.over.is_none()) else {
            return Casting::default();
        };
        let stage = |is_open, stands| match (is_open, stands) {
            (false, _) => Stage::Opening,
            (true, true) => Stage::Stands,
            (true, false) => Stage::Plays,
        };
        match last.kind {
            Kind::Film => self.film_with(last.id).map(|(is_open, at, length, stands)| Casting {
                stage: stage(is_open, stands),
                at,
                length,
            }),
            Kind::Music => self.title_with(last.id).map(|(is_open, at, length, stands)| Casting {
                stage: stage(is_open, stands),
                at,
                length,
            }),
            Kind::Picture => {
                self.shows_picture(&last.address).then(|| Casting { stage: Stage::Plays, ..Casting::default() })
            }
        }
        .unwrap_or_default()
    }

    fn kind_on(&self) -> Option<Kind> {
        let is_on = self.casting().stage != Stage::Stopped;
        self.media.cast.as_ref().filter(|_| is_on).map(|last| last.kind)
    }

    /// Whether there was something to hold or to let go on.
    pub fn hold_cast(&mut self, on: bool) -> (bool, Vec<Effect>) {
        let stands = self.casting().stage == Stage::Stands;
        match self.kind_on() {
            Some(Kind::Film) => (true, self.set_speed(i32::from(!on))),
            Some(Kind::Music) if stands != on => (true, self.pause_music()),
            Some(Kind::Music) => (true, Vec::new()),
            Some(Kind::Picture) | None => (false, Vec::new()),
        }
    }

    pub fn seek_cast(&mut self, to: Duration) -> (bool, Vec<Effect>) {
        match self.kind_on() {
            Some(Kind::Film) => (true, self.go_to(to)),
            Some(Kind::Music) => (true, self.go_to_in_title(to)),
            Some(Kind::Picture) | None => (false, Vec::new()),
        }
    }

    pub fn stop_cast(&mut self) -> Vec<Effect> {
        match self.kind_on() {
            Some(Kind::Film) => self.leave_film(),
            Some(Kind::Music) => {
                let effects = self.stop_music();
                self.cast_is_over();
                effects
            }
            Some(Kind::Picture) => {
                self.cast_is_over();
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    /// The title is one of a phone, which knows what comes next.
    pub(super) fn is_cast(&self, id: u64) -> bool {
        self.media.cast.as_ref().is_some_and(|last| last.kind == Kind::Music && last.id == id)
    }

    pub(super) fn cast_is_over(&mut self) {
        self.media.cast.iter_mut().for_each(|last| last.over = Some(Instant::now() + GRACE));
    }

    pub(super) fn cast_due(&self) -> Option<Instant> {
        self.media.cast.as_ref()?.over
    }

    /// Nothing followed: live TV comes back, unless the viewer uses the screen.
    pub(super) fn end_cast(&mut self) -> Vec<Effect> {
        let effects = self.forget_cast();
        let is_on_top = matches!(
            self.layers.last().map(|layer| &layer.content),
            Some(Content::Music(_) | Content::Pictures(_) | Content::Photo(_))
        );
        if !is_on_top || self.jukebox_plays() {
            return effects;
        }
        effects.into_iter().chain(self.close_media()).collect()
    }
}
