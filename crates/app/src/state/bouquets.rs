//! The bouquet editor: the bouquets, the channels of one, and all channels to add some. Nothing is written before the
//! viewer leaves it and wants the changes kept.

use super::quick::Order;
use super::scan::{describe, frequency};
use super::{Content, Effect, Keeps, State, choice};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_dvb::edit::Bouquets;
use nn_script::Button;
use nn_ui::{Action, Colour, Command, InputScreen, ListScreen, Row};
use std::collections::HashMap;

/// Whether a bouquet has channels, and which.
const TV: &str = "marker_tv";
const RADIO: &str = "marker_radio";
const HIDDEN: &str = "marker_hidden";
const SCRAMBLED: &str = "marker_scrambled";
const STREAM: &str = "marker_streaming";
const HAS: &str = "btn_checked";
const HELD: &str = "btn_yellow";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Bouquets,
    /// Those of one bouquet.
    Channels,
    All,
}

/// What the text in the input is the name of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    New,
    Bouquet(usize),
    Channel(ChannelId),
}

/// What is asked before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    Bouquet(usize),
    Channel(ChannelId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sorting {
    Name,
    Frequency,
    Satellite,
    Number,
}

impl Sorting {
    fn next(self) -> Self {
        match self {
            Self::Name => Self::Frequency,
            Self::Frequency => Self::Satellite,
            Self::Satellite => Self::Number,
            Self::Number => Self::Name,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Name => "channellist.foot_sort_alpha",
            Self::Frequency => "channellist.foot_sort_freq",
            Self::Satellite => "channellist.foot_sort_sat",
            Self::Number => "channellist.foot_sort_chnum",
        }
    }
}

pub(crate) struct Editor {
    bouquets: Bouquets,
    changed: bool,
    /// The bouquet whose channels are shown, and which of them.
    open: usize,
    radio: bool,
    /// Where the entry was that is being moved.
    moved_from: Option<usize>,
    sorting: Sorting,
    /// All channels, in that order.
    all: Vec<ChannelId>,
    /// The names given here; None is that of the sender.
    names: HashMap<ChannelId, Option<String>>,
}

impl Editor {
    /// Those of the user are the first.
    fn own(&self) -> usize {
        self.bouquets.iter().take_while(|bouquet| bouquet.user).count()
    }

    fn is_own(&self, bouquet: usize) -> bool {
        self.bouquets.iter().nth(bouquet).is_some_and(|bouquet| bouquet.user)
    }
}

impl State {
    pub(super) fn show_editor(&mut self) -> Vec<Effect> {
        let Some(config) = &self.config else { return Vec::new() };
        let bouquets = match Bouquets::load(&config.join("zapit")) {
            Ok(bouquets) => bouquets,
            Err(e) => return self.tell(&e.to_string()),
        };
        self.editor = Some(Box::new(Editor {
            bouquets,
            changed: false,
            open: 0,
            radio: false,
            moved_from: None,
            sorting: Sorting::Name,
            all: Vec::new(),
            names: HashMap::new(),
        }));
        self.open_level(Level::Bouquets)
    }

    pub(super) fn mark_bouquet(&mut self, name: &str) -> Vec<Effect> {
        let at = self.editor.as_ref().and_then(|editor| editor.bouquets.iter().position(|b| b.name == name));
        at.into_iter().for_each(|at| self.select_edited(at));
        vec![Effect::Draw]
    }

    pub fn is_editing(&self) -> bool {
        self.layers.iter().any(|layer| matches!(layer.content, Content::Edit { .. }))
    }

    fn open_level(&mut self, level: Level) -> Vec<Effect> {
        let screen = ListScreen::plain(self.skin.clone(), self.profile.clone(), self.size);
        let effects = self.push(Content::Edit { level, screen: Box::new(screen) });
        self.renew_editor();
        effects
    }

    // --- what is shown ---

    /// The lists say what is true now.
    pub(super) fn renew_editor(&mut self) {
        let clock = self.clock();
        for at in 0..self.layers.len() {
            let Content::Edit { level, .. } = self.layers[at].content else { continue };
            let (title, rows, commands) = (self.edit_title(level), self.edit_rows(level), self.edit_commands(level));
            let confirm = self.text(match level {
                Level::Bouquets => "channellist.edit",
                Level::Channels => "action.watch",
                Level::All => "bouqueteditor.switch",
            });
            let (confirm, options) = (confirm.to_owned(), self.text("action.options").to_owned());
            let Content::Edit { screen, .. } = &mut self.layers[at].content else { continue };
            screen.set_title(title);
            screen.set_clock(clock.clone());
            screen.set_commands(confirm, options, commands);
            if rows.len() == screen.rows().len() {
                rows.into_iter().enumerate().for_each(|(index, row)| screen.set_row(index, row));
            } else {
                screen.set_rows(rows);
            }
        }
    }

    fn edit_title(&self, level: Level) -> String {
        let Some(editor) = self.editor.as_ref().filter(|_| level != Level::Bouquets) else {
            return self.text("bouqueteditor.name").to_owned();
        };
        let mode = if editor.radio { "Radio" } else { "TV" };
        format!("{} - {mode}", self.bouquet_name(editor, editor.open))
    }

    fn edit_commands(&self, level: Level) -> Vec<Command> {
        let command = |name: &str, key: &str| Command::new(name, self.text(key));
        if level == Level::All {
            let sorting = self.editor.as_ref().map_or(Sorting::Name, |editor| editor.sorting);
            return vec![command("sort", sorting.text()).on(Colour::Red)];
        }
        let mut commands = vec![
            command("delete", "bouqueteditor.delete").on(Colour::Red),
            command("add", "bouqueteditor.add").on(Colour::Green),
            command("move", "bouqueteditor.move").on(Colour::Yellow),
            command("rename", "bouqueteditor.rename").on(Colour::Blue),
            match level {
                Level::Bouquets => command("hide", "bouqueteditor.hide"),
                _ => command("mode", "bouqueteditor.switchmode"),
            },
        ];
        if level == Level::Bouquets && self.settings.get(table::EPG_SCAN) == super::guide_scan::MARKED {
            commands.push(command("scan", "miscsettings.epg_scan"));
        }
        commands
    }

    fn bouquet_name(&self, editor: &Editor, at: usize) -> String {
        match editor.bouquets.iter().nth(at) {
            Some(bouquet) if bouquet.favourites => self.text("favorites.bouquetname").to_owned(),
            Some(bouquet) => bouquet.name.to_owned(),
            None => String::new(),
        }
    }

    fn channel_name<'a>(&'a self, editor: &'a Editor, id: ChannelId) -> &'a str {
        let Some(channel) = self.lists.channel(id) else { return "" };
        match editor.names.get(&id) {
            Some(name) => name.as_deref().unwrap_or(&channel.name),
            None => channel.display_name(),
        }
    }

    fn edit_rows(&self, level: Level) -> Vec<Row> {
        let Some(editor) = &self.editor else { return Vec::new() };
        let held = editor.moved_from.and(self.edited()).filter(|(held, _)| *held == level).map(|(_, at)| at);
        if level == Level::Bouquets {
            let scans = self.settings.get(table::EPG_SCAN) == super::guide_scan::MARKED;
            let row = |(at, bouquet): (usize, nn_dvb::edit::Info)| {
                let has = |radio| !editor.bouquets.channels(at, &self.lists, radio).is_empty();
                let (tv, radio) = (has(false), has(true));
                let symbols = [(tv, TV), (radio, RADIO), (bouquet.hidden, HIDDEN)];
                Row {
                    number: at as u32 + 1,
                    name: self.bouquet_name(editor, at),
                    dimmed: !tv && !radio,
                    lead: (held == Some(at)).then_some(HELD),
                    event: if scans && bouquet.scanned { "EPG".into() } else { String::new() },
                    symbols: symbols.into_iter().filter(|(on, _)| *on).map(|(_, icon)| icon).collect(),
                    ..Row::default()
                }
            };
            return editor.bouquets.iter().enumerate().map(row).collect();
        }
        let own = editor.bouquets.channels(editor.open, &self.lists, editor.radio);
        let is_all = level == Level::All;
        let row = |(at, id): (usize, &ChannelId)| {
            let channel = self.lists.channel(*id)?;
            let place = match (channel.transponder.and_then(|id| self.lists.transponders.get(&id)), &channel.url) {
                (Some(transponder), _) => {
                    let source = self.lists.sources.get(&channel.position).map_or("", String::as_str);
                    format!("{source}, {}", describe(&transponder.tuning))
                }
                (_, Some(_)) => "Web".into(),
                _ => String::new(),
            };
            let lead = if is_all { own.contains(id).then_some(HAS) } else { (held == Some(at)).then_some(HELD) };
            let symbols = [(channel.scrambled, SCRAMBLED), (channel.url.is_some(), STREAM)];
            Some(Row {
                number: channel.number,
                name: self.channel_name(editor, *id).to_owned(),
                event: place,
                marked: self.current() == Some(*id),
                dimmed: !channel.present,
                lead,
                symbols: symbols.into_iter().filter(|(on, _)| *on).map(|(_, icon)| icon).collect(),
                ..Row::default()
            })
        };
        (if is_all { &editor.all } else { &own }).iter().enumerate().filter_map(row).collect()
    }

    // --- keys ---

    /// The list on top, and the place of the entry selected there.
    fn edited(&self) -> Option<(Level, usize)> {
        match &self.layers.last()?.content {
            Content::Edit { level, screen } => Some((*level, screen.selected())),
            _ => None,
        }
    }

    fn select_edited(&mut self, at: usize) {
        if let Some(Content::Edit { screen, .. }) = self.layers.last_mut().map(|layer| &mut layer.content) {
            screen.select(at);
        }
    }

    /// The channel at this place of the list on top.
    fn edited_channel(&self, level: Level, at: usize) -> Option<ChannelId> {
        let editor = self.editor.as_ref()?;
        match level {
            Level::Bouquets => None,
            Level::Channels => editor.bouquets.channels(editor.open, &self.lists, editor.radio).get(at).copied(),
            Level::All => editor.all.get(at).copied(),
        }
    }

    pub(super) fn choose_edited(&mut self, at: usize) -> Vec<Effect> {
        let Some((level, _)) = self.edited() else { return Vec::new() };
        let channel = self.edited_channel(level, at);
        let (Some(editor), lists) = (&mut self.editor, &self.lists) else { return Vec::new() };
        match (level, channel) {
            (Level::Bouquets, _) => {
                editor.open = at;
                let has = |radio| !editor.bouquets.channels(at, lists, radio).is_empty();
                editor.radio = !has(false) && has(true);
                self.open_level(Level::Channels)
            }
            (Level::Channels, Some(id)) => {
                let mut effects = self.zap_to_channel(id);
                self.renew_editor();
                effects.push(Effect::Draw);
                effects
            }
            (Level::All, Some(id)) => {
                let changed = editor.bouquets.remove_channel(editor.open, id, lists)
                    || editor.bouquets.add_channel(editor.open, id, lists);
                editor.changed |= changed;
                let last = editor.all.len() - 1;
                self.select_edited((at + 1).min(last));
                self.show_change()
            }
            (_, None) => Vec::new(),
        }
    }

    fn show_change(&mut self) -> Vec<Effect> {
        self.renew_editor();
        vec![Effect::Draw]
    }

    pub(super) fn edit_command(&mut self, name: &str) -> Vec<Effect> {
        let Some((level, at)) = self.edited() else { return Vec::new() };
        let channel = self.edited_channel(level, at);
        let Some(editor) = &mut self.editor else { return Vec::new() };
        let count = editor.bouquets.len();
        match (level, name) {
            (Level::Bouquets, "add") => self.ask_name(Named::New),
            (Level::Bouquets, _) if at >= count => Vec::new(),
            (Level::Bouquets, "delete") => {
                let text = format!("{}\n{}", self.edit_row_name(at), self.text("bouquets.delete"));
                self.ask(&text, false, Order::Remove(Removal::Bouquet(at)))
            }
            (Level::Bouquets, "rename") => {
                // it is known by its name
                if editor.bouquets.iter().nth(at).is_some_and(|bouquet| bouquet.favourites) {
                    return self.tell_of("bouquets.favourites_stay");
                }
                self.ask_name(Named::Bouquet(at))
            }
            (Level::Bouquets, "scan") => {
                let scanned = editor.bouquets.iter().nth(at).is_some_and(|bouquet| bouquet.scanned);
                editor.changed |= editor.bouquets.scan(at, !scanned);
                self.show_change()
            }
            (Level::Bouquets, "hide") => {
                let hidden = editor.bouquets.iter().nth(at).is_some_and(|bouquet| bouquet.hidden);
                editor.changed |= editor.bouquets.hide(at, !hidden);
                self.show_change()
            }
            (Level::Bouquets, "move") => {
                let own = editor.is_own(at);
                self.pick_up(own, at)
            }
            (Level::Channels, "add") => {
                self.sort_all();
                self.open_level(Level::All)
            }
            (Level::Channels, "mode") => {
                editor.radio = !editor.radio;
                self.select_edited(0);
                self.show_change()
            }
            (Level::All, "sort") => {
                editor.sorting = editor.sorting.next();
                self.sort_all();
                self.select_edited(0);
                self.show_change()
            }
            (Level::Channels, _) => {
                let Some(id) = channel else { return Vec::new() };
                match name {
                    "delete" => {
                        let question = self.text("bouqueteditor.delete_question");
                        let text = format!("{}\n{question}", self.edit_row_name(at));
                        self.ask(&text, false, Order::Remove(Removal::Channel(id)))
                    }
                    "rename" => self.ask_name(Named::Channel(id)),
                    "move" => {
                        let own = editor.is_own(editor.open);
                        self.pick_up(own, at)
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn edit_row_name(&self, at: usize) -> String {
        let Some(Content::Edit { screen, .. }) = self.layers.last().map(|layer| &layer.content) else {
            return String::new();
        };
        screen.rows().get(at).map(|row| row.name.clone()).unwrap_or_default()
    }

    fn sort_all(&mut self) {
        let Some(mut editor) = self.editor.take() else { return };
        let wanted = |channel: &&nn_dvb::lists::Channel| channel.is_radio() == editor.radio && channel.present;
        let mut all: Vec<_> = self.lists.channels.values().filter(wanted).collect();
        all.sort_by_cached_key(|channel| self.channel_name(&editor, channel.id).to_lowercase());
        let at = |channel: &nn_dvb::lists::Channel| {
            let transponder = channel.transponder.and_then(|id| self.lists.transponders.get(&id));
            transponder.map_or(0, |transponder| frequency(&transponder.tuning))
        };
        match editor.sorting {
            Sorting::Name => {}
            Sorting::Frequency => all.sort_by_key(|channel| at(channel)),
            Sorting::Satellite => all.sort_by_key(|channel| channel.position),
            Sorting::Number => all.sort_by_key(|channel| channel.number),
        }
        editor.all = all.into_iter().map(|channel| channel.id).collect();
        self.editor = Some(editor);
    }

    /// Left and Right among the channels: the bouquet beside this one, around the ends.
    pub(super) fn turn_bouquet(&mut self, by: isize) -> Vec<Effect> {
        let Some((Level::Channels, _)) = self.edited() else { return Vec::new() };
        let Some(editor) = &mut self.editor else { return Vec::new() };
        editor.open = (editor.open as isize + by).rem_euclid(editor.bouquets.len().max(1) as isize) as usize;
        self.select_edited(0);
        self.show_change()
    }

    // --- moving ---

    /// Bouquets of providers and what is in them are always shown by name.
    fn pick_up(&mut self, own: bool, at: usize) -> Vec<Effect> {
        if !own {
            return self.tell_of("bouquets.only_own");
        }
        if let Some(editor) = &mut self.editor {
            editor.moved_from = Some(at);
        }
        self.show_change()
    }

    /// Keys while an entry is moved; None if none is.
    pub(super) fn act_on_move(&mut self, action: &Action) -> Option<Vec<Effect>> {
        let from = self.editor.as_ref()?.moved_from?;
        let (level, at) = self.edited()?;
        match action {
            Action::Up | Action::Down | Action::PageUp | Action::PageDown => {
                let editor = self.editor.as_ref()?;
                let count = match level {
                    Level::Bouquets => editor.own(),
                    _ => editor.bouquets.channels(editor.open, &self.lists, editor.radio).len(),
                };
                if let Some(Content::Edit { screen, .. }) = self.layers.last_mut().map(|layer| &mut layer.content) {
                    nn_ui::Screen::on_action(&mut **screen, action.clone());
                }
                let to = self.edited()?.1.min(count.saturating_sub(1));
                self.shift_edited(level, at, to);
            }
            Action::Confirm => self.put_down(from != at),
            Action::Command(name) if name == Colour::Yellow.name() || name == "move" => self.put_down(from != at),
            Action::Back | Action::Digit(_) => {
                self.shift_edited(level, at, from);
                self.put_down(false);
            }
            Action::VolumeUp | Action::VolumeDown | Action::Mute => return Some(self.act_on_sound(action.clone())),
            _ => return Some(Vec::new()),
        }
        Some(self.show_change())
    }

    fn put_down(&mut self, changed: bool) {
        if let Some(editor) = &mut self.editor {
            editor.moved_from = None;
            editor.changed |= changed;
        }
    }

    fn shift_edited(&mut self, level: Level, from: usize, to: usize) {
        let Some(editor) = &mut self.editor else { return };
        match level {
            Level::Bouquets => editor.bouquets.shift(from, to),
            _ => editor.bouquets.shift_channel(editor.open, from, to, &self.lists, editor.radio),
        };
        self.select_edited(to);
    }

    pub fn bouquets_not_saved(&mut self) -> Vec<Effect> {
        self.tell_of("bouquets.not_saved")
    }

    // --- names, removing, leaving ---

    fn ask_name(&mut self, named: Named) -> Vec<Effect> {
        let Some(editor) = &self.editor else { return Vec::new() };
        let (title, text) = match named {
            Named::New => ("bouqueteditor.bouquetname", String::new()),
            Named::Bouquet(at) => ("bouqueteditor.newbouquetname", self.bouquet_name(editor, at)),
            Named::Channel(id) => {
                // that name is kept in the bouquets of the user
                let holds = |at| {
                    let of = |radio| editor.bouquets.channels(at, &self.lists, radio).contains(&id);
                    of(false) || of(true)
                };
                if !(0..editor.bouquets.len()).any(|at| editor.is_own(at) && holds(at)) {
                    return self.tell_of("bouquets.only_own");
                }
                ("bouqueteditor.newbouquetname", self.channel_name(editor, id).to_owned())
            }
        };
        let (skin, profile, title) = (self.skin.clone(), self.profile.clone(), self.text(title).to_owned());
        let screen = InputScreen::new(skin, profile, self.size, title, text, self.texts.language());
        self.push(Content::Named { screen, named })
    }

    pub(super) fn take_name(&mut self, named: Named, text: &str) -> Vec<Effect> {
        let mut effects = self.pop();
        let text = text.trim();
        let Some(editor) = &mut self.editor else { return effects };
        let mut selected = None;
        match named {
            // a second one of that name could not be told from the first
            Named::New | Named::Bouquet(_) if text.is_empty() => {}
            Named::New | Named::Bouquet(_) if editor.bouquets.find(text).is_some() => {
                let is_same = matches!(named, Named::Bouquet(at) if editor.bouquets.find(text) == Some(at));
                if !is_same {
                    effects.extend(self.tell_of("bouquets.exists"));
                }
                return effects;
            }
            Named::New => {
                selected = Some(editor.bouquets.create(text));
                editor.changed = true;
            }
            Named::Bouquet(at) => {
                let own = editor.own();
                if editor.bouquets.rename(at, text) {
                    editor.changed = true;
                    // now it is one of the user, and these come first
                    if at > own {
                        editor.bouquets.shift(at, own);
                    }
                    selected = Some(at.min(own));
                }
            }
            Named::Channel(id) => {
                let sent = self.lists.channel(id).map_or("", |channel| channel.name.as_str());
                let name = Some(text).filter(|text| !text.is_empty() && *text != sent);
                if editor.bouquets.rename_channel(id, name, &self.lists) {
                    editor.names.insert(id, name.map(str::to_owned));
                    editor.changed = true;
                }
            }
        }
        self.renew_editor();
        if let Some(at) = selected {
            self.select_edited(at);
        }
        effects
    }

    pub(super) fn remove_edited(&mut self, removal: Removal) -> Vec<Effect> {
        let Some(editor) = &mut self.editor else { return Vec::new() };
        editor.changed |= match removal {
            Removal::Bouquet(at) => editor.bouquets.remove(at),
            Removal::Channel(id) => editor.bouquets.remove_channel(editor.open, id, &self.lists),
        };
        self.show_change()
    }

    /// Back in the editor: whether to keep the changes.
    pub(super) fn leave_editor(&mut self) -> Vec<Effect> {
        let changed = self.editor.as_ref().is_some_and(|editor| editor.changed);
        if !matches!(self.edited(), Some((Level::Bouquets, _))) || !changed {
            return self.pop();
        }
        self.ask_to_keep("bouqueteditor.savechanges?", Keeps::Bouquets)
    }

    /// Yes, no, or going on.
    pub(super) fn ask_to_keep(&mut self, text: &str, what: Keeps) -> Vec<Effect> {
        let choices = [Button::Yes, Button::No, Button::Cancel].map(|button| {
            let choice = choice(&self.texts, button);
            // Back is for going on
            if button == Button::No { nn_ui::Answer { leaves: false, ..choice } } else { choice }
        });
        let screen = self.dialog(self.text("messagebox.info"), self.text(text), choices.to_vec(), 0);
        self.push(Content::Keep(what, screen))
    }

    pub(super) fn end_editor(&mut self, keep: bool) -> Vec<Effect> {
        let mut effects = self.pop();
        if let Some(editor) = self.editor.take().filter(|_| keep) {
            effects.push(Effect::SaveBouquets(Box::new(editor.bouquets)));
        }
        effects
    }
}
