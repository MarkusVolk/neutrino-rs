//! What the program does, without doing it: events go in, effects come out. The main loop carries them out.

mod live;

pub use live::{BarSettings, Moment, Programmes, Voices};

use nn_config::{Settings, table};
use nn_dvb::memory::History;
use nn_dvb::{ChannelId, Lists};
use nn_locale::Texts;
use nn_script::{Button, Hint, Input, ItemKind, Key, Menu, MessageBox};
use nn_ui::{
    Action, Answer as Choice, Canvas, Colour, DialogScreen, InfoBar, InputScreen, ListScreen, MenuItem, MenuItemKind,
    MenuScreen, Profile, Reply, Row, Screen, Shortcut, Skin,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// What the viewer has answered to the plugin that asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Item(usize),
    Text(String),
    Button(Button),
    /// Left without an answer, or a message of the program itself was read.
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Stop what is running and look for this channel.
    Zap(ChannelId),
    Play(nn_hal::Live),
    Volume(u8),
    Mute(bool),
    /// Something on the screen is to be drawn.
    Draw,
    /// Nothing covers the video any more.
    Clear,
    StartPlugin(PathBuf),
    /// For the plugin started last.
    Answer(Answer),
    /// The plugin started last is to end at once; its screens are gone already.
    AbortPlugin,
}

/// A plugin the viewer can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginEntry {
    pub name: String,
    pub description: String,
    pub script: PathBuf,
}

pub(crate) enum Content {
    /// The channel list, which is always there and only shown now.
    Channels,
    /// Always the topmost: whatever opens takes its place.
    Info(Box<InfoBar>),
    Plugins(MenuScreen),
    /// `id` as the plugin counts; `face` tells it from other menus to the viewer.
    Menu {
        id: u32,
        screen: MenuScreen,
        face: String,
    },
    Message {
        screen: DialogScreen,
        buttons: Vec<Button>,
        face: String,
    },
    Input(InputScreen),
    /// Whether to leave the input below without its text.
    Discard(DialogScreen),
    Hint {
        id: u32,
        screen: DialogScreen,
    },
    /// Something the program itself has to say.
    Notice(DialogScreen),
}

struct Layer {
    /// How many plugins ran when it was opened. A plugin started by another one
    /// is one deeper, and its ids mean something else.
    depth: usize,
    content: Content,
}

pub struct State {
    lists: Arc<Lists>,
    channels: Vec<ChannelId>,
    current: usize,
    list: ListScreen,
    skin: Rc<Skin>,
    profile: Rc<Profile>,
    size: (i32, i32),
    pub(crate) texts: Rc<Texts>,
    plugins: Vec<PluginEntry>,
    /// From the bottom up.
    layers: Vec<Layer>,
    /// The layers are others than those last drawn.
    rearranged: bool,
    /// How many plugins run, each started by the one before.
    depth: usize,
    /// The plugin waits for the viewer, not the other way round.
    asked: bool,
    /// What the viewer has just left with Back.
    left: Option<String>,
    volume: u8,
    step: u8,
    muted: bool,
    // --- the running channel ---
    history: History,
    programmes: Programmes,
    moment: Moment,
    bar: BarSettings,
    /// When the infobar goes by itself.
    hide_at: Option<Instant>,
    /// Why there is no picture.
    trouble: Option<String>,
    /// The channel sends no guide.
    silent: bool,
    voices: Voices,
    playing: Option<live::Playing>,
}

/// What all screens are made with.
pub struct Look {
    pub skin: Rc<Skin>,
    pub profile: Rc<Profile>,
    /// Of the picture.
    pub size: (i32, i32),
    pub texts: Rc<Texts>,
}

/// What the viewer has set about the volume.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub volume: u8,
    pub step: u8,
}

