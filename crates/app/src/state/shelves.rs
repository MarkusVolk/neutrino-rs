//! What the channel list shows: the bouquets by their kind, television and radio.

use super::quick::Order;
use super::timer_page::Picks;
use super::{Content, Effect, State};
use nn_config::table;
use nn_dvb::lists::{Bouquet, BouquetKind, Channel, Quality};
use nn_dvb::{ChannelId, Lists};
use nn_epg::Entry;
use nn_ui::pictures::Known;
use nn_ui::{Canvas, Colour, Command, ListScreen, MenuItem, Row};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

/// Numbered as in the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Favourites,
    Providers,
    Web,
    Satellites,
    All,
}

impl Kind {
    /// In the order Left and Right go.
    const TURN: [Self; 5] = [Self::Favourites, Self::Providers, Self::Satellites, Self::All, Self::Web];

    fn from_number(number: i64) -> Self {
        match number {
            0 => Self::Favourites,
            2 => Self::Web,
            3 => Self::Satellites,
            4 => Self::All,
            _ => Self::Providers,
        }
    }

    fn number(self) -> i64 {
        self as i64
    }

    fn name(self) -> &'static str {
        match self {
            Self::Favourites => "channellist.favs",
            Self::Providers => "channellist.provs",
            Self::Web => "channellist.web",
            Self::Satellites => "channellist.sats",
            Self::All => "channellist.head",
        }
    }
}

/// Which programme the list shows of each channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum When {
    #[default]
    Now,
    Next,
    /// After eight in the evening.
    Prime,
}

