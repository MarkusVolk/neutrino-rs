//! The main menu and the pages of the settings.

use super::browse::Aim;
use super::over::Then;
use super::pages::{AREA, Chosen, Entry, MAIN, Page, SOFTWARE, Setting, Value};
use super::quick::Order;
use super::{Content, Effect, Layer, State, Viewing};
use crate::plugins::Found;
use nn_config::{Kind, table};
use nn_dvb::tracks::Wishes;
use nn_ui::{InputScreen, MenuItem, MenuScreen, Shortcut};

/// Instead of a language, as the old program has it.
const NONE: &str = "none";

/// A language is named as its file is.
fn titled(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The icon that goes with a hint. Most are named after it.
pub(super) fn picture(hint: &str) -> &str {
    match hint.strip_prefix("menu.").unwrap_or(hint) {
        "multimedia.hint" => "hint_media",
        "hint_lua" | "hint_reload_plugins" => "hint_plugin",
        "hint_manage_settings" => "hint_manage",
        "hint_webtv_setup" => "hint_webtv",
        "hint_webradio_setup" => "hint_webradio",
        "hint_service_scan" | "hint_scan_fesetup" => "hint_scan",
        "hint_reload_channels" => "hint_reload",
        "hint_delete_channels" | "hint_delete_removed" => "hint_delete",
        "hint_soft_restart" => "hint_restart",
        "hint_sw_update" => "hint_swupdate",
        "hint_poweroff_menu" => "hint_shutdown",
        "hint_xmltv_setup" => "hint_xmltv",
        name => name,
    }
}

/// One line of a page.
enum Line<'a> {
    Own(&'static Entry),
    Plugin(&'a Found),
}

impl State {
    // --- showing ---

    pub(super) fn show_main(&mut self) -> Vec<Effect> {
        self.show_page(&MAIN)
    }

    pub(super) fn show_page(&mut self, page: &'static Page) -> Vec<Effect> {
        let screen = self.page_screen(page, 0);
        self.push(Content::Page { screen, page })
    }

    fn page_screen(&self, page: &Page, selected: usize) -> MenuScreen {
        self.menu(self.text(page.title), page.icon, self.page_items(page), selected)
    }

    fn page_items(&self, page: &Page) -> Vec<MenuItem> {
        let lines = self.lines(page).into_iter().map(|line| match line {
            Line::Own(entry) => self.page_item(entry),
            Line::Plugin(plugin) => super::quick::plugin_item(plugin),
        });
        lines.chain(self.way_on().into_iter().flatten()).collect()
    }

    /// What is on the page now. The plugins that want to be there follow what is ours.
    fn lines(&self, page: &Page) -> Vec<Line<'_>> {
        let there_is_some = |entry: &&Entry| match entry {
            Entry::Page(page, _) if std::ptr::eq(*page, &SOFTWARE) => {
                self.has_slots() || self.plugins_of(page.plugins).next().is_some()
            }
            Entry::Page(page, _) => !page.entries.is_empty() || self.plugins_of(page.plugins).next().is_some(),
            Entry::Order(_, _, _, Order::Games) => self.has_games(),
            Entry::Order(_, _, _, Order::Quick) => !self.quick_has_key(),
            Entry::Order(_, _, _, Order::Assistant(super::assistant::AssistantOrder::Open)) => {
                self.settings.get(table::ASSISTANT_ENABLED)
            }
            _ => true,
        };
        let mut lines: Vec<Line<'_>> = Vec::new();
        for entry in self.shown_entries(page).into_iter().filter(there_is_some) {
            // a line only between entries
            let is_line = |line: Option<&Line>| matches!(line, None | Some(Line::Own(Entry::Line)));
            if !(matches!(entry, Entry::Line) && is_line(lines.last())) {
                lines.push(Line::Own(entry));
            }
        }
        lines.pop_if(|line| matches!(line, Line::Own(Entry::Line)));
        let plugins: Vec<_> = self.plugins_of(page.plugins).map(Line::Plugin).collect();
        if !lines.is_empty() && !plugins.is_empty() {
            lines.push(Line::Own(&Entry::Line));
        }
        lines.extend(plugins);
        lines
    }

    /// In the languages and with the plugins of now.
    pub(super) fn renew_pages(&mut self) {
        for at in 0..self.layers.len() {
            let Content::Page { page, screen } = &self.layers[at].content else { continue };
            let (page, selected) = (*page, screen.selected().unwrap_or(0));
            let screen = self.page_screen(page, selected);
            self.layers[at].content = Content::Page { page, screen };
        }
        self.renew_forms(true);
        self.rearranged = true;
    }

    pub(super) fn page_item(&self, entry: &Entry) -> MenuItem {
        match entry {
            Entry::Order(name, hint, colour, order) => MenuItem {
                key: colour.map(Shortcut::Colour),
                disabled: !self.is_possible(order),
                value: match order {
                    Order::OnlineImages if self.update.is_newer => self.text("flashupdate.new_found").to_owned(),
                    _ => String::new(),
                },
                ..self.named(name, hint)
            },
            Entry::Page(page, hint) => self.named(page.title, hint),
            Entry::Line => MenuItem::separator(),
            Entry::Heading(name) => MenuItem { name: self.text(name).to_owned(), ..MenuItem::separator() },
            Entry::Value(value) => MenuItem {
                value: self.shown(value),
                longest: self.longest(value),
                disabled: !(value.active)(&self.settings) || (value.setting.key.starts_with("pip_") && !self.can_pip()),
                ..self.named(value.setting.label.unwrap_or(value.setting.key), value.hint)
            },
            Entry::Language => {
                MenuItem { value: titled(self.language()), ..self.named("languagesetup.osd", "menu.hint_osd_language") }
            }
            Entry::Zone => MenuItem {
                value: if self.zones.is_empty() {
                    crate::zone::of_system()
                } else {
                    self.settings.get(table::TIMEZONE)
                },
                disabled: self.zones.is_empty(),
                ..self.named("mainsettings.timezone", "menu.hint_timezone")
            },
            Entry::Resolution => MenuItem {
                value: self.video_mode(self.settings.get(table::VIDEO_MODE)).to_owned(),
                disabled: self.video_modes == 0,
                ..self.named("videomenu.videomode", "menu.hint_video_mode")
            },
            Entry::Start(radio, name, hint) => MenuItem {
                value: self.start_channel(*radio),
                disabled: !super::pages::has_start_channel(&self.settings),
                ..self.named(name, hint)
            },
            Entry::Dear(kind, name, at) => MenuItem {
                name: format!("{} {}", self.text(name), at + 1),
                value: match self.dear(kind, *at) {
                    "" | NONE => self.text("options.off").to_owned(),
                    language => language.to_owned(),
                },
                ..self.named(name, if *kind == "pref_subs" { "menu.hint_pref_subs" } else { "menu.hint_pref_lang" })
            },
        }
    }

    /// What can only be on or off, or yes or no, gets a switch.
    pub(super) fn with_switches(&self, mut items: Vec<MenuItem>) -> Vec<MenuItem> {
        let sides = [("options.on", true), ("messagebox.yes", true), ("options.off", false), ("messagebox.no", false)];
        let side = |text: &str| sides.iter().find(|(name, _)| self.text(name) == text).map(|(_, is_on)| *is_on);
        for item in &mut items {
            item.switch = side(&item.value).filter(|_| item.longest.is_empty() || side(&item.longest).is_some());
        }
        items
    }

    /// A number of a setting as the viewer reads it.
    pub(super) fn number_text(&self, value: &Value, number: i64) -> String {
        if let Some((_, name)) = value.names.iter().find(|(special, _)| *special == number) {
            return self.text(name).to_owned();
        }
        match value.setting.kind {
            Kind::Bool { .. } => {
                self.text(if (number != 0) != value.inverted { "options.on" } else { "options.off" }).to_owned()
            }
            Kind::Choice { values, .. } => {
                let name = values.iter().find(|(known, _)| *known == number).map_or("", |(_, name)| name);
                self.text(name).to_owned()
            }
            _ if value.unit.is_empty() => number.to_string(),
            _ => format!("{number} {}", self.text(value.unit)),
        }
    }

    fn shown(&self, value: &Value) -> String {
        let number = self.settings.number_of(value.setting);
        number.map_or_else(|| self.settings.text_of(value.setting), |number| self.number_text(value, number))
    }

    fn longest(&self, value: &Value) -> String {
        let numbers = match value.setting.kind {
            Kind::Bool { .. } => vec![0, 1],
            Kind::Int { min, max, .. } => vec![min, max],
            Kind::Choice { values, .. } => values.iter().map(|(number, _)| *number).collect(),
            Kind::Text { .. } => return String::new(),
        };
        let special = value.names.iter().map(|(number, _)| *number);
        let texts = numbers.into_iter().chain(special).map(|number| self.number_text(value, number));
        texts.max_by_key(|text| text.chars().count()).unwrap_or_default()
    }

    /// The language in this place, by its English name.
    fn dear(&self, kind: &str, at: usize) -> &str {
        let wishes = &self.voices.wishes;
        &(if kind == "pref_subs" { &wishes.subtitles } else { &wishes.audio })[at]
    }

    // --- choosing ---

    pub(super) fn page_entry(&self, index: usize) -> Option<&'static Entry> {
        let Content::Page { page, .. } = &self.layers.last()?.content else { return None };
        match self.lines(page).get(index)? {
            Line::Own(entry) => Some(entry),
            Line::Plugin(_) => None,
        }
    }

    fn plugin_on_page(&self, index: usize) -> Option<String> {
        let Content::Page { page, .. } = &self.layers.last()?.content else { return None };
        match self.lines(page).get(index)? {
            Line::Own(_) => None,
            Line::Plugin(plugin) => Some(plugin.stem.clone()),
        }
    }

    pub(super) fn choose_on_page(&mut self, index: usize) -> Vec<Effect> {
        if let Some(plugin) = self.plugin_on_page(index) {
            return self.obey(Order::Plugin(plugin), index);
        }
        match self.page_entry(index) {
            None => self.pop(),
            Some(Entry::Order(_, _, _, order)) => self.obey(order.clone(), index),
            Some(Entry::Page(page, _)) => self.show_page(page),
            Some(Entry::Value(value)) => self.open_value(value),
            Some(Entry::Language) => {
                let own = self.language().to_owned();
                let names = self.languages.iter().map(|name| (titled(name), name.clone())).collect();
                self.show_texts("languagesetup.osd", table::LANGUAGE.info().key.to_owned(), names, &own)
            }
            Some(Entry::Zone) => {
                let own = self.settings.get(table::TIMEZONE);
                let names = self.zones.iter().map(|name| (name.clone(), name.clone())).collect();
                self.show_texts("mainsettings.timezone", table::TIMEZONE.info().key.to_owned(), names, &own)
            }
            Some(Entry::Resolution) => self.choose_video_mode(),
            Some(Entry::Start(radio, ..)) => self.pick_bouquet(super::timer_page::Picks::Start(*radio), None),
            Some(Entry::Dear(kind, name, at)) => {
                let own = self.dear(kind, *at).to_owned();
                let names = self.dear_languages();
                self.show_texts(name, format!("{kind}_{at}"), names, &own)
            }
            Some(Entry::Line | Entry::Heading(_)) => Vec::new(),
        }
    }

    // --- the display ---

    /// `modes` has a bit for each one it can show.
    pub fn set_video_modes(&mut self, modes: u32) {
        self.video_modes = modes;
    }

    fn video_modes() -> &'static [(i64, &'static str)] {
        if let Kind::Choice { values, .. } = table::VIDEO_MODE.info().kind { values } else { &[] }
    }

    fn video_mode(&self, number: i64) -> &'static str {
        Self::video_modes().iter().find(|(known, _)| *known == number).map_or("", |(_, name)| name)
    }

    fn choose_video_mode(&mut self) -> Vec<Effect> {
        let there: Vec<_> = Self::video_modes().iter().filter(|(mode, _)| self.video_modes >> mode & 1 != 0).collect();
        let own = self.settings.get(table::VIDEO_MODE);
        let selected = there.iter().position(|(mode, _)| *mode == own).unwrap_or(0);
        let entry = |(mode, name): &(i64, &str)| (MenuItem::entry(*name), Some(Order::TryVideoMode(*mode)));
        let entries = there.into_iter().map(entry).collect();
        let title = self.text("videomenu.videomode").to_owned();
        self.show_choice(&title, entries, selected)
    }

    /// The next one the display can show.
    pub(super) fn next_video_mode(&mut self) -> Vec<Effect> {
        let own = self.settings.get(table::VIDEO_MODE);
        let there = Self::video_modes().iter().map(|(mode, _)| *mode).filter(|mode| self.video_modes >> mode & 1 != 0);
        let there: Vec<i64> = there.collect();
        let at = there.iter().position(|mode| *mode == own).map_or(0, |at| (at + 1) % there.len());
        there.get(at).map(|mode| self.show_video_mode(*mode)).unwrap_or_default()
    }

    /// Not everybody sees a picture then, so the old one comes back without an answer.
    pub(super) fn try_video_mode(&mut self, mode: i64) -> Vec<Effect> {
        let mut effects = self.pop();
        effects.extend(self.show_video_mode(mode));
        effects
    }

    fn show_video_mode(&mut self, mode: i64) -> Vec<Effect> {
        if mode == self.settings.get(table::VIDEO_MODE) || self.has_question() {
            return Vec::new();
        }
        let mut effects = vec![Effect::VideoMode(mode)];
        let text = format!("{}: {}", self.text("video_mode_ok"), self.video_mode(mode));
        let old = || Some(Order::OldVideoMode);
        effects.extend(self.ask_only_viewer(&text, Then { yes: Order::KeepVideoMode(mode), no: old(), late: old() }));
        effects
    }

    /// All languages a track may have and none, as shown and as kept.
    pub(super) fn dear_languages(&self) -> Vec<(String, String)> {
        let mut names: Vec<_> = self.voices.languages.names().map(str::to_owned).collect();
        names.sort_unstable();
        names.dedup();
        let none = (self.text("options.off").to_owned(), NONE.to_owned());
        std::iter::once(none).chain(names.into_iter().map(|name| (name.clone(), name))).collect()
    }

    /// Texts to choose from, as shown and as kept under the key.
    fn show_texts(&mut self, title: &str, key: String, texts: Vec<(String, String)>, own: &str) -> Vec<Effect> {
        let selected = texts.iter().position(|(_, text)| text == own).unwrap_or(0);
        let entry = |(name, text)| (MenuItem::entry(name), Some(Order::SetText(key.clone(), text)));
        let entries = texts.into_iter().map(entry).collect();
        let title = self.text(title).to_owned();
        self.show_choice(&title, entries, selected)
    }

    fn open_value(&mut self, value: &'static Value) -> Vec<Effect> {
        let setting = value.setting;
        let aim = match value.chosen {
            Chosen::Typed => None,
            Chosen::Folder => Some(Aim::Folder(setting)),
            Chosen::File(endings) => Some(Aim::File(setting, endings)),
        };
        if let Some(aim) = aim {
            return vec![Effect::Browse(aim, self.settings.text_of(setting).into())];
        }
        match (&setting.kind, self.settings.number_of(setting)) {
            (Kind::Choice { values, .. }, Some(number)) if values.len() > 2 => {
                let selected = values.iter().position(|(known, _)| *known == number).unwrap_or(0);
                let entry = |(number, name): &(i64, &str)| {
                    (MenuItem::entry(self.text(name)), Some(Order::Set(setting, *number)))
                };
                let entries = values.iter().map(entry).collect();
                let title = self.text(setting.label.unwrap_or(setting.key)).to_owned();
                self.show_choice(&title, entries, selected)
            }
            (Kind::Int { .. } | Kind::Text { .. }, _) => self.type_value(setting),
            _ => self.step_value(1),
        }
    }

    pub(super) fn type_value(&mut self, setting: &'static Setting) -> Vec<Effect> {
        let (skin, profile) = (self.skin.clone(), self.profile.clone());
        let title = self.text(setting.label.unwrap_or(setting.key)).to_owned();
        let text = self.settings.text_of(setting);
        let screen = InputScreen::new(skin, profile, self.size, title, text, &self.keyboard());
        self.push(Content::Value { screen, setting })
    }

    /// What was typed for a setting. What is no number for one that needs it changes nothing;
    /// a cleared one is nought where that is allowed.
    pub(super) fn take_typed(&mut self, setting: &'static Setting, text: &str) -> Vec<Effect> {
        let mut effects = self.pop();
        match (&setting.kind, text.trim().parse()) {
            (Kind::Text { .. }, _) => self.settings.set_raw(setting.key, text.trim()),
            (_, Ok(number)) => self.settings.set_number(setting, number),
            (Kind::Int { min: ..=0, .. }, Err(_)) if text.trim().is_empty() => self.settings.set_number(setting, 0),
            _ => return effects,
        }
        effects.extend(self.setting_changed(setting.key));
        effects
    }

    /// Left and Right on an entry with a value; around the ends, but the picture's border stops there.
    pub(super) fn step_value(&mut self, by: i64) -> Vec<Effect> {
        let Some(Content::Page { page, screen, .. }) = self.layers.last().map(|layer| &layer.content) else {
            return Vec::new();
        };
        let stops = **page == AREA;
        let Some(index) = screen.selected() else { return Vec::new() };
        let Some(Entry::Value(value)) = self.page_entry(index) else {
            // Right goes where OK goes
            return if by > 0 { self.choose_on_page(index) } else { self.leave_by_left() };
        };
        let setting = value.setting;
        let Some(number) = self.settings.number_of(setting) else {
            return if by > 0 { Vec::new() } else { self.leave_by_left() };
        };
        let by = by * value.step;
        let next = match setting.kind {
            Kind::Int { min, max, .. } if stops => (number + by).clamp(min, max),
            Kind::Int { min, max, .. } if number + by > max => min,
            Kind::Int { min, max, .. } if number + by < min => max,
            Kind::Int { .. } => number + by,
            Kind::Choice { values, .. } => {
                let at = values.iter().position(|(known, _)| *known == number).unwrap_or(0) as i64;
                values[(at + by).rem_euclid(values.len() as i64) as usize].0
            }
            _ => i64::from(number == 0),
        };
        self.set_number(setting, next)
    }

    pub(super) fn set_number(&mut self, setting: &'static Setting, number: i64) -> Vec<Effect> {
        self.settings.set_number(setting, number);
        self.setting_changed(setting.key)
    }

    pub(super) fn set_text(&mut self, key: &str, text: &str) -> Vec<Effect> {
        self.settings.set_raw(key, text);
        self.setting_changed(key)
    }

    /// It works at once. What the state does not do itself is for the main loop.
    pub(super) fn setting_changed(&mut self, key: &str) -> Vec<Effect> {
        self.settings_changed();
        let mut effects = vec![Effect::Setting(key.to_owned()), Effect::Draw];
        if key.starts_with("channellist_") || key == table::SHOW_EMPTY_FAVORITES.info().key {
            self.renew_list();
        }
        if [table::WEBTV_XML_AUTO.info().key, table::WEBRADIO_XML_AUTO.info().key].contains(&key) {
            effects.push(Effect::ReloadSources(false));
        } else if key == table::LIVESTREAM_RESOLUTION.info().key {
            effects.extend(self.choose_stream_again());
        } else if [table::HDD_SLEEP.info().key, table::HDD_NOISE.info().key].contains(&key) {
            effects.push(Effect::Drives(crate::drives::Job::Rest(super::drives::rest(&self.settings))));
        } else if key.starts_with("audio_volume_percent") {
            effects.push(Effect::Volume(self.volume));
        }
        effects
    }

    pub(super) fn reset_times(&mut self) -> Vec<Effect> {
        for setting in table::ALL.iter().filter(|setting| setting.key.starts_with("timing.")) {
            if let nn_config::Kind::Int { default, .. } = setting.kind {
                self.settings.set_number(setting, default);
            }
        }
        self.settings_changed();
        vec![Effect::Draw]
    }

    /// Takes over all settings the state goes by.
    /// The one the viewer has chosen, or that of the language.
    pub(super) fn keyboard(&self) -> String {
        let chosen = self.settings.get(table::KEYBOARD_LAYOUT);
        if InputScreen::has_keyboard(&chosen) { chosen } else { self.texts.language().to_owned() }
    }

    pub(super) fn keep_keyboard(&mut self) -> Vec<Effect> {
        let Some(input) = self.layers.last_mut().and_then(|layer| layer.content.input()) else { return Vec::new() };
        let chosen = input.keyboard();
        if chosen == self.keyboard() {
            return Vec::new();
        }
        self.settings.set(table::KEYBOARD_LAYOUT, chosen.into());
        vec![Effect::SaveSettings]
    }

    pub fn settings_changed(&mut self) {
        self.viewing = Viewing::new(&self.settings);
        self.step = super::Sound::new(&self.settings).step;
        self.voices.wishes = Wishes::new(&self.settings);
        self.logos = crate::logos::Logos::new(crate::logos::folders(&self.settings));
        self.take_recording_options();
        self.take_power_options();
        self.take_remote();
        self.renew_look();
        self.renew_shelves();
        self.update_pages();
    }

    /// The pages say what is true now.
    fn update_pages(&mut self) {
        for at in 0..self.layers.len() {
            let Content::Page { page, .. } = self.layers[at].content else { continue };
            let items = self.with_switches(self.page_items(page));
            if let Content::Page { screen, .. } = &mut self.layers[at].content {
                screen.update(items);
            }
        }
    }

    /// The time zones to choose from, if the box lets us.
    pub fn set_zones(&mut self, zones: Vec<String>) {
        self.zones = zones;
    }

    /// The languages there are, named as their files.
    pub fn set_languages(&mut self, languages: Vec<String>) {
        self.languages = languages;
    }

    /// Another language: all that is open is made anew.
    pub fn set_texts(&mut self, texts: std::sync::Arc<nn_locale::Texts>) -> Vec<Effect> {
        self.texts = texts;
        self.renew_shelves();
        self.fill_list(self.current);
        self.kept.clear();
        self.renew_pages();
        self.refresh()
    }

    // --- leaving ---

    /// Left where it changes nothing. A key that is held would leave everything.
    pub(super) fn leave_by_left(&mut self) -> Vec<Effect> {
        if self.repeats { Vec::new() } else { self.leave() }
    }

    /// The menus that are on top, which are gone from the screen then.
    pub(super) fn take_menus(&mut self) -> Vec<Layer> {
        let is_menu = |layer: &Layer| {
            matches!(
                layer.content,
                Content::Choice { .. } | Content::Page { .. } | Content::Form { .. } | Content::Games(_)
            )
        };
        let from = self.layers.iter().rposition(|layer| !is_menu(layer)).map_or(0, |at| at + 1);
        self.layers.split_off(from)
    }

    /// Closes all menus that are on top.
    pub(super) fn close_menus(&mut self) -> Vec<Effect> {
        let menus = self.take_menus();
        let saves = menus.iter().any(|layer| matches!(layer.content, Content::Page { .. }));
        let is_of_tuners = |layer: &Layer| matches!(layer.content, Content::Form { form, .. } if form.is_of_tuners());
        let scan = menus.iter().any(is_of_tuners);
        self.rearranged = true;
        let mut effects = self.refresh();
        if scan {
            effects.push(Effect::Scan(super::scan::ScanOrder::Save));
        }
        if saves {
            effects.push(Effect::SaveSettings);
        }
        effects
    }
}
