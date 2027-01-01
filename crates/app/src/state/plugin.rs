//! What plugins show, and the keys they ask for.

use super::quick::Order;
use super::{Answer, Content, Effect, Layer, State, choice};
use crate::plugins::Found;
use nn_script::{
    After, Button, Hint, Input, Integration, Item, ItemKind, Key, Kind, Menu, MessageBox, Panel, Place, Progress, View,
};
use nn_ui::panel::Part;
use nn_ui::{
    Action, Colour, DialogScreen, Image, InputScreen, MenuData, MenuItem, MenuItemKind, MenuScreen, PanelScreen,
    ProgressScreen, Rect, Reply, Screen, Shortcut,
};
use std::time::{Duration, Instant};

/// A plugin that listens has this long to do so again before its keys mean something else.
const PAUSE: Duration = Duration::from_secs(2);

/// The key of a remote control that does what the viewer has done.
fn key_of(action: &Action) -> Option<Key> {
    Some(match action {
        Action::Up => Key::Up,
        Action::Down => Key::Down,
        Action::Left => Key::Left,
        Action::Right => Key::Right,
        Action::Confirm => Key::Ok,
        Action::Back => Key::Home,
        Action::MainMenu => Key::Setup,
        Action::Info => Key::Info,
        Action::PageUp => Key::PageUp,
        Action::PageDown => Key::PageDown,
        Action::PlayPause => Key::Play,
        Action::Stop => Key::Stop,
        Action::Digit(digit) => Key::Digit(*digit),
        Action::Command(name) => match name.as_str() {
            "red" => Key::Red,
            "green" => Key::Green,
            "yellow" => Key::Yellow,
            "blue" => Key::Blue,
            "record" => Key::Record,
            "next" => Key::Next,
            _ => return None,
        },
        _ => return None,
    })
}

/// The key an icon of the old program shows.
fn key_of_icon(name: &str) -> Option<Key> {
    Some(match name.strip_prefix("btn_")? {
        "red" => Key::Red,
        "green" => Key::Green,
        "yellow" => Key::Yellow,
        "blue" => Key::Blue,
        "record" => Key::Record,
        "info" => Key::Info,
        "play" => Key::Play,
        "stop" => Key::Stop,
        _ => return None,
    })
}

/// How a menu itself knows the key.
fn shortcut(key: Key) -> Option<Shortcut> {
    Some(match key {
        Key::Red => Shortcut::Colour(Colour::Red),
        Key::Green => Shortcut::Colour(Colour::Green),
        Key::Yellow => Shortcut::Colour(Colour::Yellow),
        Key::Blue => Shortcut::Colour(Colour::Blue),
        Key::Digit(digit) => Shortcut::Digit(digit),
        _ => return None,
    })
}

fn menu_item(item: &nn_script::Item) -> MenuItem {
    let is_line = item.kind == ItemKind::Separator;
    let longest = match &item.kind {
        ItemKind::Chooser(options) => options.iter().max_by_key(|option| option.chars().count()).cloned(),
        _ => None,
    };
    MenuItem {
        kind: if is_line { MenuItemKind::Separator } else { MenuItemKind::Entry },
        name: item.name.clone(),
        value: item.value.clone(),
        hint: item.hint.clone(),
        picture: String::new(),
        longest: longest.unwrap_or_default(),
        switch: None,
        key: item.key.and_then(shortcut),
        disabled: !item.enabled,
    }
}

impl State {
    /// All that can be started.
    pub fn set_plugins(&mut self, plugins: Vec<Found>) -> Vec<Effect> {
        self.plugins = plugins;
        if !self.layers.iter().any(|layer| matches!(layer.content, Content::Page { .. })) {
            return Vec::new();
        }
        self.renew_pages();
        self.refresh()
    }

    /// By the name of its files, or as it is shown.
    pub fn plugin(&self, name: &str) -> Option<&Found> {
        let named = self.plugins.iter().find(|p| p.stem == name);
        named.or_else(|| self.plugins.iter().find(|p| p.about.name == name))
    }

    /// Those that want to be in this menu.
    pub(super) fn plugins_of(&self, menu: Integration) -> impl Iterator<Item = &Found> {
        let wanted = self.plugins.iter().filter(move |p| p.about.integration == menu && !p.about.hide);
        wanted.filter(move |_| menu != Integration::List)
    }

    pub(super) fn games(&self) -> impl Iterator<Item = &Found> {
        self.plugins.iter().filter(|p| p.about.kind == Kind::Game && p.is_listed() && !p.about.hide)
    }

    pub(super) fn has_games(&self) -> bool {
        self.games().next().is_some() || self.wall.has_systems()
    }

    /// The menus come back afterwards, as far as the plugin wants that.
    pub(super) fn start_from_menu(&mut self, name: &str) -> Vec<Effect> {
        let Some(found) = self.plugin(name).cloned() else { return self.close_menus() };
        let mut effects = self.keep_menus();
        match found.about.after {
            After::Menu => {}
            After::Above => drop(self.kept.pop()),
            After::Live => self.kept.clear(),
        }
        effects.extend(self.refresh());
        effects.push(Effect::StartPlugin(Box::new(found)));
        effects
    }

