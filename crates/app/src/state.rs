//! What the program does, without doing it: events go in, effects come out. The main loop carries them out.

mod films;
pub mod hbbtv;
mod live;
mod menus;
mod over;
mod pages;
mod player;
mod power;
pub mod programmes;
mod quick;
pub mod remote;
mod skips;
pub mod teletext;
mod timers;
pub mod walk;

pub use live::{Moment, Programmes, Viewing, Voices};
pub use power::Exit;
pub use timers::{NoTimer, Schedule};

use crate::films::Order as FilmOrder;
use films::FilmList;
use live::Sides;
use nn_config::{Settings, table};
use nn_dvb::memory::History;
use nn_dvb::{ChannelId, Lists, TunerId};
use nn_locale::Texts;
use nn_script::{Button, Hint, Input, ItemKind, Key, Menu, MessageBox};
use nn_ui::{
    Action, Answer as Choice, Canvas, Colour, Command, DetailsScreen, DialogScreen, InfoBar, InputScreen, ListScreen,
    MenuItem, MenuItemKind, MenuScreen, PlayerBar, Profile, Reply, Row, Screen, Shortcut, Skin,
};
use pages::Page;
use programmes::{About, Events};
use quick::{Order, Pick};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use teletext::{Reader, Teletext};

/// What the viewer has answered to the plugin that asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Item(usize),
    Text(String),
    Button(Button),
    /// The page in the browser has gone.
    Ended,
    /// Left without an answer, or a message of the program itself was read.
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Stop what is running and look for this channel.
    Zap(ChannelId),
    Play(nn_hal::Live),
    /// The player is for something else now.
    LeaveLive,
    Volume(u8),
    Mute(bool),
    /// The viewer wants large letters, or no longer.
    LargeText(bool),
    /// Read these subtitles from now on.
    Subtitles(teletext::Subtitles),
    /// Read the teletext of this PID from now on.
    Teletext(Option<(TunerId, u16)>),
    /// The viewer has left the teletext, and may have changed its settings.
    SaveTeletext,
    /// Something on the screen is to be drawn.
    Draw,
    /// Nothing covers the video any more.
    Clear,
    /// Look for a tuner and record this channel, for the timer with this number.
    Record(u32, ChannelId),
    StopRecording(u32),
    SaveTimers,
    /// The viewer has changed the setting with this key.
    Setting(String),
    SaveSettings,
    /// Something for the player.
    Film(FilmOrder),
    /// Look for films; these are known.
    FindFilms(Vec<nn_record::library::Entry>),
    DeleteFilm(PathBuf),
    Browser(hbbtv::BrowserOrder),
    StartPlugin(PathBuf),
    /// For the plugin started last.
    Answer(Answer),
    /// The plugin started last is to end at once; its screens are gone already.
    AbortPlugin,
    /// Everything that plays ends or begins; without `cec` the TV set stays as it is.
    Standby {
        on: bool,
        cec: bool,
    },
    /// One of the scripts of the box, if it is there.
    Script(&'static str),
    Exit(Exit),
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
    /// A menu of the program itself. What has no order leads back.
    Choice {
        screen: MenuScreen,
        orders: Vec<Option<Order>>,
    },
    /// A page of the main menu or of the settings.
    Page {
        screen: MenuScreen,
        page: &'static Page,
    },
    /// What a setting is to be.
    Value {
        screen: InputScreen,
        setting: &'static nn_config::Setting,
    },
    Events(Box<Events>),
    /// One programme.
    About(Box<About>),
    /// The bar of the film that is on, as the infobar always the topmost.
    Player(Box<PlayerBar>),
    Films(Box<FilmList>),
    FilmAbout(Box<DetailsScreen>),
    Teletext(Box<Reader>),
    /// What to look for in the teletext.
    Search(InputScreen),
    /// A short word to the viewer.
    Told(DialogScreen),
    /// The order is for yes.
    Ask {
        screen: DialogScreen,
        order: Order,
    },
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
    pub settings: Settings,
    /// Those the viewer can choose, named as their files.
    languages: Vec<String>,
    lists: Arc<Lists>,
    channels: Vec<ChannelId>,
    current: usize,
    list: ListScreen,
    skin: Rc<Skin>,
    profile: Rc<Profile>,
    size: (i32, i32),
    pub(crate) texts: Arc<Texts>,
    plugins: Vec<PluginEntry>,
    /// From the bottom up.
    layers: Vec<Layer>,
    /// Above the layers; keys go to the last of them.
    over: Vec<over::Over>,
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
    /// The keys clients in the network press.
    classic: Profile,
    /// How often the viewer has pressed a key.
    pressed: u64,
    // --- the running channel ---
    /// How many times a channel was looked for.
    zaps: u64,
    history: History,
    programmes: Programmes,
    moment: Moment,
    viewing: Viewing,
    /// When the topmost screen goes by itself.
    close_at: Option<Instant>,
    /// Another channel is in the infobar.
    pick: Option<Pick>,
    /// Large letters.
    large: bool,
    /// Why there is no picture.
    trouble: Option<String>,
    /// The channel sends no guide.
    silent: bool,
    voices: Voices,
    playing: Option<live::Playing>,
    teletext: Teletext,
    schedule: Option<Schedule>,
    rest: power::Rest,
    // --- films ---
    /// The one that is on.
    film: Option<player::Showing>,
    /// How many there were.
    films: u64,
    library: Vec<nn_record::library::Entry>,
    /// What the search has found so far.
    found_films: HashSet<PathBuf>,
    searching: bool,
    /// The one chosen last.
    last_film: Option<PathBuf>,
    hbbtv: hbbtv::Hbbtv,
}