impl When {
    /// The one that comes with the key.
    fn other(self) -> (Self, &'static str) {
        match self {
            Self::Now => (Self::Next, "infoviewer.next"),
            Self::Next => (Self::Prime, "channellist.primetime"),
            Self::Prime => (Self::Now, "infoviewer.now"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Group {
    pub name: String,
    pub symbols: Vec<&'static str>,
    /// By their places among all channels.
    pub channels: Vec<usize>,
}

/// The bouquets of a kind and the one that is open.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shelf {
    pub kind: Kind,
    pub groups: Rc<Vec<Group>>,
    pub open: usize,
}

impl Shelf {
    pub fn channels(&self) -> &[usize] {
        self.groups.get(self.open).map_or(&[], |group| &group.channels)
    }

    fn is_empty(&self) -> bool {
        self.groups.iter().all(|group| group.channels.is_empty())
    }

    /// Opens the first bouquet that has the channel, if the open one does not.
    pub fn go_to(&mut self, channel: usize) -> bool {
        let has = |group: &Group| group.channels.contains(&channel);
        if !self.groups.get(self.open).is_some_and(has) {
            let Some(at) = self.groups.iter().position(has) else { return false };
            self.open = at;
        }
        true
    }

    /// The next bouquet with channels, around the ends.
    pub fn beside(&self, by: isize) -> usize {
        let count = self.groups.len();
        let others = (1..count).map(|far| (self.open as isize + by * far as isize).rem_euclid(count as isize) as usize);
        others.into_iter().find(|at| !self.groups[*at].channels.is_empty()).unwrap_or(self.open)
    }
}

/// All channels of a mode, in the order of the bouquets, with those that are in none at the end.
pub fn channels_of(lists: &Lists, radio: bool) -> Vec<ChannelId> {
    // a favourite is in its provider's bouquet, too
    let mut seen = HashSet::new();
    let bouquets = if radio { &lists.radio } else { &lists.tv };
    let shown = bouquets.iter().flat_map(|bouquet| lists.channels_of(bouquet)).filter(|channel| channel.present);
    let mut rest: Vec<_> = lists.channels.values().filter(|channel| channel.is_radio() == radio).collect();
    rest.sort_by_cached_key(|channel| (!channel.present, channel.display_name().to_lowercase()));
    let good = shown.chain(rest).filter(|channel| seen.insert(channel.id));
    good.map(|channel| channel.id).collect()
}

/// The next row whose name begins with a letter of this key of a phone.
pub(super) fn next_with_letter(list: &ListScreen, digit: u8) -> Option<usize> {
    let rows = list.rows();
    next_letter(rows.len(), |at| &rows[at].name, list.selected(), digit)
}

/// The next of so many names behind one that begins with a letter on this key.
pub(super) fn next_letter<'a>(
    count: usize,
    name: impl Fn(usize) -> &'a str,
    selected: usize,
    digit: u8,
) -> Option<usize> {
    const KEYS: [&str; 10] = ["0", "1", "abcä2", "def3", "ghi4", "jkl5", "mnoö6", "pqrsß7", "tuvü8", "wxyz9"];
    let from = selected + 1;
    let begins = |at: &usize| {
        let first = name(at % count).to_lowercase().chars().next();
        first.is_some_and(|letter| KEYS[usize::from(digit) % 10].contains(letter))
    };
    (from..from + count).find(begins).map(|at| at % count)
}

impl State {
    // --- the bouquets ---

    fn name_of<'a>(&'a self, bouquet: &'a Bouquet) -> &'a str {
        match bouquet.kind {
            BouquetKind::Rest => self.text("bouquetname.other"),
            _ if bouquet.is_favourites() => self.text("favorites.bouquetname"),
            _ => &bouquet.name,
        }
    }

    /// Whether its guide is read, and whether it has channels that need a card.
    fn bouquet_symbols(&self, bouquet: &Bouquet) -> Vec<&'static str> {
        let scans = bouquet.scanned && self.settings.get(table::EPG_SCAN) == super::guide_scan::MARKED;
        let scrambled = self.lists.channels_of(bouquet).any(|channel| channel.scrambled);
        [scans.then_some("marker_epg"), scrambled.then_some("marker_scrambled")].into_iter().flatten().collect()
    }

    fn groups(&self, kind: Kind) -> Vec<Group> {
        let place: HashMap<ChannelId, usize> = self.channels.iter().enumerate().map(|(at, id)| (*id, at)).collect();
        let bouquets = if self.radio { &self.lists.radio } else { &self.lists.tv };
        let of = |wanted: fn(BouquetKind) -> bool| -> Vec<Group> {
            let bouquets = bouquets.iter().filter(|bouquet| wanted(bouquet.kind));
            let group = |bouquet: &Bouquet| Group {
                name: self.name_of(bouquet).to_owned(),
                symbols: self.bouquet_symbols(bouquet),
                channels: bouquet.channels.iter().filter_map(|id| place.get(id).copied()).collect(),
            };
            bouquets.map(group).collect()
        };
        let channel = |at: &usize| self.lists.channel(self.channels[*at]);
        let some = |wanted: &dyn Fn(&Channel) -> bool| -> Vec<usize> {
            (0..self.channels.len()).filter(|at| channel(at).is_some_and(wanted)).collect()
        };
        let mut groups = match kind {
            Kind::Favourites => {
                let mut groups = of(|kind| kind == BouquetKind::User);
                groups.retain(|group| !group.channels.is_empty() || self.settings.get(table::SHOW_EMPTY_FAVORITES));
                return groups;
            }
            Kind::Web => return of(|kind| kind == BouquetKind::Web),
            Kind::Providers => of(|kind| !matches!(kind, BouquetKind::User | BouquetKind::Web)),
            Kind::Satellites => {
                let group = |(position, name): (&i16, &String)| Group {
                    name: name.clone(),
                    symbols: Vec::new(),
                    channels: some(&|channel| {
                        channel.present && channel.url.is_none() && channel.position == *position
                    }),
                };
                self.lists.sources.iter().map(group).collect()
            }
            Kind::All => {
                type Has = dyn Fn(&Channel) -> bool;
                fn is(channel: &Channel, quality: Quality) -> bool {
                    channel.present && channel.url.is_none() && channel.quality() == quality
                }
                let web = if self.radio { table::MAKE_WEBRADIO_LIST } else { table::MAKE_WEBTV_LIST };
                let web_name = if self.radio { "bouquetname.webradio" } else { "bouquetname.webtv" };
                let lists: [(&str, _, &Has); 6] = [
                    ("channellist.head", None, &|channel| channel.present && channel.url.is_none()),
                    ("bouquetname.hdtv", Some(table::MAKE_HD_LIST), &|channel| is(channel, Quality::Hd)),
                    ("bouquetname.uhdtv", Some(table::MAKE_HD_LIST), &|channel| is(channel, Quality::Uhd)),
                    (web_name, Some(web), &|channel| channel.url.is_some()),
                    ("bouquetname.new", Some(table::MAKE_NEW_LIST), &|channel| channel.is_new),
                    ("bouquetname.removed", Some(table::MAKE_REMOVED_LIST), &|channel| !channel.present),
                ];
                let wanted = lists.into_iter().filter(|(_, setting, _)| setting.is_none_or(|s| self.settings.get(s)));
                let group = |(name, _, has): (&str, _, &Has)| Group {
                    name: self.text(name).to_owned(),
                    symbols: Vec::new(),
                    channels: some(has),
                };
                wanted.map(group).collect()
            }
        };
        groups.retain(|group| !group.channels.is_empty());
        let by = self.settings.get(table::CHANNELLIST_SORT_MODE);
        let name = |at: &usize| channel(at).map_or(String::new(), |channel| channel.display_name().to_lowercase());
        for group in &mut groups {
            // equal ones go by name
            group.channels.sort_by_cached_key(name);
            group.channels.sort_by(|a, b| match (channel(a), channel(b)) {
                (Some(a), Some(b)) => match by {
                    1 => (a.id.0 >> 48).cmp(&(b.id.0 >> 48)).then(a.transponder.cmp(&b.transponder)),
                    2 => a.position.cmp(&b.position),
                    3 => a.number.cmp(&b.number),
                    _ => Ordering::Equal,
                },
                _ => Ordering::Equal,
            });
        }
        groups
    }

    /// Open at the bouquet with the channel, or at the first one that has any.
    fn shelf_of(&self, kind: Kind, channel: usize) -> Shelf {
        let groups = self.groups(kind);
        let first = groups.iter().position(|group| !group.channels.is_empty()).unwrap_or(0);
        let mut shelf = Shelf { kind, groups: Rc::new(groups), open: first };
        shelf.go_to(channel);
        shelf
    }

    /// The list goes to where the channel is found first, the favourites before all others.
    pub(super) fn show_first_shelf(&mut self, channel: usize) {
        self.shelf = self.home_of(Kind::Favourites, channel);
        self.fill_list(self.current);
    }

    /// Of this kind if the channel is there, else of one that has it.
    fn home_of(&self, kind: Kind, channel: usize) -> Shelf {
        let kinds = [kind, Kind::Providers, Kind::Web, Kind::All];
        let shelves = kinds.into_iter().map(|kind| self.shelf_of(kind, channel));
        let good = shelves.into_iter().find(|shelf| shelf.channels().contains(&channel));
        good.unwrap_or_else(|| self.shelf_of(Kind::All, channel))
    }

    /// What the viewer wants to begin with.
    pub(super) fn first_kind(&self) -> Kind {
        let (first, last) = if self.radio {
            (self.settings.get(table::CHANNEL_MODE_INITIAL_RADIO), table::CHANNEL_MODE_RADIO)
        } else {
            (self.settings.get(table::CHANNEL_MODE_INITIAL), table::CHANNEL_MODE)
        };
        Kind::from_number(if first < 0 { self.settings.get(last) } else { first })
    }

    pub(super) fn set_home(&mut self, kind: Kind) {
        self.home = self.home_of(kind, self.current);
        self.shelf = self.home.clone();
    }

    /// The bouquets as they are now, the same ones open.
    pub(super) fn renew_shelves(&mut self) {
        let same = |shelf: &Shelf| {
            let name = shelf.groups.get(shelf.open).map(|group| &group.name);
            let mut new = self.shelf_of(shelf.kind, self.current);
            if let Some(at) = new.groups.iter().position(|group| Some(&group.name) == name) {
                new.open = at;
            }
            new
        };
        let (mut home, shelf) = (same(&self.home), same(&self.shelf));
        if !home.go_to(self.current) {
            home = self.home_of(home.kind, self.current);
        }
        (self.home, self.shelf) = (home, shelf);
        self.renew_bouquets();
    }

    /// The channel that is on now is in the bouquet that is open.
    pub(super) fn go_home(&mut self) {
        if !self.home.go_to(self.current) {
            self.home = self.home_of(self.home.kind, self.current);
        }
    }

    /// So many places further in its bouquet, or over its end where the viewer wants that. With the bouquet.
    pub(super) fn next_to(&self, at: usize, by: isize) -> (usize, usize) {
        let mut shelf = self.home.clone();
        if !shelf.go_to(at) {
            shelf = self.home_of(shelf.kind, at);
        }
        let channels = shelf.channels();
        let Some(place) = channels.iter().position(|other| *other == at) else { return (shelf.open, at) };
        let next = place as isize + by;
        let count = channels.len() as isize;
        if (0..count).contains(&next) || self.settings.get(table::ZAP_CYCLE) {
            return (shelf.open, channels[next.rem_euclid(count) as usize]);
        }
        shelf.open = shelf.beside(by.signum());
        let channels = shelf.channels();
        (shelf.open, if by > 0 { channels[0] } else { channels[channels.len() - 1] })
    }

    // --- the channel list ---

    pub(super) fn listed(&self, row: usize) -> Option<usize> {
        self.shelf.channels().get(row).copied()
    }

    /// The channel that is marked in the list, by its place among all.
    pub(super) fn listed_now(&self) -> Option<usize> {
        self.listed(self.list.selected())
    }

    pub(super) fn show_channels(&mut self) -> Vec<Effect> {
        self.when = When::Now;
        self.beside_text = false;
        self.zaps_along = self.settings.get(table::CHANNELLIST_NEW_ZAP_MODE) == 2;
        self.shelf = self.home.clone();
        if self.settings.get(table::BOUQUETLIST_MODE) == 1 {
            return self.show_shelf(Kind::Favourites);
        }
        self.fill_list(self.current);
        self.push(Content::Channels)
    }

    pub(super) fn turn_shelf(&mut self, by: isize) -> Vec<Effect> {
        self.shelf.open = self.shelf.beside(by);
        self.fill_list(self.current);
        vec![Effect::Draw]
    }

    pub(super) fn turn_when(&mut self) -> Vec<Effect> {
        self.when = self.when.other().0;
        self.name_list();
        self.fill_rows();
        vec![Effect::Draw]
    }

    pub(super) fn sort_channels(&mut self) -> Vec<Effect> {
        if self.shelf.kind == Kind::Favourites {
            return Vec::new();
        }
        let channel = self.listed_now();
        let next = (self.settings.get(table::CHANNELLIST_SORT_MODE) + 1).rem_euclid(4);
        self.settings.set(table::CHANNELLIST_SORT_MODE, next);
        self.renew_shelves();
        self.fill_list(channel.unwrap_or(self.current));
        vec![Effect::SaveSettings, Effect::Draw]
    }

    /// The editor, with the open bouquet marked.
    pub(super) fn edit_listed(&mut self) -> Vec<Effect> {
        let bouquets = if self.radio { &self.lists.radio } else { &self.lists.tv };
        let open = self.shelf.groups.get(self.shelf.open).map(|group| group.name.as_str());
        let bouquet = bouquets.iter().find(|bouquet| Some(self.name_of(bouquet)) == open);
        let name = bouquet.filter(|b| b.kind != BouquetKind::Rest).map(|bouquet| bouquet.name.clone());
        let mut effects = self.show_editor();
        if let Some(name) = name {
            effects.extend(self.mark_bouquet(&name));
        }
        effects
    }

    /// Those of the open bouquet, or only the one that is marked.
    pub(super) fn take_mark_of_new(&mut self, all: bool) -> Vec<Effect> {
        let marked = self.listed_now();
        let channels = self.shelf.channels().iter().filter(|at| all || Some(**at) == marked);
        vec![Effect::NoLongerNew(channels.map(|at| self.channels[*at]).collect())]
    }

    /// The channels that come with this one.
    pub(super) fn show_transponder(&mut self, channel: Option<ChannelId>) -> Vec<Effect> {
        let of = channel.and_then(|id| self.lists.channel(id)?.transponder);
        let is_there = |channel: &Channel| of.is_some() && channel.transponder == of && channel.present;
        let channels = self.channels.iter().filter_map(|id| self.lists.channel(*id));
        let channels: Vec<_> = channels.filter(|channel| is_there(channel)).collect();
        let selected = channels.iter().position(|other| Some(other.id) == channel).unwrap_or(0);
        let entry = |channel: &&Channel| {
            let item = MenuItem { value: self.on_air(channel.id).0, ..MenuItem::entry(channel.display_name()) };
            (item, Some(Order::Zap(channel.id)))
        };
        let entries = channels.iter().map(entry).collect();
        self.show_list("channellist.current_tp", entries, "channellist.nonefound", selected)
    }

    /// Which of the favourites the marked channel goes to.
    pub(super) fn show_own_bouquets(&mut self) -> Vec<Effect> {
        let Some(channel) = self.listed_now().map(|at| self.channels[at]) else { return Vec::new() };
        // one may be there for television alone
        let mut names: Vec<(&str, &str)> = Vec::new();
        for bouquet in self.lists.tv.iter().chain(&self.lists.radio).filter(|b| b.kind == BouquetKind::User) {
            if !names.iter().any(|(name, _)| *name == bouquet.name) {
                names.push((&bouquet.name, self.name_of(bouquet)));
            }
        }
        let entry =
            |(name, shown): (&str, &str)| (MenuItem::entry(shown), Some(Order::AddToBouquet(channel, name.to_owned())));
        let entries = names.into_iter().map(entry).collect();
        self.show_list("bouquetlist.head", entries, "bouquet.none", 0)
    }

    /// To the bouquet with the number that is typed; to the one it began with if there is none.
    pub(super) fn type_shelf(&mut self, digit: u8) -> Vec<Effect> {
        let Some(Content::Shelves { screen, before }) = self.layers.last_mut().map(|layer| &mut layer.content) else {
            return Vec::new();
        };
        // what was typed goes on as long as the marker is still there
        let typed = if self.typed_shelf == screen.selected() + 1 { self.typed_shelf } else { 0 };
        let count = screen.rows().len();
        let numbers = [typed * 10 + usize::from(digit), usize::from(digit)];
        let number = numbers.into_iter().find(|number| (1..=count).contains(number));
        self.typed_shelf = number.unwrap_or(0);
        screen.select(number.map_or(before.open.min(count.saturating_sub(1)), |number| number - 1));
        vec![Effect::Draw]
    }

    /// To the next channel that begins with a letter of this key.
    pub(super) fn jump_to_letter(&mut self, digit: u8) -> Vec<Effect> {
        let Some(at) = next_with_letter(&self.list, digit) else { return Vec::new() };
        self.list.select(at);
        self.fill_rows();
        vec![Effect::Draw]
    }

    /// The texts of the channel list.
    pub(super) fn name_list(&mut self) {
        let mut title = self.shelf.groups.get(self.shelf.open).map_or_else(String::new, |group| group.name.clone());
        let shown = match self.when {
            When::Now => None,
            When::Next => Some("infoviewer.next"),
            When::Prime => Some("channellist.primetime"),
        };
        if title.is_empty() {
            title = self.text("channellist.head").to_owned();
        }
        if let Some(shown) = shown {
            title = format!("{title} - {}", self.text(shown));
        }
        if self.zaps_along {
            title = format!("{title} - {}", self.text("channellist.new_zap_mode"));
        }
        let command = |name: &str, key: &str| Command::new(name, self.text(key));
        let mut commands = vec![
            command("epg", "eventlist.name").on(Colour::Red),
            command("shelves", "bouquetlist.head").on(Colour::Yellow),
            command("when", self.when.other().1).on(Colour::Blue),
            command("favourite", "favorites.menueadd"),
            command("add", "extra.add_to_bouquet"),
            command("about", "EPGMenu.eventinfo"),
            command("edit", "bouqueteditor.name"),
        ];
        if self.shelf.kind != Kind::Favourites {
            let sorted = match self.settings.get(table::CHANNELLIST_SORT_MODE) {
                1 => "channellist.foot_sort_freq",
                2 => "channellist.foot_sort_sat",
                3 => "channellist.foot_sort_chnum",
                _ => "channellist.foot_sort_alpha",
            };
            commands.insert(1, command("sort", sorted).on(Colour::Green));
        }
        if self.list.beside().is_some() {
            let text = if self.beside_text { "channellist.additional_list" } else { "channellist.additional_desc" };
            let beside = command("beside", text);
            if self.shelf.kind == Kind::Favourites {
                commands.insert(1, beside.on(Colour::Green));
            } else {
                commands.push(beside);
            }
        }
        commands.push(command("transponder", "channellist.current_tp"));
        if self.can_pip() {
            commands.push(command("pip", "pip.title"));
        }
        let is_new = |at: usize| self.lists.channel(self.channels[at]).is_some_and(|channel| channel.is_new);
        if self.listed_now().is_some_and(is_new) {
            commands.push(command("not-new", "channellist.reset_flags"));
        }
        if self.shelf.channels().iter().any(|at| is_new(*at)) {
            commands.push(command("none-new", "channellist.reset_all"));
        }
        if self.settings.get(table::CHANNELLIST_NEW_ZAP_MODE) != 0 {
            commands.push(command("along", "channellist.new_zap_mode"));
        }
        let (watch, options) = (self.text("action.watch").to_owned(), self.text("action.options").to_owned());
        self.list.set_title(title);
        self.list.set_commands(watch, options, commands);
    }

    /// The channels of the open bouquet, with this one marked if it is there.
    pub(super) fn fill_list(&mut self, channel: usize) {
        self.name_list();
        let channels = self.shelf.channels();
        let rows = channels.iter().map(|at| self.row(*at)).collect();
        let selected = channels.iter().position(|at| *at == channel).unwrap_or(0);
        self.list.set_rows(rows);
        self.list.select(selected);
        self.fill_marked();
    }

    pub(super) fn row(&self, index: usize) -> Row {
        let id = self.channels[index];
        let channel = self.lists.channel(id);
        let (event, progress) = match self.when {
            When::Now => self.on_air(id),
            _ => (self.later(id), None),
        };
        Row {
            number: channel.map_or(0, |c| c.number),
            name: channel.map_or(String::new(), |c| c.display_name().to_owned()),
            event,
            progress,
            marked: index == self.current,
            dimmed: self.is_recording() && !self.can_zap(id),
            symbols: self.channel_symbols(id),
            ..Row::default()
        }
    }

    /// The programme the list is about.
    pub(super) fn shown_entry(&self, channel: ChannelId) -> Option<Entry> {
        if !self.moment.right {
            return None;
        }
        match self.when {
            When::Now => self.programmes.now_next(channel, self.moment.now).current,
            When::Next => self.programmes.now_next(channel, self.moment.now).next,
            When::Prime => {
                let evening = evening(self.moment.now);
                self.programmes.list(channel).into_iter().find(|entry| entry.start > evening)
            }
        }
    }

    /// The next programme or the one of the evening, with its time.
    fn later(&self, channel: ChannelId) -> String {
        self.shown_entry(channel)
            .map_or(String::new(), |entry| format!("{} {}", super::live::time_of_day(entry.start), entry.title))
    }

    pub(super) fn choose_listed(&mut self, row: usize) -> Vec<Effect> {
        let Some(at) = self.listed(row).filter(|at| self.can_zap(self.channels[*at])) else { return Vec::new() };
        let mut effects = self.pop();
        self.home = self.shelf.clone();
        let kept = if self.radio { table::CHANNEL_MODE_RADIO } else { table::CHANNEL_MODE };
        self.settings.set(kept, self.home.kind.number());
        effects.extend(self.zap_to(at));
        effects
    }

    // --- the list of the bouquets ---

    /// The bouquets of a kind, or those of the providers if there are none.
    pub(super) fn show_shelf(&mut self, kind: Kind) -> Vec<Effect> {
        let before = self.shelf.clone();
        if let Some(Content::Shelves { .. }) = self.layers.last().map(|layer| &layer.content) {
            self.take_kind(kind);
            return vec![Effect::Draw];
        }
        if self.shelf.kind != kind {
            self.take_kind(kind);
            if self.shelf.is_empty() {
                self.take_kind(Kind::Providers);
            }
        }
        let screen = Box::new(ListScreen::plain(self.skin.clone(), self.profile.clone(), self.size));
        let effects = self.push(Content::Shelves { screen, before });
        self.renew_bouquets();
        effects
    }

    /// From the list or without it, the bouquets of what it shows.
    pub(super) fn show_shelves(&mut self) -> Vec<Effect> {
        if !matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Channels)) {
            self.when = When::Now;
            self.shelf = self.home.clone();
        }
        self.show_shelf(self.shelf.kind)
    }

    fn take_kind(&mut self, kind: Kind) {
        self.shelf = self.shelf_of(kind, self.current);
        self.renew_bouquets();
    }

    pub(super) fn turn_kind(&mut self, by: isize) -> Vec<Effect> {
        let at = Kind::TURN.iter().position(|kind| *kind == self.shelf.kind).unwrap_or(0) as isize;
        let count = Kind::TURN.len() as isize;
        let others = (1..count).map(|far| Kind::TURN[(at + by * far).rem_euclid(count) as usize]);
        if let Some(kind) = others.into_iter().find(|kind| !self.shelf_of(*kind, 0).is_empty()) {
            self.take_kind(kind);
        }
        vec![Effect::Draw]
    }

    /// The list of the bouquets, if it is open.
    pub(super) fn renew_bouquets(&mut self) {
        let title = self.text(self.shelf.kind.name()).to_owned();
        let (open, options) = (self.text("bouquetlist.open").to_owned(), self.text("action.options").to_owned());
        let commands = [
            ("favourites", Kind::Favourites, Some(Colour::Red)),
            ("providers", Kind::Providers, Some(Colour::Green)),
            ("satellites", Kind::Satellites, Some(Colour::Yellow)),
            ("all", Kind::All, Some(Colour::Blue)),
        ];
        let commands = commands
            .into_iter()
            .map(|(name, kind, colour)| Command { colour, ..Command::new(name, self.text(kind.name())) });
        let commands: Vec<_> = commands.collect();
        let row = |(at, group): (usize, &Group)| Row {
            number: at as u32 + 1,
            name: group.name.clone(),
            event: group.channels.len().to_string(),
            marked: group.channels.contains(&self.current),
            dimmed: group.channels.is_empty(),
            symbols: group.symbols.clone(),
            ..Row::default()
        };
        let rows: Vec<Row> = self.shelf.groups.iter().enumerate().map(row).collect();
        let (selected, clock) = (self.shelf.open, self.clock());
        for layer in &mut self.layers {
            let Content::Shelves { screen, .. } = &mut layer.content else { continue };
            screen.set_title(title.clone());
            screen.set_clock(clock.clone());
            screen.set_commands(open.clone(), options.clone(), commands.clone());
            screen.set_rows(rows.clone());
            screen.select(selected);
        }
    }

    pub(super) fn choose_shelf(&mut self, index: usize) -> Vec<Effect> {
        if self.shelf.groups.get(index).is_none_or(|group| group.channels.is_empty()) {
            return Vec::new();
        }
        self.shelf.open = index;
        if let Some(Content::Shelves { before, .. }) = self.layers.last_mut().map(|layer| &mut layer.content) {
            *before = self.shelf.clone();
        }
        let mut effects = self.pop();
        self.fill_list(self.current);
        effects.extend(match self.layers.last().map(|layer| &layer.content) {
            Some(Content::Channels) => vec![Effect::Draw],
            _ => self.push(Content::Channels),
        });
        effects
    }

    /// Back from the bouquets: the list is as it was.
    pub(super) fn put_shelf_back(&mut self, before: Shelf) {
        self.shelf = before;
        self.fill_list(self.current);
    }

    pub(super) fn shelf_command(&mut self, name: &str) -> Vec<Effect> {
        let colour = super::quick::colour(name);
        let kind = match (name, colour) {
            ("favourites", _) | (_, Some(Colour::Red)) => Kind::Favourites,
            ("providers", _) | (_, Some(Colour::Green)) => Kind::Providers,
            ("satellites", _) | (_, Some(Colour::Yellow)) => Kind::Satellites,
            ("all", _) | (_, Some(Colour::Blue)) => Kind::All,
            ("web-channels", _) => Kind::Web,
            _ => return Vec::new(),
        };
        self.show_shelf(kind)
    }

    // --- television and radio ---

    /// What stands in the place of the picture while there is only sound.
    pub fn set_radio_picture(&mut self, path: PathBuf) {
        self.radio_picture = Some(path);
    }

    /// What the pictures of light are coloured with.
    pub fn tint(&self) -> Option<nn_ui::Tint> {
        self.skin.pictures.tint()
    }

    /// Whether it is to be seen, as far as nothing covers it.
    pub(super) fn has_radio_picture(&self) -> bool {
        self.radio && self.film.is_none() && !self.is_in_standby() && self.radio_picture.is_some()
    }

    pub(super) fn draw_radio_picture(&self, canvas: &mut Canvas) {
        let Some(path) = self.backdrop() else { return };
        if let Known::There(image) = self.skin.pictures.get(path, self.size) {
            let ((w, h), (iw, ih)) = (self.size, (image.width(), image.height()));
            let (x, y) = ((w - iw) / 2, (h - ih) / 2);
            match self.glow_of(&image) {
                Some(glow) => glow.draw(canvas, x, y),
                None => canvas.blit(&image, x, y),
            }
        }
    }

    pub fn is_radio(&self) -> bool {
        self.radio
    }

    /// Whether it can be watched or heard in one of the modes.
    pub(super) fn is_known(&self, channel: ChannelId) -> bool {
        self.lists.channel(channel).is_some()
    }

    /// Its place, in the mode it belongs to.
    pub(super) fn place_of(&mut self, channel: ChannelId) -> Option<usize> {
        if !self.is_known(channel) {
            return None;
        }
        let radio = self.lists.channel(channel)?.is_radio();
        if radio != self.radio {
            self.take_mode(radio);
            // none is on in this mode yet
            self.current = usize::MAX;
        }
        self.channels.iter().position(|id| *id == channel)
    }

    fn take_mode(&mut self, radio: bool) {
        self.last_of[usize::from(self.radio)] = self.current();
        self.radio = radio;
        self.channels = channels_of(&self.lists, radio);
        let last = self.last_of[usize::from(radio)];
        self.current = last.and_then(|id| self.channels.iter().position(|other| *other == id)).unwrap_or(0);
        // these go by the places of the channels
        let of_mode = |content: &Content| {
            matches!(
                content,
                Content::Channels
                    | Content::Shelves { .. }
                    | Content::Events(_)
                    | Content::Timeline(_)
                    | Content::Info(_)
            )
        };
        for layers in [&mut self.layers, &mut self.kept] {
            layers.retain(|layer| !of_mode(&layer.content));
        }
        self.pick = None;
        self.rearranged = true;
        self.set_home(self.first_kind());
    }

    pub fn set_radio(&mut self, radio: bool) -> Vec<Effect> {
        if radio == self.radio {
            return Vec::new();
        }
        if channels_of(&self.lists, radio).is_empty() {
            return self.tell_of("channellist.nonefound");
        }
        self.take_mode(radio);
        let at = std::mem::replace(&mut self.current, usize::MAX);
        let mut effects = self.zap_to(at);
        effects.extend(self.refresh());
        effects
    }

    /// By the key of the mode; the one that is on answers with the infobar.
    pub(super) fn set_mode(&mut self, radio: bool) -> Vec<Effect> {
        let mut effects = Vec::new();
        while !self.layers.is_empty() {
            effects.extend(self.pop());
        }
        effects.extend(if radio == self.radio { self.show_info() } else { self.set_radio(radio) });
        effects
    }

    /// With the menus gone.
    pub(super) fn switch_mode(&mut self) -> Vec<Effect> {
        self.set_radio(!self.radio)
    }

    // --- the channel to start with ---

    pub(super) fn starts_with(radio: bool) -> &'static nn_config::Setting {
        if radio { table::STARTCHANNELRADIO_ID.info() } else { table::STARTCHANNELTV_ID.info() }
    }

    pub(super) fn start_channel(&self, radio: bool) -> String {
        let id = self.settings.number_of(Self::starts_with(radio)).unwrap_or(0);
        let channel = self.lists.find_moved(ChannelId(id as u64)).and_then(|id| self.lists.channel(id));
        channel.map_or(String::new(), |channel| channel.display_name().to_owned())
    }

    /// First the bouquets, then the channels of one.
    pub(super) fn pick_bouquet(&mut self, picks: Picks, bouquet: Option<usize>) -> Vec<Effect> {
        let (radio, title, now) = match picks {
            Picks::Start(radio) => {
                let title = if radio { "zapitsetup.last_radio" } else { "zapitsetup.last_tv" };
                (radio, title, self.settings.number_of(Self::starts_with(radio)).unwrap_or(0) as u64)
            }
            Picks::Timer => {
                let entry = |name, radio| {
                    (MenuItem::entry(self.text(name)), Some(Order::PickBouquet(Picks::TimerOf(radio), None)))
                };
                let entries = vec![entry("timerlist.modetv", false), entry("timerlist.moderadio", true)];
                return self.show_list("timerlist.modeselect", entries, "", usize::from(self.radio));
            }
            Picks::TimerOf(radio) => {
                let title = if bouquet.is_some() { "timerlist.channelselect" } else { "timerlist.bouquetselect" };
                (radio, title, self.current().map_or(0, |id| id.0))
            }
        };
        let bouquets = if radio { &self.lists.radio } else { &self.lists.tv };
        let holds = |bouquet: &Bouquet| bouquet.channels.iter().any(|id| id.0 == now);
        let (selected, entries) = match bouquet.and_then(|at| bouquets.get(at)) {
            None => {
                let entry =
                    |(at, b): (usize, _)| (MenuItem::entry(self.name_of(b)), Some(Order::PickBouquet(picks, Some(at))));
                (bouquets.iter().position(holds), bouquets.iter().enumerate().map(entry).collect())
            }
            Some(bouquet) => {
                let can = |c: &&Channel| matches!(picks, Picks::Start(_)) || !c.id.is_web();
                let channels: Vec<_> = self.lists.channels_of(bouquet).filter(can).collect();
                let entry = |c: &&Channel| (MenuItem::entry(c.display_name()), Some(Order::PickChannel(picks, c.id)));
                (channels.iter().position(|c| c.id.0 == now), channels.iter().map(entry).collect())
            }
        };
        self.show_list(title, entries, "channellist.nonefound", selected.unwrap_or(0))
    }

    pub(super) fn pick_channel(&mut self, picks: Picks, channel: ChannelId) -> Vec<Effect> {
        let mut effects = self.pop();
        effects.extend(self.pop());
        match picks {
            Picks::Start(radio) => effects.extend(self.set_number(Self::starts_with(radio), channel.0 as i64)),
            // television or radio was the first question
            Picks::Timer | Picks::TimerOf(_) => {
                effects.extend(self.pop());
                self.set_timer_channel(channel);
            }
        }
        effects
    }
}

/// Eight o'clock, of the next day from half past eight on.
fn evening(now: i64) -> i64 {
    let time = nn_hal::local_time(now);
    let minutes = i64::from(time.hour) * 60 + i64::from(time.minute);
    let today = now - now.rem_euclid(60) + (20 * 60 - minutes) * 60;
    if minutes >= 20 * 60 + 30 { today + 24 * 3600 } else { today }
}

#[cfg(test)]
mod tests {
    use super::evening;

    #[test]
    fn the_evening_goes_on_until_half_past_eight() {
        let time = |at| {
            let time = nn_hal::local_time(at);
            (time.hour, time.minute)
        };
        for hour in 0..24 {
            let now = 1_766_000_000 + hour * 3600;
            let then = evening(now);
            assert_eq!(time(then), (20, 0));
            assert!(then - now > -30 * 60 && then - now <= 24 * 3600, "{}", then - now);
        }
    }
}