    /// They are gone from the screen until `show_kept`.
    pub(super) fn keep_menus(&mut self) -> Vec<Effect> {
        self.kept = self.take_menus();
        self.rearranged = true;
        let saves = self.kept.iter().any(|layer| matches!(layer.content, Content::Page { .. }));
        saves.then_some(Effect::SaveSettings).into_iter().collect()
    }

    /// Once nothing runs any more that was started from them.
    pub fn show_kept(&mut self) {
        if self.depth > 0 || self.is_away() || self.kept.is_empty() {
            return;
        }
        // what came meanwhile lies above
        self.layers.splice(0..0, std::mem::take(&mut self.kept));
        self.renew_pages();
        self.renew_wall();
        self.stay();
    }

    /// The plugin computes or waits for a program, so nobody would get an answer.
    pub(super) fn act_while_busy(&mut self, action: Action) -> Vec<Effect> {
        if self.is_listened_to()
            && let Some(key) = key_of(&action)
        {
            return vec![Effect::Press(key)];
        }
        if action == Action::Back {
            return self.abort();
        }
        match self.layers.last_mut().map(|l| &mut l.content) {
            None => return self.act_live(action),
            Some(Content::Hint { screen, .. }) => {
                if screen.on_action(action.clone()) == Reply::Handled {
                    return vec![Effect::Draw];
                }
            }
            Some(_) => {}
        }
        self.act_on_sound(action)
    }

    /// The keys the menu of a plugin has besides its items. Those to move and choose stay what they are, and so does
    /// Back; the menu key leaves all of it, as in the other menus.
    pub(super) fn press_in_menu(&mut self, action: &Action) -> Option<Vec<Effect>> {
        let Some(Content::Menu { keys, labels, .. }) = self.layers.last().map(|layer| &layer.content) else {
            return None;
        };
        let has = |key: Key| keys.iter().any(|(known, _)| *known == key);
        let key = match action {
            Action::Back | Action::Up | Action::Down | Action::Confirm | Action::PageUp | Action::PageDown => {
                return None;
            }
            Action::MainMenu if has(Key::Home) => Key::Home,
            Action::Context | Action::MainMenu
                if !labels.is_empty()
                    && (*action == Action::Context || !self.profile.has_colours && self.profile.menu_has_options()) =>
            {
                let entry = |(key, label): &(Key, String)| (MenuItem::entry(label), Some(Order::PluginKey(*key)));
                let entries = labels.iter().map(entry).collect();
                let title = self.text("action.options").to_owned();
                return Some(self.show_choice(&title, entries, 0));
            }
            action => key_of(action)?,
        };
        has(key).then(|| self.press_menu_key(key))
    }

    pub(super) fn press_menu_key(&mut self, key: Key) -> Vec<Effect> {
        let Some(Content::Menu { keys, screen, places, .. }) = self.layers.last().map(|layer| &layer.content) else {
            return Vec::new();
        };
        let selected = screen.selected().map(|at| places[at]);
        let answer = match keys.iter().find(|(known, _)| *known == key) {
            Some((_, Answer::Key(key, _))) => Answer::Key(*key, selected),
            Some((_, answer)) => answer.clone(),
            None => return Vec::new(),
        };
        self.answer(answer, true)
    }

    /// The `show_` and `close_` methods only change the layers; `refresh` then tells what to do.
    pub(super) fn show(&mut self, content: Content) {
        self.drop_info();
        self.asked = !content.is_shown_only();
        if self.asked {
            self.listens = None;
        }
        self.layers.push(Layer { depth: self.depth, content });
        self.rearranged = true;
    }

    fn close(&mut self, is_it: impl Fn(&Content) -> bool) {
        let (before, depth) = (self.layers.len(), self.depth);
        self.layers.retain(|l| l.depth != depth || !is_it(&l.content));
        self.rearranged |= self.layers.len() != before;
    }

    pub fn show_menu(&mut self, menu: Menu) {
        self.close_menu(menu.id);
        let names = menu.items.iter().map(|i| i.name.as_str());
        let face = std::iter::once(menu.title.as_str()).chain(names).collect::<Vec<_>>().join("\n");
        let own = |item: &Item| item.key.filter(|key| item.selectable() && shortcut(*key).is_none());
        let keys = menu.items.iter().enumerate().filter_map(|(at, item)| Some((own(item)?, Answer::Item(at))));
        let keys = menu.keys.iter().map(|key| (*key, Answer::Key(*key, None))).chain(keys).collect();
        let labels: Vec<_> =
            menu.footer.iter().filter_map(|(icon, text)| Some((key_of_icon(icon)?, text.clone()))).collect();
        let foot = labels.iter().filter_map(|(key, text)| match shortcut(*key)? {
            Shortcut::Colour(colour) => Some((colour, text.clone())),
            Shortcut::Digit(_) => None,
        });
        // Left and Back are the way back, so neither that item is shown nor a line that only parts it from the others
        let mut places: Vec<usize> = Vec::new();
        for (at, item) in menu.items.iter().enumerate() {
            let is_needless = item.kind == ItemKind::Separator && item.name.is_empty() && places.is_empty();
            if item.kind != ItemKind::Back && !is_needless {
                places.push(at);
            }
        }
        let selected = menu.selected.map_or(0, |selected| places.partition_point(|at| *at < selected));
        let data = MenuData {
            foot: foot.collect(),
            items: self.with_switches(places.iter().map(|at| menu_item(&menu.items[*at])).collect()),
            title: menu.title,
            icon: menu.icon,
            selected,
        };
        let screen = MenuScreen::new(self.skin.clone(), self.profile.clone(), self.size, data);
        self.show(Content::Menu { id: menu.id, screen, places, face, keys, labels });
    }