impl Sound {
    pub fn new(settings: &Settings) -> Self {
        // below zero: as it was at the end
        let start = settings.get(table::START_VOLUME);
        let volume = if start < 0 { settings.get(table::CURRENT_VOLUME) } else { start };
        Self { volume: volume.clamp(0, 100) as u8, step: settings.get(table::CURRENT_VOLUME_STEP).clamp(1, 100) as u8 }
    }
}

impl Content {
    fn screen<'s>(&'s mut self, list: &'s mut ListScreen) -> &'s mut dyn Screen {
        match self {
            Self::Channels => list,
            Self::Info(bar) => &mut **bar,
            Self::Plugins(screen) | Self::Menu { screen, .. } => screen,
            Self::Input(screen) => screen,
            Self::Message { screen, .. } | Self::Discard(screen) | Self::Hint { screen, .. } | Self::Notice(screen) => {
                screen
            }
        }
    }

    fn is_menu(&self) -> bool {
        matches!(self, Self::Menu { .. })
    }
}

fn menu_item(item: &nn_script::Item) -> MenuItem {
    let kind = match item.kind {
        ItemKind::Back => MenuItemKind::Back,
        ItemKind::Separator => MenuItemKind::Separator,
        ItemKind::Forwarder | ItemKind::Keyboard => MenuItemKind::Entry,
    };
    let key = item.key.map(|key| match key {
        Key::Red => Shortcut::Colour(Colour::Red),
        Key::Green => Shortcut::Colour(Colour::Green),
        Key::Yellow => Shortcut::Colour(Colour::Yellow),
        Key::Blue => Shortcut::Colour(Colour::Blue),
        Key::Digit(d) => Shortcut::Digit(d),
    });
    let unnamed_back = kind == MenuItemKind::Back && item.name.is_empty();
    MenuItem {
        kind,
        name: if unnamed_back { MenuItem::back().name } else { item.name.clone() },
        value: item.value.clone(),
        hint: item.hint.clone(),
        key,
        disabled: !item.enabled,
    }
}

/// With the keys the old message box had for it.
fn choice(texts: &Texts, button: Button) -> Choice {
    let named = |key| Choice::new(texts.get(key));
    match button {
        Button::Ok => named("messagebox.ok"),
        Button::No => named("messagebox.no").on(Colour::Red).leaving(),
        Button::Yes => named("messagebox.yes").on(Colour::Green),
        Button::Cancel => named("messagebox.cancel").leaving(),
        Button::Back => named("messagebox.back").leaving(),
    }
}

impl State {
    pub fn new(
        lists: Arc<Lists>,
        first: Option<ChannelId>,
        look: Look,
        sound: Sound,
        bar: BarSettings,
        voices: Voices,
    ) -> Self {
        let Look { skin, profile, size, texts } = look;
        // a favourite is in its provider's bouquet, too
        let mut seen = HashSet::new();
        let mut channels = Vec::new();
        for bouquet in &lists.tv {
            for channel in lists.channels_of(bouquet) {
                if channel.present && channel.url.is_none() && seen.insert(channel.id) {
                    channels.push(channel.id);
                }
            }
        }
        let current = first.and_then(|id| channels.iter().position(|c| *c == id)).unwrap_or(0);
        let mut list = ListScreen::new(skin.clone(), profile.clone(), size.0, size.1);
        list.set_title(texts.get("channellist.head"));
        list.set_commands(texts.get("action.watch"), texts.get("action.options"), Vec::new());
        let mut state = Self {
            lists,
            channels,
            current,
            list,
            skin,
            profile,
            size,
            texts,
            plugins: Vec::new(),
            layers: Vec::new(),
            rearranged: false,
            depth: 0,
            asked: false,
            left: None,
            volume: sound.volume,
            step: sound.step,
            muted: false,
            history: History::default(),
            programmes: Programmes::default(),
            moment: Moment::default(),
            bar,
            hide_at: None,
            trouble: None,
            silent: false,
            voices,
            playing: None,
        };
        state.list.set_rows((0..state.channels.len()).map(|i| state.row(i)).collect());
        state.list.select(current);
        state
    }

