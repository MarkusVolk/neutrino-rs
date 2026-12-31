//! What the channel list looks like, and what it says about the marked channel.

use super::shelves::When;
use super::*;
use nn_dvb::lists::Quality;
use nn_epg::Entry;
use nn_ui::{Below, Beside, ListLook, Side};

/// More never fits beside the list.
const EVENTS: usize = 40;

pub(super) fn list_look(settings: &Settings) -> ListLook {
    let beside = settings.get(table::CHANNELLIST_ADDITIONAL);
    ListLook {
        beside: beside != 0,
        video: beside == 2,
        below: settings.get(table::CHANNELLIST_SHOW_INFOBOX),
        numbers: settings.get(table::CHANNELLIST_SHOW_NUMBERS),
        icons: false,
        event_right: settings.get(table::CHANNELLIST_EPGTEXT_ALIGNMENT) >= 2,
    }
}

impl State {
    /// Brings what is said about the marked channel up to date.
    pub(super) fn fill_marked(&mut self) {
        let id = self.listed_now().and_then(|at| self.channels.get(at)).copied();
        let entry = id.and_then(|id| self.shown_entry(id));
        let side = match self.settings.get(table::CHANNELLIST_SHOW_CHANNELLOGO) {
            1 => Some(Side::Right),
            2 => Some(Side::Left),
            4 => Some(Side::Middle),
            _ => None,
        };
        let logo = side.and_then(|side| Some((self.logos.of(self.lists.channel(id?)?)?, side)));
        self.list.set_logo(logo);
        if self.list.beside().is_some() {
            let text = self.beside_text || self.when == When::Prime;
            self.list.set_beside(match id {
                Some(id) if !text => Beside::Events(self.lines_from_now(id)),
                _ => Beside::Text(self.words_about(entry.as_ref())),
            });
        }
        if self.list.below().is_some() {
            self.list.set_below(id.map(|id| self.below(id, entry.as_ref())).unwrap_or_default());
        }
    }

    /// The programmes from now on.
    fn lines_from_now(&self, id: ChannelId) -> Vec<(String, String)> {
        let entries = self.coming(id).into_iter().take(EVENTS);
        let mut events: Vec<_> = entries.map(|entry| (live::time_of_day(entry.start), entry.title)).collect();
        if events.is_empty() || !self.moment.right {
            events = vec![(String::new(), self.text("epglist.noevents").to_owned())];
        }
        events
    }

    fn words_about(&self, entry: Option<&Entry>) -> String {
        let (short, long) = entry.map(|entry| self.description(entry)).unwrap_or_default();
        let text = [short, long].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
        if text.is_empty() { self.text("epgviewer.nodetailed").to_owned() } else { text }
    }

    fn below(&self, id: ChannelId, entry: Option<&Entry>) -> Below {
        let channel = self.lists.channel(id);
        let minutes = self.text("unit.short.minute");
        let mut lines = Below::default();
        if let Some(entry) = entry {
            let (word, time) = if self.when == When::Now {
                let gone = (self.moment.now - entry.start + 30).max(0) / 60;
                let left = (entry.end() - self.moment.now).max(0) / 60;
                ("channellist.since", format!("({gone} / {left} {minutes})"))
            } else {
                ("channellist.start", format!("({} {minutes})", entry.duration / 60))
            };
            let (short, long) = self.description(entry);
            let first = [short, long].into_iter().find(|text| !text.trim().is_empty()).unwrap_or_default();
            let first = first.trim().lines().next().unwrap_or_default().to_owned();
            lines[0] = (entry.title.clone(), format!("{} {}", self.text(word), live::time_of_day(entry.start)));
            lines[1] = (first, time);
        } else if let Some(text) = self.web_description(id) {
            lines[0].0 = text.to_owned();
        }
        match self.settings.get(table::CHANNELLIST_FOOT) {
            0 => {
                lines[2].0 = channel.map_or(String::new(), |channel| match &channel.url {
                    Some(url) => url.clone(),
                    None => {
                        let transponder = channel.transponder.and_then(|id| self.lists.transponders.get(&id));
                        let place = transponder.map(|t| scan::describe(&t.tuning)).unwrap_or_default();
                        let source = self.lists.sources.get(&channel.position).map_or("", String::as_str);
                        format!("{place} ({source})")
                    }
                });
            }
            1 if self.when == When::Now && self.moment.right => {
                if let Some(next) = self.programmes.now_next(id, self.moment.now).next {
                    let from = format!("{} {}", self.text("word.from"), live::time_of_day(next.start));
                    lines[2] = (next.title, from);
                }
            }
            _ => {}
        }
        lines
    }

