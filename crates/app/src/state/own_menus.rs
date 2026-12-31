//! The menus of the coloured keys, which the viewer puts together.

use super::ad_zap::AdOrder;
use super::media::MediaOrder;
use super::pages;
use super::quick::{Order, plugin_entry};
use super::setup::{Does, Form, Line, Words};
use super::*;
use nn_script::Kind;
use nn_ui::{MenuItem, Shortcut};

pub(super) const COLOURS: [Colour; 4] = [Colour::Red, Colour::Green, Colour::Yellow, Colour::Blue];

/// As long as the file says nothing. The numbers are those of the old program.
const ITEMS: [&str; 4] = ["2,4,13", "6", "8,39,10", "12,11,20,21,19,15,35"];
const TITLES: [&str; 4] =
    ["usermenu.title_red", "usermenu.title_green", "usermenu.title_yellow", "usermenu.title_blue"];
const NAMES: [&str; 4] =
    ["usermenu.button_red", "usermenu.button_green", "usermenu.button_yellow", "usermenu.button_blue"];
/// Those the viewer may put on other keys, behind the four.
pub(super) const OWN: usize = 4;
const OWN_TITLES: [&str; OWN] = ["ownmenu.title_1", "ownmenu.title_2", "ownmenu.title_3", "ownmenu.title_4"];

const PLUGINS: &str = "15";
const LINE: &str = "1";

/// What can be in them but plugins: the number in the file, and the name.
const FUNCTIONS: [(&str, &str); 31] = [
    (LINE, "usermenu.item_bar"),
    ("2", "eventlist.name"),
    ("3", "EPGMenu.epgplus"),
    ("4", "EPGMenu.eventinfo"),
    ("6", "AUDIOSelectMenue.head"),
    ("8", "recordingmenu.multimenu.rec_akt"),
    ("9", "moviebrowser.head"),
    ("10", "timerlist.name"),
    ("11", "usermenu.item_vtxt"),
    ("12", "favorites.menueadd"),
    ("13", "EPGMenu.streaminfo"),
    ("14", "rclock.title"),
    (PLUGINS, "usermenu.item_plugin_types"),
    ("16", "servicemenu.imageinfo"),
    ("17", "extra.dboxinfo"),
    ("19", "clock_switch_on"),
    ("20", "mainmenu.games"),
    ("21", "mainmenu.scripts"),
    ("27", "mainmenu.tools"),
    ("28", "mainmenu.lua"),
    ("33", "mainsettings.network"),
    ("34", "servicemenu.update"),
    ("35", "webtv.head"),
    ("39", "recordingmenu.multimenu.timeshift"),
    ("26", "movieplayer.fileplayback_video"),
    ("30", "hdd_settings"),
    ("31", "audioplayer.name"),
    ("32", "inetradio.name"),
    ("36", "usermenu.item_adzap"),
    ("40", "lcd4l_support"),
    ("41", "pip.title"),
];

/// What only the old program can do. A file from there may name them.
const ELSEWHERE: [(&str, &str); 5] = [
    ("5", "usermenu.item_epg_misc"),
    ("7", "nvodselector.head"),
    ("18", "ci.settings"),
    ("37", "testmenu"),
    ("38", "movieplayer.fileplayback_audio"),
];

/// Something about the menu of a key, by its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyOrder {
    /// The menu may be opened, or not.
    Turn,
    /// One of its entries.
    Entry(usize),
    /// Choosing one, instead of another or behind all.
    Choose(Option<usize>),
    Put(Option<usize>, String),
    Remove(usize),
}

fn place(colour: Colour) -> usize {
    COLOURS.iter().position(|other| *other == colour).unwrap_or(0)
}

impl State {
    fn key_name(at: usize, what: &str) -> String {
        match COLOURS.get(at) {
            Some(colour) => format!("usermenu_tv_{}{what}", colour.name()),
            None => format!("usermenu_own{}{what}", at - COLOURS.len() + 1),
        }
    }

    fn key_items(&self, at: usize) -> Vec<String> {
        let own = self.settings.file().get(&Self::key_name(at, ""));
        let mut first = ITEMS.get(at).copied().unwrap_or_default().to_owned();
        // where yellow is for the small picture, its menu goes to blue
        if COLOURS.get(at) == Some(&Colour::Blue) && self.can_pip() {
            first = format!("{first},{}", ITEMS[place(Colour::Yellow)]);
        }
        let items = own.unwrap_or(&first).split(',').map(str::trim);
        items.filter(|item| !item.is_empty() && *item != "0").map(str::to_owned).collect()
    }