    fn row(&self, index: usize) -> Row {
        let channel = self.lists.channel(self.channels[index]);
        let (event, progress) = self.on_air(self.channels[index]);
        Row {
            number: channel.map_or(0, |c| c.number),
            name: channel.map_or(String::new(), |c| c.display_name().to_owned()),
            event,
            progress,
            marked: index == self.current,
            dimmed: false,
        }
    }

    pub fn current(&self) -> Option<ChannelId> {
        self.channels.get(self.current).copied()
    }

    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key)
    }

    /// Named as its file is.
    pub fn language(&self) -> &str {
        self.texts.language()
    }

    /// What the list of plugins offers.
    pub fn set_plugins(&mut self, plugins: Vec<PluginEntry>) {
        self.plugins = plugins;
    }

    pub fn start(&mut self) -> Vec<Effect> {
        let mut effects = vec![Effect::Volume(self.volume)];
        effects.extend(self.current().map(|channel| self.zap(channel)).unwrap_or_default());
        effects
    }

    pub fn act(&mut self, action: Action) -> Vec<Effect> {
        if self.info_shown() {
            return self.act_on_info(action);
        }
        if self.depth > 0 && !self.asked {
            return self.act_while_busy(action);
        }
        let Some(layer) = self.layers.last_mut() else { return self.act_live(action) };
        match layer.content.screen(&mut self.list).on_action(action.clone()) {
            Reply::Handled => {
                if matches!(layer.content, Content::Channels) {
                    self.fill_rows();
                }
                vec![Effect::Draw]
            }
            Reply::Close => self.leave(),
            Reply::Chosen(index) => self.choose(index),
            Reply::Options | Reply::Run(_) => Vec::new(),
            Reply::Ignored => self.act_on_sound(action),
        }
    }

    /// Zapping and the volume go on behind the infobar; any other key does what it does without it.
    fn act_on_info(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Up | Action::Down | Action::ChannelUp | Action::ChannelDown | Action::Digit(0) => {
                self.act_live(action)
            }
            Action::VolumeUp | Action::VolumeDown | Action::Mute => self.act_on_sound(action),
            Action::Confirm | Action::Back | Action::Info => self.pop(),
            _ => {
                let mut effects = self.pop();
                effects.extend(self.act(action));
                effects
            }
        }
    }

    fn act_live(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Confirm if self.depth == 0 => {
                self.list.select(self.current);
                self.fill_rows();
                self.push(Content::Channels)
            }
            Action::Context if self.depth == 0 => {
                let screen = self.plugin_menu();
                self.push(Content::Plugins(screen))
            }
            Action::Up | Action::ChannelUp => self.step(1),
            Action::Down | Action::ChannelDown => self.step(-1),
            Action::Info => self.show_info(),
            Action::Digit(0) => {
                let before = self.history.previous().and_then(|(id, _)| self.channels.iter().position(|c| *c == id));
                before.map(|index| self.zap_to(index)).unwrap_or_default()
            }
            _ => self.act_on_sound(action),
        }
    }

    fn act_on_sound(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::VolumeUp => self.set_volume(self.volume.saturating_add(self.step).min(100)),
            Action::VolumeDown => self.set_volume(self.volume.saturating_sub(self.step)),
            Action::Mute => {
                self.muted = !self.muted;
                vec![Effect::Mute(self.muted)]
            }
            _ => Vec::new(),
        }
    }

    /// The plugin computes or waits for a program, so nobody would get an answer.
    fn act_while_busy(&mut self, action: Action) -> Vec<Effect> {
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

    /// Back on the topmost screen.
    fn leave(&mut self) -> Vec<Effect> {
        let depth = self.depth;
        let (face, stays) = match self.layers.last().map(|l| &l.content) {
            Some(Content::Menu { face, .. }) => (Some(face.clone()), true),
            Some(Content::Message { face, .. }) => (Some(face.clone()), false),
            Some(Content::Input(input)) if input.changed() => {
                let choices = [Button::Yes, Button::Cancel].map(|b| choice(&self.texts, b)).to_vec();
                let text = self.texts.get("messagebox.discard");
                let question = self.dialog(self.texts.get("input.title"), text, choices, 0);
                return self.push(Content::Discard(question));
            }
            Some(Content::Input(_)) => (None, false),
            Some(Content::Notice(_)) => return self.answer(Answer::Cancel, false),
            // the plugin does not learn of these
            _ => return self.pop(),
        };
        let below = self.layers.len() - 1;
        let outermost = !self.layers[..below].iter().any(|l| l.depth == depth && l.content.is_menu());
        // a plugin that shows the same again after Back could not be left at all
        if outermost && face.is_some() && face == self.left {
            return self.abort();
        }
        let effects = self.answer(Answer::Cancel, stays);
        self.left = face;
        effects
    }

    fn choose(&mut self, index: usize) -> Vec<Effect> {
        let Some(layer) = self.layers.last() else { return Vec::new() };
        match &layer.content {
            Content::Channels => {
                let mut effects = self.pop();
                effects.extend(self.zap_to(index));
                effects
            }
            Content::Plugins(_) => {
                // below the way back and a line
                let script = index.checked_sub(2).and_then(|i| self.plugins.get(i)).map(|p| p.script.clone());
                let mut effects = self.pop();
                effects.extend(script.map(Effect::StartPlugin));
                effects
            }
            // it stays until the plugin closes it, as its action may take some time
            Content::Menu { .. } => self.answer(Answer::Item(index), true),
            Content::Message { buttons, .. } => self.answer(Answer::Button(buttons[index]), false),
            Content::Input(input) => self.answer(Answer::Text(input.text()), false),
            Content::Discard(_) => {
                let effects = self.pop();
                if index == 0 { self.answer(Answer::Cancel, false) } else { effects }
            }
            Content::Hint { .. } | Content::Info(_) => Vec::new(),
            Content::Notice(_) => self.answer(Answer::Cancel, false),
        }
    }

    /// Answers with the topmost layer, which `stays` or goes.
    fn answer(&mut self, answer: Answer, stays: bool) -> Vec<Effect> {
        self.asked = false;
        self.left = None;
        let mut effects = if stays { vec![Effect::Draw] } else { self.pop() };
        effects.push(Effect::Answer(answer));
        effects
    }

    fn abort(&mut self) -> Vec<Effect> {
        self.plugin_ended();
        let mut effects = self.refresh();
        effects.push(Effect::AbortPlugin);
        effects
    }

    fn push(&mut self, content: Content) -> Vec<Effect> {
        self.drop_info();
        self.layers.push(Layer { depth: self.depth, content });
        self.rearranged = true;
        self.refresh()
    }

    /// Whatever opens stands in its place.
    fn drop_info(&mut self) {
        if self.info_shown() {
            self.layers.pop();
        }
    }

    fn pop(&mut self) -> Vec<Effect> {
        self.layers.pop();
        self.rearranged = true;
        self.refresh()
    }

    /// What it takes to show the layers as they are now.
    pub fn refresh(&mut self) -> Vec<Effect> {
        match (self.rearranged, self.layers.is_empty()) {
            (false, _) => Vec::new(),
            (true, false) => vec![Effect::Draw],
            (true, true) => {
                self.rearranged = false;
                vec![Effect::Clear]
            }
        }
    }

    /// Draws what changed since the last time.
    pub fn draw(&mut self, canvas: &mut Canvas) {
        if !std::mem::take(&mut self.rearranged) {
            if let Some(layer) = self.layers.last_mut() {
                layer.content.screen(&mut self.list).draw(canvas);
            }
            return;
        }
        canvas.fill(canvas.bounds(), 0);
        let list = &mut self.list;
        let covering = self.layers.iter_mut().rposition(|l| l.content.screen(list).covers());
        for layer in &mut self.layers[covering.unwrap_or(0)..] {
            let screen = layer.content.screen(list);
            screen.invalidate();
            screen.draw(canvas);
        }
    }

    fn plugin_menu(&self) -> MenuScreen {
        let mut items = vec![MenuItem::back(), MenuItem::separator()];
        items.extend(
            self.plugins.iter().map(|p| MenuItem { hint: p.description.clone(), ..MenuItem::entry(p.name.clone()) }),
        );
        if self.plugins.is_empty() {
            items.push(MenuItem { disabled: true, ..MenuItem::entry(self.texts.get("plugins.none")) });
        }
        self.menu(self.texts.get("plugins.title"), "", items, 2)
    }

    fn menu(&self, title: &str, icon: &str, items: Vec<MenuItem>, selected: usize) -> MenuScreen {
        MenuScreen::new(self.skin.clone(), self.profile.clone(), self.size, title, icon, items, selected)
    }

    fn dialog(&self, title: &str, text: &str, choices: Vec<Choice>, selected: usize) -> DialogScreen {
        DialogScreen::message(self.skin.clone(), &self.profile, self.size, title, text, choices, selected)
    }

    /// The `show_` and `close_` methods only change the layers; `refresh` then tells what to do.
    fn show(&mut self, content: Content) {
        self.drop_info();
        self.asked = !matches!(content, Content::Hint { .. });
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
        let items = menu.items.iter().map(menu_item).collect();
        let screen = self.menu(&menu.title, &menu.icon, items, menu.selected.unwrap_or(0));
        self.show(Content::Menu { id: menu.id, screen, face });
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
        self.show(Content::Message { screen, buttons: message.buttons, face });
    }

    pub fn show_input(&mut self, input: Input) {
        let (skin, profile) = (self.skin.clone(), self.profile.clone());
        let screen = InputScreen::new(skin, profile, self.size, input.title, input.text, self.texts.language());
        self.show(Content::Input(screen));
    }

    /// A message of the program. A plugin that waits goes on when it was read.
    pub fn show_notice(&mut self, title: &str, text: &str) {
        let screen = self.dialog(title, text, vec![choice(&self.texts, Button::Ok)], 0);
        self.show(Content::Notice(screen));
    }

    #[cfg(test)]
    pub(crate) fn top(&self) -> Option<&Content> {
        self.layers.last().map(|l| &l.content)
    }

    #[cfg(test)]
    pub(crate) fn asks(&self) -> bool {
        self.asked
    }

    pub fn plugin_started(&mut self) {
        self.depth += 1;
        self.asked = false;
        self.left = None;
    }

    /// The plugin started last is gone, and so are its screens.
    pub fn plugin_ended(&mut self) {
        self.close(|_| true);
        self.depth = self.depth.saturating_sub(1);
        self.asked = false;
        self.left = None;
    }

    fn set_volume(&mut self, volume: u8) -> Vec<Effect> {
        self.volume = volume;
        let unmute = std::mem::take(&mut self.muted).then_some(Effect::Mute(false));
        unmute.into_iter().chain([Effect::Volume(volume)]).collect()
    }

    fn step(&mut self, by: isize) -> Vec<Effect> {
        if self.channels.is_empty() {
            return Vec::new();
        }
        self.zap_to((self.current as isize + by).rem_euclid(self.channels.len() as isize) as usize)
    }

    fn zap_to(&mut self, index: usize) -> Vec<Effect> {
        if index == self.current || index >= self.channels.len() {
            return Vec::new();
        }
        let old = std::mem::replace(&mut self.current, index);
        for i in [old, index] {
            let row = self.row(i);
            self.list.set_row(i, row);
        }
        self.zap(self.channels[index])
    }

    fn zap(&mut self, channel: ChannelId) -> Vec<Effect> {
        self.forget_playing();
        self.history.store(channel, false, Instant::now());
        let mut effects = vec![Effect::Zap(channel)];
        effects.extend(self.offer_info());
        effects
    }
}

#[cfg(test)]
pub(crate) mod tests;
