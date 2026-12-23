//! Looking for programmes in the guide.

use super::programmes::Events;
use super::quick::Order;
use super::setup::{Does, Line, Place as Of, Words};
use super::*;
use nn_epg::{Entry, Field};
use nn_ui::MenuItem;

const CHANNEL: i64 = 0;
const BOUQUET: i64 = 1;
const ALL: i64 = 2;

/// What was looked for last.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Finder {
    pub text: String,
    scope: i64,
    field: i64,
    /// By its place in the list of channels.
    channel: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Scope,
    Field,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FindOrder {
    /// The page for it.
    Open,
    Start,
    /// What was looked for before.
    History,
    Take(String),
    Forget,
}

impl State {
    pub(super) fn find_order(&mut self, order: FindOrder) -> Vec<Effect> {
        match order {
            FindOrder::Open => self.open_finder(),
            FindOrder::Start => self.find_programmes(),
            FindOrder::History => self.show_searches(),
            FindOrder::Take(text) => {
                self.set_find_words(&text);
                self.pop()
            }
            FindOrder::Forget => {
                self.settings.clear_searches();
                self.renew_forms(true);
                let mut effects = self.pop();
                effects.push(Effect::SaveSettings);
                effects
            }
        }
    }

    /// With the title and the channel of the marked programme.
    fn open_finder(&mut self) -> Vec<Effect> {
        if let Some((channel, entry)) = self.shown_programme() {
            self.finder.text = entry.title;
            self.finder.channel = self.channels.iter().position(|id| *id == channel).unwrap_or(self.current);
        } else {
            self.finder.channel = self.current;
        }
        self.show_form(setup::Form::Finder)
    }

    pub(super) fn finder_lines(&self) -> Vec<Line> {
        let named = |key: &str| MenuItem::entry(self.text(key));
        let words = MenuItem { value: self.finder.text.clone(), ..named("eventfinder.keyword") };
        let scopes = [(CHANNEL, "timerlist.channel"), (BOUQUET, "bouquetlist.head"), (ALL, "channellist.head")];
        let fields = [(0, "find.title"), (1, "find.text"), (2, "find.extended"), (3, "find.anywhere")];
        let mut start = named("eventfinder.start_search");
        start.disabled = self.finder.text.trim().is_empty();
        let mut before = named("eventfinder.history");
        before.disabled = self.settings.searches().is_empty();
        let place = match self.finder.scope {
            CHANNEL => self.lists.channel(self.channels.get(self.finder.channel).copied().unwrap_or(ChannelId(0))),
            _ => None,
        };
        let mut scope = named("eventfinder.search_within_epg");
        scope.hint = match self.finder.scope {
            CHANNEL => place.map_or(String::new(), |channel| channel.display_name().to_owned()),
            BOUQUET => self.shelf.groups.get(self.shelf.open).map_or(String::new(), |group| group.name.clone()),
            _ => String::new(),
        };
        vec![
            (start, Does::Do(Order::Find(FindOrder::Start))),
            (words, Does::Write(Words::Find)),
            self.value_line(scope, Of::Find(Place::Scope), self.one_of(&scopes)),
            self.value_line(named("eventfinder.search_within_list"), Of::Find(Place::Field), self.one_of(&fields)),
            (before, Does::Do(Order::Find(FindOrder::History))),
        ]
    }

    pub(super) fn find_number(&self, place: Place) -> i64 {
        match place {
            Place::Scope => self.finder.scope,
            Place::Field => self.finder.field,
        }
    }

    pub(super) fn set_find_number(&mut self, place: Place, number: i64) {
        match place {
            Place::Scope => self.finder.scope = number,
            Place::Field => self.finder.field = number,
        }
    }

    pub(super) fn set_find_words(&mut self, text: &str) {
        text.trim().clone_into(&mut self.finder.text);
        self.renew_forms(false);
    }

    fn show_searches(&mut self) -> Vec<Effect> {
        let entry = |text: String| (MenuItem::entry(&text), Some(Order::Find(FindOrder::Take(text))));
        let mut entries: Vec<_> = self.settings.searches().into_iter().map(entry).collect();
        if !entries.is_empty() {
            entries.push((MenuItem::entry(self.text("find.forget")), Some(Order::Find(FindOrder::Forget))));
        }
        self.show_list("eventfinder.history", entries, "epglist.noevents", 0)
    }

    fn find_programmes(&mut self) -> Vec<Effect> {
        if self.finder.text.is_empty() {
            return Vec::new();
        }
        self.settings.add_search(&self.finder.text);
        let channel = self.finder.channel.min(self.channels.len().saturating_sub(1));
        self.renew_forms(false);
        let mut effects = self.push_events(channel, Some(self.finder.clone()));
        effects.push(Effect::SaveSettings);
        effects
    }

    /// Those that are not over yet, by their start.
    pub(super) fn matches_of(&self, finder: &Finder) -> Vec<(ChannelId, Entry)> {
        let places: Vec<usize> = match finder.scope {
            CHANNEL => vec![finder.channel],
            BOUQUET => self.shelf.channels().to_vec(),
            _ => (0..self.channels.len()).collect(),
        };
        let ids: Vec<ChannelId> = places.iter().filter_map(|at| self.channels.get(*at).copied()).collect();
        let field = [Field::Title, Field::Text, Field::Extended, Field::All][finder.field.clamp(0, 3) as usize];
        let mut found = self.programmes.search(&finder.text, field, &ids);
        found.retain(|(_, entry)| entry.end() > self.moment.now);
        if finder.scope == ALL {
            // regional channels send much of it together: the first of them counts
            let place: std::collections::HashMap<_, _> = ids.iter().enumerate().map(|(at, id)| (*id, at)).collect();
            found.sort_by_key(|(id, entry)| (entry.start, place.get(id).copied()));
            let mut seen = std::collections::HashSet::new();
            found.retain(|(_, entry)| seen.insert((entry.start, entry.duration, entry.title.clone())));
        }
        found
    }

    pub(super) fn find_title(&self, finder: &Finder) -> String {
        format!("{}: {}", self.text("eventfinder.search"), finder.text)
    }
}

impl Events {
    pub(super) fn is_search(&self) -> bool {
        self.finder.is_some()
    }
}