    pub fn close_menu(&mut self, id: u32) {
        self.close(|c| matches!(c, Content::Menu { id: i, .. } if *i == id));
    }

    pub fn show_hint(&mut self, hint: Hint) {
        self.close_hint(hint.id);
        let screen = DialogScreen::hint(self.skin.clone(), self.size, hint.title, hint.text);
        self.show(Content::Hint { id: hint.id, screen });
    }

    pub fn close_hint(&mut self, id: u32) {
        self.close(|c| matches!(c, Content::Hint { id: i, .. } if *i == id));
    }

    pub fn show_message(&mut self, message: MessageBox) {
        let selected = message.buttons.iter().position(|b| Some(*b) == message.default).unwrap_or(0);
        let choices = message.buttons.iter().map(|b| choice(&self.texts, *b)).collect();
        let screen = self.dialog(&message.title, &message.text, choices, selected);
        let face = message.title + "\n" + &message.text;
        self.show(Content::Message { screen, buttons: message.buttons, face, time: message.time });
        self.close_at = message.time.map(|time| Instant::now() + time);
    }

    pub fn show_panel(&mut self, panel: Panel) {
        self.close_panel(panel.id);
        let rect = |place: Place| Rect::new(place.x, place.y, place.width, place.height);
        let part = |(place, part): (Place, nn_script::Part)| {
            let part = match part {
                nn_script::Part::Text(text) => Part::Text(text),
                nn_script::Part::Picture(file) => match Image::load_png(&file) {
                    Ok(image) => Part::Picture(image),
                    Err(e) => {
                        eprintln!("[plugins] {file}: {e}");
                        return None;
                    }
                },
            };
            Some((rect(place), part))
        };
        let parts = panel.parts.into_iter().filter_map(part).collect();
        let screen = PanelScreen::new(self.skin.clone(), self.size, panel.title, &panel.icon, rect(panel.place), parts);
        self.show(Content::Panel { id: panel.id, screen: Box::new(screen) });
    }

    pub fn show_progress(&mut self, progress: Progress) {
        let depth = self.depth;
        for layer in self.layers.iter_mut().filter(|layer| layer.depth == depth) {
            if let Content::Progress { id, screen } = &mut layer.content
                && *id == progress.id
            {
                self.rearranged |= screen.set(progress.text, progress.done);
                return;
            }
        }
        let screen = ProgressScreen::new(self.skin.clone(), self.size, progress.title, progress.text, progress.done);
        self.show(Content::Progress { id: progress.id, screen: Box::new(screen) });
    }

    pub fn close_panel(&mut self, id: u32) {
        self.close(|c| matches!(c, Content::Panel { id: i, .. } | Content::Progress { id: i, .. } if *i == id));
    }

    /// What clients get to read instead of the screen; None for the screen itself.
    pub fn set_view(&mut self, view: Option<View>) {
        self.view = view;
    }

    pub(super) fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    /// The plugin wants the keys for so long.
    pub fn listen(&mut self, time: Duration) {
        self.listens = Some(Instant::now() + time + PAUSE);
    }

    pub(super) fn is_listened_to(&self) -> bool {
        self.listens.is_some_and(|until| Instant::now() < until)
    }

    pub fn show_input(&mut self, input: Input) {
        let (skin, profile) = (self.skin.clone(), self.profile.clone());
        let screen = InputScreen::new(skin, profile, self.size, input.title, input.text, &self.keyboard());
        self.show(Content::Input(screen));
    }

    /// A message of the program. A plugin that waits goes on when it was read.
    pub fn show_notice(&mut self, title: &str, text: &str) {
        let screen = self.dialog(title, text, vec![choice(&self.texts, Button::Ok)], 0);
        self.show(Content::Notice(screen));
    }

    pub fn plugin_started(&mut self) {
        self.depth += 1;
        self.forget_wishes();
    }

    fn forget_wishes(&mut self) {
        self.asked = false;
        self.left = None;
        self.listens = None;
        self.view = None;
    }

    /// The plugin started last is gone, and so are its screens.
    pub fn plugin_ended(&mut self) {
        self.close(|_| true);
        self.depth = self.depth.saturating_sub(1);
        self.forget_wishes();
        self.show_kept();
    }
}
