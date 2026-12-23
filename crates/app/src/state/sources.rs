//! The pages with the lists of web channels and with the guides in the XMLTV format.

use super::browse::Aim;
use super::quick::Order;
use super::setup::{Does, Form, Line, Words};
use super::{Effect, State};
use nn_config::lists::Sources;
use nn_config::table;
use nn_ui::{Colour, MenuItem, Shortcut};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceOrder {
    Open,
    /// One of the user's entries, by its place.
    Entry(usize),
    Change(usize),
    Remove(usize),
    AddFile,
    AddAddress,
    Reload,
}

pub(super) fn endings(of: Sources) -> &'static [&'static str] {
    match of {
        Sources::WebTv | Sources::WebRadio => &["xml", "tv", "m3u", "m3u8"],
        Sources::Guides => &["xml", "gz", "xz"],
    }
}

pub(super) fn title(of: Sources) -> &'static str {
    match of {
        Sources::WebTv => "webtv.xml",
        Sources::WebRadio => "webradio.xml",
        Sources::Guides => "xmltv.xml",
    }
}

impl State {
    pub(super) fn source_order(&mut self, of: Sources, order: SourceOrder) -> Vec<Effect> {
        // the question what to do with the entry is answered
        let is_answer = matches!(order, SourceOrder::Change(_) | SourceOrder::Remove(_));
        let mut effects = if is_answer { self.pop() } else { Vec::new() };
        effects.extend(self.do_source_order(of, order));
        effects
    }

    fn do_source_order(&mut self, of: Sources, order: SourceOrder) -> Vec<Effect> {
        match order {
            SourceOrder::Open => self.show_form(Form::Sources(of)),
            SourceOrder::Entry(at) => {
                let Some(source) = self.settings.sources(of).into_iter().nth(at) else { return Vec::new() };
                let entry = |key, order| (MenuItem::entry(self.text(key)), Some(Order::Source(of, order)));
                let entries = vec![
                    entry("sources.change", SourceOrder::Change(at)),
                    entry("sources.remove", SourceOrder::Remove(at)),
                ];
                self.show_choice(&source, entries, 0)
            }
            SourceOrder::Change(at) => match self.settings.sources(of).get(at) {
                Some(source) if source.contains("://") => self.write(Words::Source(of, Some(at))),
                Some(source) => {
                    let dir = Path::new(source).parent().unwrap_or(Path::new("/")).to_owned();
                    vec![Effect::Browse(Aim::Source(of, Some(at)), dir)]
                }
                None => Vec::new(),
            },
            SourceOrder::Remove(at) => {
                let mut list = self.settings.sources(of);
                if at < list.len() {
                    list.remove(at);
                }
                self.set_sources(of, &list)
            }
            SourceOrder::AddFile => {
                let dir = match of {
                    Sources::WebTv => self.settings.get(table::LAST_WEBTV_DIR),
                    Sources::WebRadio => self.settings.get(table::LAST_WEBRADIO_DIR),
                    Sources::Guides => "/".into(),
                };
                vec![Effect::Browse(Aim::Source(of, None), dir.into())]
            }
            SourceOrder::AddAddress => self.write(Words::Source(of, None)),
            SourceOrder::Reload => {
                let mut effects = self.close_menus();
                effects.push(Effect::ReloadSources(true));
                effects
            }
        }
    }

    /// They are read at once.
    pub fn set_sources(&mut self, of: Sources, list: &[String]) -> Vec<Effect> {
        if self.settings.sources(of) == list {
            return Vec::new();
        }
        self.settings.set_sources(of, list);
        self.renew_forms(true);
        let mut effects = self.refresh();
        effects.push(Effect::ReloadSources(false));
        effects
    }

    /// Instead of the entry at this place, or behind all others.
    fn put_source(&mut self, of: Sources, at: Option<usize>, source: String) -> Vec<Effect> {
        let mut list = self.settings.sources(of);
        match at.filter(|at| *at < list.len()) {
            Some(at) => list[at] = source,
            None if list.contains(&source) => {}
            None => list.push(source),
        }
        self.set_sources(of, &list)
    }

    pub(super) fn source_picked(&mut self, of: Sources, at: Option<usize>, file: PathBuf) -> Vec<Effect> {
        let dir = file.parent().unwrap_or(Path::new("/")).display().to_string();
        match of {
            Sources::WebTv => self.settings.set(table::LAST_WEBTV_DIR, dir),
            Sources::WebRadio => self.settings.set(table::LAST_WEBRADIO_DIR, dir),
            Sources::Guides => {}
        }
        self.put_source(of, at, file.display().to_string())
    }

    /// What the viewer begins with.
    pub(super) fn source_words(&self, of: Sources, at: Option<usize>) -> String {
        let now = at.and_then(|at| self.settings.sources(of).into_iter().nth(at));
        now.unwrap_or_else(|| "http://".into())
    }

    pub(super) fn take_source(&mut self, of: Sources, at: Option<usize>, text: &str) -> Vec<Effect> {
        let text = text.trim();
        match text.split_once("://") {
            Some(("http" | "https", rest)) if !rest.is_empty() => self.put_source(of, at, text.to_owned()),
            // nothing was typed
            _ if text.is_empty() || text == "http://" => Vec::new(),
            _ => self.tell_of("sources.no_address"),
        }
    }

    pub(super) fn source_lines(&self, of: Sources) -> Vec<Line> {
        let own = self.settings.sources(of);
        let found = crate::webchannels::wanted_of(&self.settings, of);
        let mut lines: Vec<Line> = Vec::new();
        for (at, source) in own.iter().enumerate() {
            lines.push((MenuItem::entry(source.as_str()), Does::Do(Order::Source(of, SourceOrder::Entry(at)))));
        }
        // those that are found by themselves
        for source in found.into_iter().filter(|source| !own.contains(source)) {
            lines.push((MenuItem { disabled: true, ..MenuItem::entry(source) }, Does::Nothing));
        }
        if !lines.is_empty() {
            lines.push((MenuItem::separator(), Does::Nothing));
        }
        let buttons = [
            (Colour::Green, "sources.file", "sources.file_hint", SourceOrder::AddFile),
            (Colour::Yellow, "sources.address", "sources.address_hint", SourceOrder::AddAddress),
            (Colour::Blue, "sources.reload", "sources.reload_hint", SourceOrder::Reload),
        ];
        for (colour, name, hint, order) in buttons {
            let item = MenuItem { key: Some(Shortcut::Colour(colour)), ..self.named(name, hint) };
            lines.push((item, Does::Do(Order::Source(of, order))));
        }
        lines
    }
}