/// What all screens are made with.
pub struct Look {
    pub skin: Rc<Skin>,
    pub profile: Rc<Profile>,
    /// Of the picture.
    pub size: (i32, i32),
    pub texts: Arc<Texts>,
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
            Self::Choice { screen, .. } | Self::Menu { screen, .. } | Self::Page { screen, .. } => screen,
            Self::Events(events) => &mut events.screen,
            Self::About(about) => &mut about.screen,
            Self::Player(bar) => &mut **bar,
            Self::Films(list) => &mut list.screen,
            Self::FilmAbout(screen) => &mut **screen,
            Self::Input(screen) | Self::Search(screen) | Self::Value { screen, .. } => screen,
            Self::Teletext(reader) => &mut **reader,
            Self::Message { screen, .. }
            | Self::Ask { screen, .. }
            | Self::Discard(screen)
            | Self::Hint { screen, .. }
            | Self::Notice(screen)
            | Self::Told(screen) => screen,
        }
    }

    /// Whether it stands in the place of menus below it.
    fn hides_menus(&self) -> bool {
        matches!(self, Self::Menu { .. } | Self::Choice { .. } | Self::Page { .. })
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
        ..MenuItem::default()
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

/// What can be watched, in the order of the channel list.
pub fn tv_channels(lists: &Lists) -> Vec<ChannelId> {
    // a favourite is in its provider's bouquet, too
    let mut seen = HashSet::new();
    let all = lists.tv.iter().flat_map(|bouquet| lists.channels_of(bouquet));
    let good = all.filter(|channel| channel.present && channel.url.is_none() && seen.insert(channel.id));
    good.map(|channel| channel.id).collect()
}

impl State {
    pub fn new(
        lists: Arc<Lists>,
        first: Option<ChannelId>,
        look: Look,
        settings: Settings,
        voices: Voices,
        teletext: Teletext,
    ) -> Self {
        let Look { skin, profile, size, texts } = look;
        let channels = tv_channels(&lists);
        let current = first.and_then(|id| channels.iter().position(|c| *c == id)).unwrap_or(0);
        let list = ListScreen::new(skin.clone(), profile.clone(), size.0, size.1);
        let sound = Sound::new(&settings);
        let mut state = Self {
            viewing: Viewing::new(&settings),
            large: settings.get(table::BIG_FONTS),
            settings,
            languages: Vec::new(),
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
            over: Vec::new(),
            rearranged: false,
            depth: 0,
            asked: false,
            left: None,
            volume: sound.volume,
            step: sound.step,
            muted: false,
            pressed: 0,
            classic: Profile::parse(Profile::INFRARED).expect("it is built in"),
            zaps: 0,
            history: History::default(),
            programmes: Programmes::default(),
            moment: Moment::default(),
            close_at: None,
            pick: None,
            trouble: None,
            silent: false,
            voices,
            playing: None,
            teletext,
            schedule: None,
            rest: power::Rest::new(),
            film: None,
            films: 0,
            library: Vec::new(),
            found_films: HashSet::new(),
            searching: false,
            last_film: None,
            hbbtv: hbbtv::Hbbtv::default(),
        };
        state.name_list();
        state.take_power_options();
        state.list.set_rows((0..state.channels.len()).map(|i| state.row(i)).collect());
        state.list.select(current);
        state
    }

    /// The texts of the channel list.
    fn name_list(&mut self) {
        let texts = &self.texts;
        self.list.set_title(texts.get("channellist.head"));
        let commands = vec![
            Command::new("epg", texts.get("eventlist.name")).on(Colour::Red),
            Command::new("about", texts.get("EPGMenu.eventinfo")),
        ];
        self.list.set_commands(texts.get("action.watch"), texts.get("action.options"), commands);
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
        let effects = self.react(action);
        self.stay();
        effects
    }

    fn react(&mut self, action: Action) -> Vec<Effect> {
        if let Some(effects) = self.act_on_power(&action) {
            return effects;
        }
        if let Some(effects) = self.act_on_over(&action) {
            return effects;
        }
        if self.info_shown() {
            return self.act_on_info(action);
        }
        if self.film.is_some() && (self.layers.is_empty() || self.bar_shown()) {
            return self.act_on_film(action);
        }
        if self.depth > 0 && !self.asked {
            return self.act_while_busy(action);
        }
        let Some(layer) = self.layers.last_mut() else { return self.act_live(action) };
        // choosing one plays it here, so the key does not do the same
        if matches!(layer.content, Content::Films(_)) && action == Action::Info {
            return self.command("about");
        }
        match layer.content.screen(&mut self.list).on_action(action.clone()) {
            Reply::Handled => {
                match layer.content {
                    Content::Channels => self.fill_rows(),
                    Content::Events(_) => self.events_moved(),
                    Content::Films(_) => self.films_moved(),
                    _ => {}
                }
                vec![Effect::Draw]
            }
            Reply::Close => self.leave(),
            Reply::Chosen(index) => self.choose(index),
            Reply::Options => self.show_options(),
            Reply::Run(name) => self.command(&name),
            Reply::Ignored => match (&layer.content, action) {
                (Content::Channels, Action::Info) => self.command("about"),
                (Content::Events(_) | Content::About(_), Action::Left) => self.turn_page(-1),
                (Content::Events(_) | Content::About(_), Action::Right) => self.turn_page(1),
                (Content::Page { .. }, Action::Left) => self.step_value(-1),
                (Content::Page { .. }, Action::Right) => self.step_value(1),
                (Content::Page { .. } | Content::Choice { .. }, Action::MainMenu) => self.close_menus(),
                (_, action) => self.act_on_sound(action),
            },
        }
    }

    /// Zapping and the volume go on behind the infobar; any other key does what it does without it.
    fn act_on_info(&mut self, action: Action) -> Vec<Effect> {
        if let Some(effects) = self.act_on_pick(&action) {
            return effects;
        }
        match action {
            Action::Up | Action::Down | Action::ChannelUp | Action::ChannelDown | Action::Digit(_) => {
                self.act_live(action)
            }
            Action::Left if self.viewing.sides == Sides::Look => self.look_beside(-1),
            Action::Right if self.viewing.sides == Sides::Look => self.look_beside(1),
            Action::VolumeUp | Action::VolumeDown | Action::Mute => self.act_on_sound(action),
            Action::Confirm | Action::Back => self.pop(),
            // twice is for more
            Action::Info if self.depth == 0 => {
                let at = self.looked_at();
                let mut effects = self.pop();
                effects.extend(at.map(|at| self.show_running(at)).unwrap_or_default());
                effects
            }
            _ => {
                let mut effects = self.pop();
                effects.extend(self.react(action));
                effects
            }
        }
    }

    fn act_live(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Up | Action::ChannelUp => self.step(1),
            Action::Down | Action::ChannelDown => self.step(-1),
            Action::Left | Action::Right => {
                let by = if action == Action::Left { -1 } else { 1 };
                match self.viewing.sides {
                    Sides::Zap => self.step(by),
                    Sides::Volume => self.change_volume(by > 0),
                    Sides::Look | Sides::Info => self.show_info(),
                }
            }
            Action::Info => self.show_info(),
            Action::Digit(0) => {
                let before = self.history.previous().and_then(|(id, _)| self.channels.iter().position(|c| *c == id));
                before.map(|index| self.zap_to(index)).unwrap_or_default()
            }
            Action::Digit(digit) => self.type_digit(digit),
            // the rest would lie on the screens of a plugin
            Action::Confirm if self.depth == 0 => {
                self.list.select(self.current);
                self.fill_rows();
                self.push(Content::Channels)
            }
            Action::Context if self.depth == 0 => self.show_quick(),
            Action::MainMenu if self.depth == 0 => self.show_main(),
            Action::PlayPause if self.depth == 0 => self.show_films(),
            Action::Stop if self.depth == 0 => self.show_recordings(),
            Action::Command(name) if self.depth == 0 => self.command(&name),
            _ => self.act_on_sound(action),
        }
    }

    fn act_on_sound(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::VolumeUp | Action::VolumeDown => self.change_volume(action == Action::VolumeUp),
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
            Content::Choice { .. } => self.order(index),
            Content::Page { .. } => self.choose_on_page(index),
            Content::Value { screen, setting } => {
                let (setting, text) = (*setting, screen.text());
                self.take_typed(setting, &text)
            }
            Content::Events(_) => self.show_selected(index),
            Content::Films(_) => self.choose_film(),
            // it stays until the plugin closes it, as its action may take some time
            Content::Menu { .. } => self.answer(Answer::Item(index), true),
            Content::Message { buttons, .. } => self.answer(Answer::Button(buttons[index]), false),
            Content::Input(input) => self.answer(Answer::Text(input.text()), false),
            Content::Discard(_) => {
                let effects = self.pop();
                if index == 0 { self.answer(Answer::Cancel, false) } else { effects }
            }
            Content::Search(input) => {
                let action = nn_text::teletext::Action::Search(input.text());
                let mut effects = self.pop();
                effects.extend(self.act_on_page(action, 0));
                effects
            }
            Content::Told(_) => self.pop(),
            Content::Ask { order, .. } => {
                let order = order.clone();
                let mut effects = self.pop();
                if index == 0 {
                    effects.extend(self.follow(order, index));
                }
                effects
            }
            Content::Hint { .. }
            | Content::Info(_)
            | Content::Player(_)
            | Content::About(_)
            | Content::FilmAbout(_)
            | Content::Teletext(_) => Vec::new(),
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

    /// A short word to the viewer, over what is there.
    fn tell(&mut self, text: &str) -> Vec<Effect> {
        let answer = Choice::new(self.text("messagebox.ok")).leaving();
        let screen = self.dialog(self.text("messagebox.info"), text, vec![answer], 0);
        self.push(Content::Told(screen))
    }

    /// Nothing covers the picture.
    pub fn is_bare(&self) -> bool {
        self.layers.is_empty() && self.over.is_empty() && !self.has_page()
    }

    /// The one of the channel that is on.
    pub fn tuner(&self) -> Option<TunerId> {
        Some(self.playing.as_ref()?.tuner)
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
            self.pick = None;
        }
        if self.bar_shown() {
            self.layers.pop();
        }
    }

    fn pop(&mut self) -> Vec<Effect> {
        let gone = self.layers.pop();
        self.pick = None;
        self.rearranged = true;
        let mut effects = self.refresh();
        match gone.map(|layer| layer.content) {
            Some(Content::Teletext(reader)) => effects.extend(self.left_teletext(*reader)),
            Some(Content::Page { .. })
                if !self.layers.iter().any(|layer| matches!(layer.content, Content::Page { .. })) =>
            {
                effects.push(Effect::SaveSettings);
            }
            _ => {}
        }
        effects
    }

    /// What it takes to show the layers as they are now.
    pub fn refresh(&mut self) -> Vec<Effect> {
        match (self.rearranged, self.is_bare()) {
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
        // what lies over a screen that draws itself again would be spoilt
        if !std::mem::take(&mut self.rearranged) && self.over.is_empty() {
            if let Some(layer) = self.layers.last_mut() {
                layer.content.screen(&mut self.list).draw(canvas);
            }
            return;
        }
        canvas.fill(canvas.bounds(), 0);
        let list = &mut self.list;
        let covering = self.layers.iter_mut().rposition(|l| l.content.screen(list).covers());
        let menu = self.layers.iter().rposition(|l| l.content.hides_menus()).unwrap_or(0);
        for (at, layer) in self.layers.iter_mut().enumerate().skip(covering.unwrap_or(0)) {
            if at < menu && layer.content.hides_menus() {
                continue;
            }
            let screen = layer.content.screen(list);
            screen.invalidate();
            screen.draw(canvas);
        }
        if let Some(over) = self.over.last_mut() {
            over.screen.invalidate();
            over.screen.draw(canvas);
        }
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

    fn change_volume(&mut self, up: bool) -> Vec<Effect> {
        let step = self.step;
        self.volume = if up { self.volume.saturating_add(step).min(100) } else { self.volume.saturating_sub(step) };
        let unmute = std::mem::take(&mut self.muted).then_some(Effect::Mute(false));
        unmute.into_iter().chain([Effect::Volume(self.volume)]).collect()
    }

    fn step(&mut self, by: isize) -> Vec<Effect> {
        if self.channels.is_empty() {
            return Vec::new();
        }
        self.zap_to(self.beside(self.current, by))
    }

    /// The place so many channels further, around the ends.
    fn beside(&self, at: usize, by: isize) -> usize {
        (at as isize + by).rem_euclid(self.channels.len().max(1) as isize) as usize
    }

    fn zap_to(&mut self, index: usize) -> Vec<Effect> {
        if self.rest.is_standby && index < self.channels.len() {
            self.mark(index);
            return self.wake(true);
        }
        // from a film it is the way back
        if index == self.current && self.film.is_none() && !self.has_own_page() || index >= self.channels.len() {
            return Vec::new();
        }
        self.mark(index);
        self.zap(self.channels[index])
    }

    /// It is the one that is on.
    fn mark(&mut self, index: usize) {
        let old = std::mem::replace(&mut self.current, index);
        for i in [old, index] {
            let row = self.row(i);
            self.list.set_row(i, row);
        }
    }

    fn zap(&mut self, channel: ChannelId) -> Vec<Effect> {
        let mut effects = self.end_film();
        effects.extend(self.tune_in(channel));
        effects
    }

    /// Live TV, with nothing else that plays.
    fn tune_in(&mut self, channel: ChannelId) -> Vec<Effect> {
        let page = self.drop_page("the channel or the mode changed");
        self.zaps += 1;
        self.forget_playing();
        let closed = self.forget_teletext();
        self.pick = None;
        self.history.store(channel, false, Instant::now());
        let mut effects = page;
        effects.push(Effect::Zap(channel));
        effects.extend(closed);
        effects.extend(self.offer_info());
        effects
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod power_tests;

#[cfg(test)]
mod menu_tests;

#[cfg(test)]
mod hbbtv_tests;