    pub(super) fn key_title(&self, at: usize) -> String {
        let own = self.settings.file().get(&Self::key_name(at, "_text")).filter(|text| !text.is_empty());
        own.map_or_else(|| self.text(Self::first_title(at)).to_owned(), str::to_owned)
    }

    fn first_title(at: usize) -> &'static str {
        TITLES.iter().chain(&OWN_TITLES).nth(at).copied().unwrap_or_default()
    }

    fn key_is_on(&self, at: usize) -> bool {
        COLOURS.get(at).is_none_or(|colour| self.settings.file().get(&Self::switch(*colour)) != Some("0"))
    }

    fn switch(colour: Colour) -> String {
        format!("personalize_{}button", colour.name())
    }

    /// How an item is called on the page of settings. One of a plugin that is gone keeps its name.
    fn function_name(&self, id: &str) -> String {
        if let Some((_, name)) = FUNCTIONS.iter().chain(&ELSEWHERE).find(|(number, _)| *number == id) {
            return self.text(name).to_owned();
        }
        let plugin = self.plugins.iter().find(|plugin| plugin.stem == id);
        plugin.map_or_else(|| id.to_owned(), |plugin| plugin.about.name.clone())
    }

    pub(super) fn plugins_of_kind(&self, kinds: &[Kind]) -> Vec<(MenuItem, Option<Order>)> {
        let listed = self.plugins.iter().filter(|p| !p.about.hide && p.is_listed() && kinds.contains(&p.about.kind));
        listed.map(plugin_entry).collect()
    }

    /// What an item is now. Nothing for one that makes no sense, or that this program does not have.
    fn function(&self, id: &str) -> Vec<(MenuItem, Option<Order>)> {
        let clock = self.settings.get(table::MODE_CLOCK);
        let order = match id {
            "2" => Order::Events,
            "3" => Order::Timeline,
            "4" => Order::About,
            "6" => Order::Sounds,
            "8" => Order::Record(false),
            "9" => Order::Films,
            "10" => Order::Timers,
            "14" => Order::Lock(false),
            "11" if self.has_teletext() => Order::Teletext,
            "12" => Order::Favourite,
            "13" => Order::Tell(about::Kind::Channel),
            "16" => Order::Tell(about::Kind::Image),
            "17" => Order::Tell(about::Kind::Box),
            "19" => Order::Set(table::MODE_CLOCK.info(), (!clock).into()),
            "20" if self.plugins.iter().any(|plugin| plugin.about.kind == Kind::Game) => Order::Games,
            "21" | "27" | "28" => {
                let (kind, name) = match id {
                    "21" => (Kind::Script, "mainmenu.scripts"),
                    "27" => (Kind::Tool, "mainmenu.tools"),
                    _ => (Kind::Lua, "mainmenu.lua"),
                };
                let is_there = !self.plugins_of_kind(&[kind]).is_empty();
                let entry = (MenuItem::entry(self.text(name)), Some(Order::PluginsOf(kind)));
                return is_there.then_some(entry).into_iter().collect();
            }
            "33" => Order::Show(&pages::NETWORK),
            "34" => Order::Show(&pages::UPDATE_SETTINGS),
            "35" if self.current().is_some_and(|id| self.is_web(id)) => Order::Show(&pages::WEB_TV),
            "39" => Order::Hold,
            "26" => Order::Media(MediaOrder::Files(crate::media::Kind::Film)),
            "30" => Order::Open(Form::Drives),
            "31" => Order::Media(MediaOrder::Music),
            "32" => Order::Media(MediaOrder::Radio),
            "36" => Order::Ads(if self.ads.is_some() { AdOrder::End } else { AdOrder::Open }),
            "41" if self.pip_fits() => Order::Pip(super::pip::PipOrder::Turn),
            "40" if self.has_displays() => Order::Open(Form::Displays),
            PLUGINS => {
                let on = |key: &str, default| self.settings.file().get(key).map_or(default, |text| text != "0");
                let kinds = [
                    ("personalize_usermenu_plugin_type_games", false, Kind::Game),
                    ("personalize_usermenu_plugin_type_tools", true, Kind::Tool),
                    ("personalize_usermenu_plugin_type_scripts", false, Kind::Script),
                    ("personalize_usermenu_plugin_type_lua", true, Kind::Lua),
                ];
                let kinds: Vec<_> = kinds.into_iter().filter(|(key, on_, _)| on(key, *on_)).map(|k| k.2).collect();
                return self.plugins_of_kind(&kinds);
            }
            _ => return self.plugins.iter().filter(|p| p.stem == id && !p.about.hide).map(plugin_entry).collect(),
        };
        let name = match id {
            "19" if clock => self.text("clock_switch_off").to_owned(),
            _ => self.function_name(id),
        };
        vec![(MenuItem::entry(name), Some(order))]
    }

    fn key_entries(&self, at: usize) -> Vec<(MenuItem, Option<Order>)> {
        let mut entries: Vec<(MenuItem, Option<Order>)> = Vec::new();
        for id in self.key_items(at) {
            if id != LINE {
                entries.extend(self.function(&id));
            } else if entries.last().is_some_and(|(item, _)| *item != MenuItem::separator()) {
                entries.push((MenuItem::separator(), None));
            }
        }
        entries
    }

    /// The menu of a coloured key, or `menu-1` and so on, while nothing is on the screen. The only entry is done at once.
    pub(super) fn open_key_menu(&mut self, name: &str) -> Vec<Effect> {
        let own = name.strip_prefix("menu-").and_then(|number| number.parse::<usize>().ok());
        let own = own.filter(|number| (1..=OWN).contains(number)).map(|number| COLOURS.len() + number - 1);
        let Some(at) = super::quick::colour(name).map(place).or(own) else { return Vec::new() };
        if !self.key_is_on(at) {
            return Vec::new();
        }
        let mut entries = self.key_entries(at);
        let mut orders = entries.iter().filter_map(|(_, order)| order.clone());
        if let (Some(order), None) = (orders.next(), orders.next()) {
            return self.obey_alone(order);
        }
        if entries.is_empty() {
            return Vec::new();
        }
        let numbered = entries.iter_mut().filter(|(_, order)| order.is_some()).take(9);
        for (at, (item, _)) in numbered.enumerate() {
            item.key.get_or_insert(Shortcut::Digit(at as u8 + 1));
        }
        self.show_choice(&self.key_title(at), entries, 0)
    }

    /// Without the menu it would be in.
    fn obey_alone(&mut self, order: Order) -> Vec<Effect> {
        match order {
            Order::Set(setting, number) => self.set_number(setting, number),
            order => self.obey(order, 0),
        }
    }

    /// What the key does, for the infobar.
    pub(super) fn key_label(&self, colour: Colour) -> Option<String> {
        let at = place(colour);
        if colour == Colour::Red && self.red_starts_app() {
            return Some(self.text("infoviewer.hbbtv").to_owned());
        }
        if colour == Colour::Yellow && self.yellow_is_pip() {
            return Some(self.text("pip.title").to_owned());
        }
        if !self.key_is_on(at) {
            return None;
        }
        let entries = self.key_entries(at);
        let mut names = entries.into_iter().filter(|(_, order)| order.is_some()).map(|(item, _)| item.name);
        let first = names.next()?;
        let is_alone = names.next().is_none() && !self.settings.get(table::INFOBAR_BUTTONS_USERTITLE);
        Some(if is_alone { first } else { self.key_title(at) })
    }

    // --- putting them together ---

    /// The page with all of them, or that of one.
    pub(super) fn key_lines(&self, at: Option<usize>) -> Vec<Line> {
        let Some(at) = at else {
            let line = |at: usize| {
                let item = MenuItem {
                    key: Some(Shortcut::Colour(COLOURS[at])),
                    value: self.key_title(at),
                    ..self.named(NAMES[at], "keymenu.hint")
                };
                (item, Does::Open(Form::Keys(Some(at))))
            };
            let own = |at: usize| {
                let item = MenuItem { value: self.key_title(at), ..self.named(Self::first_title(at), "ownmenu.hint") };
                (item, Does::Open(Form::Keys(Some(at))))
            };
            let mut lines: Vec<Line> = (0..COLOURS.len()).map(line).collect();
            lines.push((
                MenuItem { name: self.text("ownmenu.others").to_owned(), ..MenuItem::separator() },
                Does::Nothing,
            ));
            lines.extend((COLOURS.len()..COLOURS.len() + OWN).map(own));
            return lines;
        };
        let entry = |key: &str, hint: &str, value: String| MenuItem { value, ..self.named(key, hint) };
        let is_on = self.text(if self.key_is_on(at) { "options.on" } else { "options.off" }).to_owned();
        let mut lines = vec![
            (entry("keymenu.on", "keymenu.on_hint", is_on), Does::Do(Order::Key(at, KeyOrder::Turn))),
            (entry("usermenu.name", "keymenu.name_hint", self.key_title(at)), Does::Write(Words::KeyTitle(at))),
            (MenuItem::separator(), Does::Nothing),
        ];
        if at >= COLOURS.len() {
            // it has no key of its own to switch off
            lines.remove(0);
        }
        for (place, id) in self.key_items(at).iter().enumerate() {
            let is_known = FUNCTIONS.iter().any(|(number, _)| number == id)
                || self.plugins.iter().any(|plugin| plugin.stem == *id);
            let value = if is_known { "" } else { self.text("streaminfo.not_available") };
            let item = MenuItem { value: value.to_owned(), ..MenuItem::entry(self.function_name(id)) };
            lines.push((item, Does::Do(Order::Key(at, KeyOrder::Entry(place)))));
        }
        let add =
            MenuItem { key: Some(Shortcut::Colour(Colour::Green)), ..self.named("keymenu.add", "keymenu.add_hint") };
        lines.push((MenuItem::separator(), Does::Nothing));
        lines.push((add, Does::Do(Order::Key(at, KeyOrder::Choose(None)))));
        lines
    }

    pub(super) fn key_order(&mut self, at: usize, order: KeyOrder) -> Vec<Effect> {
        match order {
            KeyOrder::Turn => {
                let on = if self.key_is_on(at) { "0" } else { "1" };
                let Some(colour) = COLOURS.get(at) else { return Vec::new() };
                self.settings.set_raw(&Self::switch(*colour), on);
                self.key_changed()
            }
            KeyOrder::Entry(item) => {
                let Some(id) = self.key_items(at).into_iter().nth(item) else { return Vec::new() };
                let entry = |key, order| (MenuItem::entry(self.text(key)), Some(Order::Key(at, order)));
                let entries = vec![
                    entry("sources.change", KeyOrder::Choose(Some(item))),
                    entry("sources.remove", KeyOrder::Remove(item)),
                ];
                self.show_choice(&self.function_name(&id), entries, 0)
            }
            KeyOrder::Choose(item) => {
                // the question what to do with the entry is answered
                let mut effects = if item.is_some() { self.pop() } else { Vec::new() };
                let functions = FUNCTIONS.iter().map(|(id, _)| (*id).to_owned());
                let plugins = self.plugins.iter().filter(|p| !p.about.hide).map(|p| p.stem.clone());
                let mut all: Vec<(String, String)> =
                    functions.chain(plugins).map(|id| (self.function_name(&id), id)).collect();
                all.sort_by_key(|(name, _)| name.to_lowercase());
                let now = item.and_then(|item| self.key_items(at).into_iter().nth(item));
                let selected = all.iter().position(|(_, id)| Some(id) == now.as_ref()).unwrap_or(0);
                let entry = |(name, id)| (MenuItem::entry(name), Some(Order::Key(at, KeyOrder::Put(item, id))));
                let title = self.text("usermenu.items").to_owned();
                effects.extend(self.show_choice(&title, all.into_iter().map(entry).collect(), selected));
                effects
            }
            KeyOrder::Put(item, id) => {
                let mut effects = self.pop();
                let mut items = self.key_items(at);
                match item.and_then(|item| items.get_mut(item)) {
                    Some(item) => *item = id,
                    None => items.push(id),
                }
                effects.extend(self.set_key_items(at, &items));
                effects
            }
            KeyOrder::Remove(item) => {
                let mut effects = self.pop();
                let mut items = self.key_items(at);
                if item < items.len() {
                    items.remove(item);
                }
                effects.extend(self.set_key_items(at, &items));
                effects
            }
        }
    }

    fn set_key_items(&mut self, at: usize, items: &[String]) -> Vec<Effect> {
        self.settings.set_raw(&Self::key_name(at, ""), &items.join(","));
        self.key_changed()
    }

    /// Without one it gets that of the language.
    pub(super) fn set_key_title(&mut self, at: usize, title: &str) -> Vec<Effect> {
        let title = title.trim();
        let title = if title == self.text(Self::first_title(at)) { "" } else { title };
        self.settings.set_raw(&Self::key_name(at, "_text"), title);
        self.key_changed()
    }

    fn key_changed(&mut self) -> Vec<Effect> {
        self.renew_forms(true);
        let mut effects = self.refresh();
        effects.push(Effect::SaveSettings);
        effects
    }
}