    /// The icons at the end of a row.
    pub(super) fn channel_symbols(&self, id: ChannelId) -> Vec<&'static str> {
        let Some(channel) = self.lists.channel(id) else { return Vec::new() };
        let quality = self.settings.get(table::CHANNELLIST_SHOW_RES_ICON).then(|| match channel.quality() {
            Quality::Sd => "marker_sd",
            Quality::Hd => "marker_hd",
            Quality::Uhd => "marker_uhd",
        });
        let symbols = [
            (self.pip() == Some(id)).then_some("marker_pip"),
            (self.recorded(id) || self.taped(id).is_some()).then_some("marker_record"),
            channel.url.is_some().then_some("marker_streaming"),
            channel.scrambled.then_some("marker_scrambled"),
            quality,
        ];
        symbols.into_iter().flatten().collect()
    }

    // --- keys ---

    /// Between the programmes to come and the text about the one that is shown.
    pub(super) fn turn_beside(&mut self) -> Vec<Effect> {
        if self.list.beside().is_none() {
            return Vec::new();
        }
        self.beside_text = !self.beside_text;
        self.name_list();
        self.fill_marked();
        vec![Effect::Draw]
    }

    /// Whether each move in the list zaps at once.
    pub(super) fn turn_zapping(&mut self) -> Vec<Effect> {
        if self.settings.get(table::CHANNELLIST_NEW_ZAP_MODE) == 0 {
            return Vec::new();
        }
        self.zaps_along = !self.zaps_along;
        self.name_list();
        let mut effects = self.zap_along();
        effects.push(Effect::Draw);
        effects
    }

    /// After a move in the list.
    pub(super) fn zap_along(&mut self) -> Vec<Effect> {
        let marked = self.listed_now().filter(|at| self.zaps_along && self.can_zap(self.channels[*at]));
        let Some(at) = marked else { return Vec::new() };
        self.home = self.shelf.clone();
        self.zap_to(at)
    }

    pub(super) fn record_marked(&mut self, sure: bool) -> Vec<Effect> {
        let marked = self.listed_now().and_then(|at| self.channels.get(at)).copied();
        let Some(channel) = marked.filter(|id| self.can_zap(*id)) else { return Vec::new() };
        if self.recorded(channel) && !sure {
            let text = self.text("recording.is_running").to_owned();
            return self.ask(&text, true, Order::RecordMarked);
        }
        self.record(channel)
    }

    pub(super) fn stop_marked(&mut self) -> Vec<Effect> {
        let marked = self.listed_now().and_then(|at| self.channels.get(at)).copied();
        let Some((id, title)) = marked.and_then(|channel| self.recording_of(channel)) else { return Vec::new() };
        let text = format!("{}?\n{title}", self.text("mainmenu.recording_stop"));
        self.ask(&text, false, Order::StopRecording(id))
    }

    /// The marked channel becomes a favourite, and the next one is marked.
    pub(super) fn add_marked(&mut self) -> Vec<Effect> {
        let marked = self.listed_now().and_then(|at| self.channels.get(at)).copied();
        let Some(channel) = marked else { return Vec::new() };
        self.list.select((self.list.selected() + 1).min(self.list.rows().len().saturating_sub(1)));
        self.fill_rows();
        vec![Effect::AddFavourite(channel), Effect::Draw]
    }
}
