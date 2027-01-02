//! What the program does, without doing it: events go in, effects come out. The main loop carries them out.

pub mod about;
mod ad_zap;
mod assistant;
#[cfg(test)]
mod assistant_tests;
mod away;
pub mod bindings;
mod bouquets;
pub(crate) mod browse;
mod busy;
mod cast;
mod dish;
mod disk;
pub mod display;
pub mod drives;
mod film_tools;
mod film_wall;
mod films;
mod finder;
mod gallery;
mod games;
mod glow;
mod guide_scan;
pub mod hbbtv;
mod jukebox;
mod library;
mod live;
mod lock;
pub mod manage;
mod marked;
mod marks;
mod media;
mod menus;
mod network;
#[cfg(test)]
mod other_box_tests;
mod other_boxes;
mod over;
mod own_menus;
mod pages;
pub mod pip;
mod player;
mod plugin;
mod power;
pub mod programmes;
mod quick;
mod radio;
mod radio_tape;
pub mod reception;
mod reel;
pub mod remote;
mod saver;
pub mod scan;
pub(crate) mod series;
mod setup;
mod shelves;
mod shift;
mod shown;
mod skips;
mod sources;
mod speech;
mod streams;
pub mod style;
pub mod teletext;
mod terminal;
mod timeline;
mod timer_page;
mod timers;
mod tuners;
mod turntable;
mod update;
mod volumes;
pub mod walk;
mod web;
mod wizard;

pub use live::{Moment, Programmes, Viewing, Voices, video_codec};
pub use power::Exit;
pub use shelves::channels_of;
pub use shift::is_shift;
pub use streams::Wanted as StreamWanted;
pub use timers::{NoTimer, Schedule};

use crate::films::Order as FilmOrder;
use crate::plugins::Found;
use crate::programs;
use crate::tuner::Reach;
use away::Later;
use film_wall::FilmWall;
use films::FilmList;
use games::GameWall;
use live::Sides;
use nn_config::{Settings, table};
use nn_dvb::memory::History;
use nn_dvb::{ChannelId, Lists, TunerId};
use nn_locale::Texts;
use nn_script::{Button, Key, Played, View};
use nn_terminal::TerminalScreen;
use nn_ui::{
    Action, Answer as Choice, Canvas, Colour, DetailsScreen, DialogScreen, InfoBar, InputScreen, ListScreen, MenuData,
    MenuItem, MenuScreen, PanelScreen, PlayerBar, Profile, ProgressScreen, Reply, Screen, Skin,
};
use pages::Page;
use programmes::{About, Events};
use quick::{Order, Pick};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use teletext::{Reader, Teletext};

/// What the viewer has answered to the plugin that asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Item(usize),
    /// One of the keys of the menu, and the item that was selected.
    Key(Key, Option<usize>),
    Text(String),
    Button(Button),
    /// The page in the browser has gone.
    Ended,
    /// The video has ended.
    Played(Played),
    /// Left without an answer, or a message of the program itself was read.
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Stop what is running and look for this channel.
    Zap(ChannelId),
    Play(nn_hal::Live),
    /// Another channel as a small picture, or none.
    Pip(Option<ChannelId>),
    /// The player is for something else now.
    LeaveLive,
    /// Have a script find the stream of a web channel.
    FindStream(Box<StreamWanted>),
    /// Read the lists of web channels and the guides, as the settings name them; true also what is known already.
    ReloadSources(bool),
    /// How far the way back from the advertisements is, for other programs; None if there is none.
    AdFile(Option<String>),
    Volume(u8),
    Mute(bool),
    /// The TV set is to be louder, quieter or, with 0, mute.
    TvVolume(i8),
    /// By the number of the setting.
    VideoMode(i64),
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
    /// Until it is stopped as a load is.
    RecordRadio(u32, Box<nn_record::radio::Job>),
    StopRecording(u32),
    /// With its files.
    DiscardRecording(u32),
    /// The timeshift becomes the recording of a timer.
    KeepShift {
        from: u32,
        to: u32,
        from_start: bool,
    },
    /// Holds the live picture; `live_held` wants to know how it went.
    Hold,
    /// Lets it run again if so much was read meanwhile; `live_goes_on` has to follow.
    GoOn(Duration),
    /// To the newest picture.
    CatchUp,
    SaveTimers,
    /// Looks for a picture for this recording; true if it still runs.
    FetchCover(PathBuf, bool),
    /// Looks up the name of a host, for the zap with this number.
    CheckName(u64, String),
    /// Brings a film of a media library to the recordings.
    Load(u32, Box<nn_record::fetch::Fetch>),
    StopLoad(u32),
    /// Whether a media library has what the tuner records.
    LookBeside(ChannelId, Box<nn_epg::Entry>, crate::online::Wanted),
    /// A recording that is not needed any more, with its picture.
    DropRecording(u32),
    /// The picture with this path.
    DeleteCover(PathBuf),
    /// Reads what is recorded, for this.
    FindRecorded(series::Wants),
    /// The viewer has changed the setting with this key.
    Setting(String),
    SaveSettings,
    /// Something for the player.
    Film(FilmOrder),
    /// Looks for the picture of a place in a film.
    Still(crate::stills::Wanted),
    /// Look for films; these are known.
    FindFilms(Vec<nn_record::library::Entry>),
    DeleteFilm(PathBuf),
    /// Makes new films of one, or a shorter one.
    Cut(PathBuf, nn_record::cut::Way),
    StopCut,
    /// Asks the other boxes at home for something.
    Others(crate::others::Job),
    Assistant(crate::assistant::Job),
    FindGames(crate::games::Search),
    /// The games played last, the last one first.
    SavePlayed(Vec<String>),
    Covers(crate::games::Order),
    Browser(hbbtv::BrowserOrder),
    StartPlugin(Box<Found>),
    /// Look for the plugins again.
    FindPlugins,
    /// Read the channel lists again and tell the viewer how it went.
    ReloadLists,
    Scan(scan::ScanOrder),
    /// Write them and read the lists again.
    SaveBouquets(Box<nn_dvb::edit::Bouquets>),
    AddFavourite(ChannelId),
    /// To the bouquet of the viewer with this name.
    AddToBouquet(ChannelId, String),
    /// Takes the mark of new channels from them.
    NoLongerNew(Vec<ChannelId>),
    /// None ends what is under way.
    Update(Option<crate::update::Job>),
    Network(crate::network::Job),
    /// To the device that is paired.
    PairingAnswer(crate::network::Answer),
    Web(crate::webserver::WebJob),
    /// Keep it where passwords are.
    Theme(manage::ThemeOrder),
    Drives(crate::drives::Job),
    /// Takes the channel lists and tuners from this directory.
    InitialChannels(PathBuf),
    /// To be written: what the keys do otherwise.
    Keys(String),
    Manage(manage::ManageJob),
    Secret(String, crate::network::Hidden),
    /// Show what is in this directory.
    Browse(browse::Aim, PathBuf),
    /// All channels, or only those the last scans did not find.
    DeleteChannels {
        gone_only: bool,
    },
    /// Keep a picture of the screen: folder and beginning of the name, or the whole path, and how many.
    Screenshot(PathBuf, bool, i64),
    /// Something of the viewer's films, music and pictures.
    Media(crate::media::Job),
    /// Find out what is known about the box or about the software.
    Inquire(about::Kind),
    Program(programs::Order),
    /// For the plugin started last.
    Answer(Answer),
    /// The plugin started last is to end at once; its screens are gone already.
    AbortPlugin,
    /// For the plugin that listens.
    Press(Key),
    /// Everything that plays ends or begins; without `cec` the TV set stays as it is.
    Standby {
        on: bool,
        cec: bool,
    },
    /// One of the scripts of the box, if it is there.
    Script(&'static str),
    Exit(Exit),
}

/// What was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keeps {
    Timer,
    Bouquets,
    Addresses,
    Web,
}

pub(crate) enum Content {
    /// The channel list, which is always there and only shown now.
    Channels,
    /// The bouquets, and what the channel list showed before.
    Shelves {
        screen: Box<ListScreen>,
        before: shelves::Shelf,
    },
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
    /// A page of settings that are kept elsewhere.
    Form {
        screen: MenuScreen,
        form: setup::Form,
        does: Vec<setup::Does>,
    },
    /// The number for one of them.
    Number {
        screen: InputScreen,
        place: setup::Place,
        takes: setup::Takes,
    },
    Scanning(Box<nn_ui::FactsScreen>),
    /// For a device that is to be paired.
    Code(Box<nn_ui::CodeScreen>),
    /// Something is done that takes its time.
    Busy(busy::With, Box<nn_ui::FactsScreen>),
    /// A text of a page whose settings are kept elsewhere.
    Write {
        screen: InputScreen,
        words: setup::Words,
    },
    /// A list of the bouquet editor.
    Edit {
        level: bouquets::Level,
        screen: Box<ListScreen>,
    },
    Named {
        screen: InputScreen,
        named: bouquets::Named,
    },
    /// Whether to keep what was changed.
    Keep(Keeps, DialogScreen),
    Events(Box<Events>),
    Timeline(Box<timeline::Timeline>),
    /// One programme.
    About(Box<About>),
    /// The bar of the film that is on, as the infobar always the topmost.
    Player(Box<PlayerBar>),
    Films(Box<FilmList>),
    FilmWall(Box<FilmWall>),
    FilmAbout(Box<DetailsScreen>),
    Assistant(Box<DetailsScreen>),
    /// The films that are played one after the other.
    Reel(Box<ListScreen>),
    /// About the box or the software.
    Facts(Box<about::Told>),
    Games(Box<GameWall>),
    /// Files to choose from.
    Disk(Box<disk::Disk>),
    /// Titles to listen to, or stations.
    Music(Box<ListScreen>),
    Pictures(Box<ListScreen>),
    /// One of them.
    Photo(Box<nn_ui::PhotoScreen>),
    Teletext(Box<Reader>),
    /// What to look for in the teletext.
    Search(InputScreen),
    Terminal(Box<TerminalScreen>),
    /// A line for the terminal below.
    Line(InputScreen),
    /// A short word to the viewer.
    Told(DialogScreen),
    /// The order is for yes, the other one for no.
    Ask {
        screen: DialogScreen,
        order: Order,
        other: Option<Box<Order>>,
    },
    /// `id` as the plugin counts; `face` tells it from other menus to the viewer.
    Menu {
        id: u32,
        screen: MenuScreen,
        /// Where the plugin has the items that are shown.
        places: Vec<usize>,
        face: String,
        /// What else can be pressed, and what is said about it.
        keys: Vec<(Key, Answer)>,
        labels: Vec<(Key, String)>,
    },
    Message {
        screen: DialogScreen,
        buttons: Vec<Button>,
        face: String,
        /// How long it stays without a key.
        time: Option<Duration>,
    },
    Input(InputScreen),
    /// Whether to leave the input below without its text.
    Discard(DialogScreen),
    Hint {
        id: u32,
        screen: DialogScreen,
    },
    Panel {
        id: u32,
        screen: Box<PanelScreen>,
    },
    Progress {
        id: u32,
        screen: Box<ProgressScreen>,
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
    zones: Vec<String>,
    lists: Arc<Lists>,
    /// All of the mode that is on; everything else goes by the places here.
    channels: Vec<ChannelId>,
    radio: bool,
    /// What was on last in television and in radio.
    last_of: [Option<ChannelId>; 2],
    /// The bouquet the viewer zaps in.
    home: shelves::Shelf,
    /// What the channel list shows.
    shelf: shelves::Shelf,
    when: shelves::When,
    /// The text about a programme beside the channel list, instead of those to come.
    beside_text: bool,
    /// Each move in the channel list zaps.
    zaps_along: bool,
    radio_picture: Option<PathBuf>,
    current: usize,
    list: ListScreen,
    skin: Rc<Skin>,
    profile: Rc<Profile>,
    /// Of the part that is used, and of the whole screen.
    size: (i32, i32),
    screen: (i32, i32),
    chosen: style::Chosen,
    saver: saver::Saver,
    deck: turntable::Deck,
    radio_glow: glow::Radio,
    pub(crate) texts: Arc<Texts>,
    plugins: Vec<Found>,
    /// From the bottom up.
    layers: Vec<Layer>,
    /// The menus a plugin was started from, for its end.
    kept: Vec<Layer>,
    /// Another program has the display.
    away: Option<away::Away>,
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
    /// So long the plugin wants the keys.
    listens: Option<Instant>,
    /// What the plugin says to clients about its screen.
    view: Option<View>,
    volume: u8,
    step: u8,
    muted: bool,
    standing: marks::Standing,
    seen: reception::Seen,
    logos: crate::logos::Logos,
    /// What the display can show, a bit for each number of the setting.
    video_modes: u32,
    /// The display has a place for a small picture, and the channel that is there.
    can_pip: bool,
    pip: Option<ChannelId>,
    /// The keys clients in the network press.
    classic: Profile,
    drives: drives::DriveState,
    wizard: Option<wizard::Wizard>,
    /// The characters of the display in the front of the box.
    front: Option<usize>,
    /// What the keys do without the changes of the viewer.
    /// Without those the viewer has chosen; `given_keys` while the remote has coloured keys.
    first_keys: Rc<Profile>,
    given_keys: Rc<Profile>,
    binding: Option<usize>,
    /// How often the viewer has pressed a key.
    pressed: u64,
    /// The key that comes is held.
    repeats: bool,
    // --- the running channel ---
    /// How many times a channel was looked for.
    zaps: u64,
    speech: speech::Speech,
    /// That of other transponders.
    reads_guide: bool,
    finder: finder::Finder,
    /// As many has the line of time.
    hours: i64,
    lock: lock::Lock,
    /// Another device gets a channel.
    is_streaming: bool,
    /// Empty where there is none.
    radio_text: nn_text::radiotext::RadioText,
    ads: Option<ad_zap::AdZap>,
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
    shift: shift::Shift,
    /// The timer on its page.
    edited: Option<timer_page::Edited>,
    screenings: Option<series::Screenings>,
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
    /// The marked ones that are played after this one.
    next_films: Vec<PathBuf>,
    others: other_boxes::Others,
    assistant: assistant::Assistant,
    /// The number of a bouquet, while it is typed.
    typed_shelf: usize,
    /// Those on the page about a film.
    edited_films: Vec<PathBuf>,
    /// What is being cut.
    cutting: Option<nn_record::cut::Way>,
    /// The group on the wall it was chosen from.
    last_group: Option<film_wall::Item>,
    hbbtv: hbbtv::Hbbtv,
    wall: games::Games,
    // --- web channels ---
    /// The one that is on.
    stream: Option<streams::Stream>,
    /// The last channel of a tuner.
    before_web: Option<ChannelId>,
    /// The last zap to one that did not come on.
    failed_zap: u64,
    // --- the channel search ---
    config: Option<PathBuf>,
    media: media::Media,
    /// While its pages are open, and what was set there last.
    setup: Option<Box<scan::Setup>>,
    scanning: Option<Box<scan::Scanning>>,
    editor: Option<Box<bouquets::Editor>>,
    update: update::Update,
    net: network::Net,
    web: web::Web,
    volumes: volumes::Volumes,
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
            Self::Shelves { screen, .. } => &mut **screen,
            Self::Info(bar) => &mut **bar,
            Self::Choice { screen, .. }
            | Self::Menu { screen, .. }
            | Self::Page { screen, .. }
            | Self::Form { screen, .. } => screen,
            Self::Events(events) => &mut events.screen,
            Self::Timeline(line) => &mut line.screen,
            Self::About(about) => &mut about.screen,
            Self::Player(bar) => &mut **bar,
            Self::Films(list) => &mut list.screen,
            Self::FilmAbout(screen) | Self::Assistant(screen) => &mut **screen,
            Self::Facts(told) => &mut told.screen,
            Self::Code(screen) => screen.as_mut(),
            Self::Scanning(screen) | Self::Busy(_, screen) => &mut **screen,
            Self::Edit { screen, .. } => &mut **screen,
            Self::FilmWall(wall) => &mut wall.screen,
            Self::Games(wall) => &mut wall.screen,
            Self::Disk(disk) => &mut disk.screen,
            Self::Music(screen) | Self::Pictures(screen) | Self::Reel(screen) => &mut **screen,
            Self::Photo(screen) => &mut **screen,
            Self::Input(screen)
            | Self::Search(screen)
            | Self::Line(screen)
            | Self::Value { screen, .. }
            | Self::Write { screen, .. }
            | Self::Named { screen, .. }
            | Self::Number { screen, .. } => screen,
            Self::Teletext(reader) => &mut **reader,
            Self::Terminal(screen) => &mut **screen,
            Self::Panel { screen, .. } => &mut **screen,
            Self::Progress { screen, .. } => &mut **screen,
            Self::Message { screen, .. }
            | Self::Ask { screen, .. }
            | Self::Discard(screen)
            | Self::Keep(_, screen)
            | Self::Hint { screen, .. }
            | Self::Notice(screen)
            | Self::Told(screen) => screen,
        }
    }

    /// Where text is entered with the keys on the screen.
    fn input(&mut self) -> Option<&mut InputScreen> {
        match self {
            Self::Input(screen)
            | Self::Search(screen)
            | Self::Line(screen)
            | Self::Value { screen, .. }
            | Self::Write { screen, .. }
            | Self::Named { screen, .. } => Some(screen),
            _ => None,
        }
    }

    /// Whether it stands in the place of menus below it.
    fn hides_menus(&self) -> bool {
        matches!(self, Self::Menu { .. } | Self::Choice { .. } | Self::Page { .. } | Self::Form { .. })
    }

    /// Whether the picture behind it gets darker. Not what is looked at together with it, and no short word.
    fn darkens(&self) -> bool {
        !matches!(
            self,
            Self::Channels
                | Self::Shelves { .. }
                | Self::Info(_)
                | Self::Player(_)
                | Self::Photo(_)
                | Self::Teletext(_)
                | Self::Terminal(_)
                | Self::Told(_)
        ) && !self.is_shown_only()
    }

    /// A plugin shows it while it works.
    fn is_shown_only(&self) -> bool {
        matches!(self, Self::Hint { .. } | Self::Panel { .. } | Self::Progress { .. })
    }

    fn is_menu(&self) -> bool {
        matches!(self, Self::Menu { .. })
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
        settings: Settings,
        voices: Voices,
        teletext: Teletext,
    ) -> Self {
        let Look { skin, profile, size, texts } = look;
        let chosen = style::Chosen::of(&settings);
        chosen.apply(&skin);
        let (screen, area) = (size, chosen.area(size));
        let size = (area.w, area.h);
        let logos = crate::logos::Logos::new(crate::logos::folders(&settings));
        let radio = first.and_then(|id| lists.channel(id)).is_some_and(|channel| channel.is_radio());
        let channels = channels_of(&lists, radio);
        let current = first.and_then(|id| channels.iter().position(|c| *c == id)).unwrap_or(0);
        let shelf = shelves::Shelf::default();
        let list = ListScreen::new(skin.clone(), profile.clone(), size, marked::list_look(&settings));
        let sound = Sound::new(&settings);
        let mut state = Self {
            viewing: Viewing::new(&settings),
            large: settings.get(table::BIG_FONTS),
            settings,
            languages: Vec::new(),
            zones: Vec::new(),
            lists,
            channels,
            radio,
            last_of: [None; 2],
            home: shelf.clone(),
            shelf,
            when: Default::default(),
            beside_text: false,
            zaps_along: false,
            radio_picture: None,
            current,
            list,
            skin,
            first_keys: profile.clone(),
            given_keys: profile.clone(),
            profile,
            size,
            screen,
            chosen,
            saver: Default::default(),
            deck: Default::default(),
            radio_glow: Default::default(),
            texts,
            plugins: Vec::new(),
            layers: Vec::new(),
            over: Vec::new(),
            rearranged: false,
            kept: Vec::new(),
            away: None,
            depth: 0,
            asked: false,
            left: None,
            listens: None,
            view: None,
            volume: sound.volume,
            step: sound.step,
            muted: false,
            standing: marks::Standing::default(),
            seen: reception::Seen::default(),
            logos,
            video_modes: 0,
            can_pip: false,
            pip: None,
            pressed: 0,
            repeats: false,
            binding: None,
            drives: drives::DriveState::new(),
            wizard: None,
            front: None,
            classic: Profile::parse(Profile::INFRARED).expect("it is built in"),
            zaps: 0,
            speech: Default::default(),
            reads_guide: false,
            finder: finder::Finder::default(),
            hours: 2,
            lock: lock::Lock::default(),
            is_streaming: false,
            radio_text: Default::default(),
            ads: None,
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
            shift: Default::default(),
            edited: None,
            screenings: None,
            rest: power::Rest::new(),
            film: None,
            films: 0,
            library: Vec::new(),
            found_films: HashSet::new(),
            searching: false,
            last_film: None,
            next_films: Vec::new(),
            others: other_boxes::Others::default(),
            assistant: assistant::Assistant::default(),
            typed_shelf: 0,
            edited_films: Vec::new(),
            cutting: None,
            last_group: None,
            hbbtv: hbbtv::Hbbtv::default(),
            wall: games::Games::default(),
            stream: None,
            before_web: None,
            failed_zap: 0,
            config: None,
            media: Default::default(),
            setup: None,
            scanning: None,
            editor: None,
            update: Default::default(),
            net: Default::default(),
            web: Default::default(),
            volumes: Default::default(),
        };
        state.take_power_options();
        state.set_home(state.first_kind());
        state.fill_list(current);
        state
    }

    /// With the look of now.
    pub(super) fn renew_list(&mut self) {
        let selected = self.listed_now().unwrap_or(self.current);
        let look = marked::list_look(&self.settings);
        self.list = ListScreen::new(self.skin.clone(), self.profile.clone(), self.size, look);
        self.list.set_clock(self.clock());
        self.fill_list(selected);
    }

    /// Other channel lists. Who looks at a channel goes on with it, wherever it is now.
    pub fn set_lists(&mut self, lists: Arc<Lists>, reach: Reach) -> Vec<Effect> {
        let before = std::mem::replace(&mut self.channels, channels_of(&lists, self.radio));
        let selected = self.listed_now();
        self.lists = lists;
        self.logos = crate::logos::Logos::new(crate::logos::folders(&self.settings));
        let place = |at: usize| {
            let id = self.lists.find_moved(*before.get(at)?)?;
            self.channels.iter().position(|other| *other == id)
        };
        for layers in [&mut self.layers, &mut self.kept] {
            // its bouquets are others now
            layers.retain(|layer| !matches!(layer.content, Content::Timeline(_)));
            layers.retain_mut(|layer| {
                let Content::Events(events) = &mut layer.content else { return true };
                place(events.channel).map(|at| events.channel = at).is_some()
            });
        }
        if let Some(pick) = &mut self.pick {
            pick.channel = pick.channel.and_then(place);
        }
        let selected = selected.and_then(place);
        let current = place(self.current).unwrap_or(0);
        let was = before.get(self.current).copied();
        self.current = current;
        self.renew_shelves();
        self.fill_list(selected.unwrap_or(current));
        if let Some(schedule) = &mut self.schedule {
            schedule.set_reach(reach);
        }
        self.renew_editor();
        self.rearranged = true;
        let mut effects = self.guide_shown();
        effects.extend(self.refresh());
        let is_live = self.film.is_none()
            && !self.rest.is_standby
            && !self.has_own_page()
            && !self.is_away()
            && self.scanning.is_none();
        if is_live && self.current() != was {
            if self.channels.is_empty() {
                effects.extend(self.forget_playing());
                effects.push(Effect::LeaveLive);
            }
            effects.extend(self.tune_in_again());
        }
        effects
    }

    /// Of the picture.
    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    pub fn current(&self) -> Option<ChannelId> {
        self.channels.get(self.current).copied()
    }

    pub fn lists(&self) -> &Arc<Lists> {
        &self.lists
    }

    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key)
    }

    fn with(&self, key: &str, values: &[(&str, &dyn std::fmt::Display)]) -> String {
        self.texts.with(key, values)
    }

    /// Named as its file is.
    pub fn language(&self) -> &str {
        self.texts.language()
    }

    pub fn start(&mut self) -> Vec<Effect> {
        let mut effects = vec![Effect::Volume(self.volume)];
        self.rearranged = self.radio;
        effects.extend(self.current().map(|channel| self.zap(channel)).unwrap_or_default());
        effects
    }

    pub fn act(&mut self, action: Action) -> Vec<Effect> {
        let effects = self.react(action);
        self.stay();
        effects
    }

    fn react(&mut self, action: Action) -> Vec<Effect> {
        if action == Action::Command("screenshot".into()) {
            return self.take_screenshot();
        }
        if action == Action::Command("speech".into()) {
            return self.toggle_speech();
        }
        if self.touch(&action) {
            self.stay_awake();
            return self.refresh();
        }
        if let Some(effects) = self.act_on_power(&action) {
            return effects;
        }
        if self.is_away() {
            // these come from clients, as the program has the remote control
            return if action == Action::Back { self.end_program() } else { self.act_on_sound(action) };
        }
        if !matches!(action, Action::VolumeUp | Action::VolumeDown) && self.hide_volume() && action == Action::Back {
            return Vec::new();
        }
        if let Some(effects) = self.act_on_over(&action) {
            return effects;
        }
        if let Some(effects) = self.act_anywhere(&action) {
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
        if let Some(effects) = self.press_in_menu(&action) {
            return effects;
        }
        if let Some(effects) = self.act_in_assistant(&action) {
            return effects;
        }
        if let Some(effects) = self.act_on_move(&action) {
            return effects;
        }
        if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Scanning(_))) {
            return self.act_on_scan(action);
        }
        if let Some(Content::Busy(with, _)) = self.layers.last().map(|layer| &layer.content) {
            return self.act_on_busy(*with, action);
        }
        let Some(layer) = self.layers.last_mut() else { return self.act_live(action) };
        // choosing one plays it here, so the key does not do the same
        if matches!(layer.content, Content::Films(_) | Content::FilmWall(_)) && action == Action::Info {
            return self.command("about");
        }
        let reply = match layer.content {
            Content::Terminal(_) if action == Action::Back => self.back_in_terminal(),
            _ => layer.content.screen(&mut self.list).on_action(action.clone()),
        };
        self.reply(reply, action)
    }

    /// Does what the topmost screen has answered to the action.
    fn reply(&mut self, reply: Reply, action: Action) -> Vec<Effect> {
        let Some(layer) = self.layers.last() else { return Vec::new() };
        match reply {
            Reply::Handled => {
                match layer.content {
                    Content::Channels => {
                        self.fill_rows();
                        let mut effects = self.zap_along();
                        effects.push(Effect::Draw);
                        return effects;
                    }
                    Content::Events(_) => self.events_moved(),
                    Content::Timeline(_) => self.timeline_moved(),
                    Content::Films(_) => self.films_moved(),
                    Content::FilmWall(_) => self.film_wall_moved(),
                    _ => {}
                }
                let mut effects = self.keep_keyboard();
                effects.push(Effect::Draw);
                effects
            }
            Reply::Close => self.leave(),
            Reply::Chosen(index) => self.choose(index),
            Reply::Options => self.show_options(),
            Reply::Run(name) => self.command(&name),
            Reply::Ignored => match (&layer.content, action) {
                (Content::Channels | Content::Games(_), Action::Info) => self.command("about"),
                (Content::Channels, Action::PlayPause) => self.turn_pip_marked(),
                (Content::Channels, Action::Stop) => self.stop_marked(),
                (Content::Channels, Action::Mute) if self.settings.get(table::CHANNELLIST_NEW_ZAP_MODE) != 0 => {
                    self.turn_zapping()
                }
                (Content::Channels, Action::Left) => self.turn_shelf(-1),
                (Content::Channels, Action::Right) => self.turn_shelf(1),
                (Content::Channels, Action::Digit(digit)) => {
                    if self.settings.get(table::SMS_CHANNEL) {
                        return self.jump_to_letter(digit);
                    }
                    let mut effects = self.pop();
                    effects.extend(self.act_live(Action::Digit(digit)));
                    effects
                }
                // the keys that need no command on the screen
                (Content::Channels | Content::Shelves { .. }, Action::Command(name)) => self.command(&name),
                (Content::Films(_), Action::Digit(digit)) if self.settings.get(table::SMS_MOVIE) => {
                    self.film_with_letter(digit)
                }
                (Content::Shelves { .. }, Action::Digit(digit)) => self.type_shelf(digit),
                (Content::Shelves { .. }, Action::Left) => self.turn_kind(-1),
                (Content::Shelves { .. }, Action::Right) => self.turn_kind(1),
                (Content::Events(_) | Content::About(_), Action::Left) => self.turn_page(-1),
                (Content::Timeline(_), Action::Left) => self.step_in_timeline(-1),
                (Content::Timeline(_), Action::Right) => self.step_in_timeline(1),
                (Content::Timeline(_), Action::SeekBack) => self.turn_day(-1),
                (Content::Timeline(_), Action::SeekForward) => self.turn_day(1),
                (Content::Events(_) | Content::Timeline(_), Action::Command(name)) if name == "epg" => {
                    self.turn_guide()
                }
                (Content::Timeline(_), Action::Info) => self.command("about"),
                (Content::Events(_) | Content::About(_), Action::Right) => self.turn_page(1),
                (Content::Page { .. }, Action::Left) => self.step_value(-1),
                (Content::Page { .. }, Action::Right) => self.step_value(1),
                (Content::Choice { .. } | Content::Menu { .. } | Content::Facts(_), Action::Left) => {
                    self.leave_by_left()
                }
                (Content::Form { .. }, Action::Left) => self.step_form(-1),
                (Content::Form { .. }, Action::Right) => self.step_form(1),
                (Content::Edit { .. }, Action::Left) => self.turn_bouquet(-1),
                (Content::Edit { .. }, Action::Right) => self.turn_bouquet(1),
                (Content::Edit { .. }, Action::PlayPause) => self.edit_command("hide"),
                (Content::Films(_), Action::PlayPause) => self.command("mark"),
                (
                    Content::Page { .. } | Content::Form { .. } | Content::Choice { .. } | Content::Games(_),
                    Action::MainMenu,
                ) => {
                    let mut effects = self.end_wizard();
                    effects.extend(self.leave_form().unwrap_or_else(|| self.close_menus()));
                    effects
                }
                (Content::Disk(_), action) => self.act_on_disk(action),
                (Content::Music(_), action) => self.act_on_music(action),
                (Content::Pictures(_), action) => self.act_on_gallery(action),
                (Content::Photo(_), action) => self.act_on_photo(action),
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
            Action::Digit(0) => self.zap_back(),
            Action::Digit(digit) => self.type_digit(digit),
            // the rest would lie on the screens of a plugin
            Action::Confirm if self.depth == 0 => self.show_channels(),
            Action::Context if self.depth == 0 => self.show_quick(),
            Action::MainMenu if self.depth == 0 => self.show_main(),
            Action::PlayPause if self.depth == 0 => self.hold_live(),
            Action::SeekBack if self.depth == 0 => self.go_back_in_time(),
            Action::SeekForward => self.catch_up().unwrap_or_default(),
            Action::Stop if self.depth == 0 => self.catch_up().unwrap_or_else(|| self.show_recordings()),
            Action::Command(name) if self.depth == 0 => self.command(&name),
            _ => self.act_on_sound(action),
        }
    }

    /// To the channel that was on before.
    fn zap_back(&mut self) -> Vec<Effect> {
        let before = self.history.previous();
        before.map(|(id, _)| self.zap_to_channel(id)).unwrap_or_default()
    }

    fn act_on_sound(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::VolumeUp | Action::VolumeDown => self.change_volume(action == Action::VolumeUp),
            Action::Mute if self.tv_has_volume() => vec![Effect::TvVolume(0)],
            Action::Mute => {
                self.muted = !self.muted;
                vec![Effect::Mute(self.muted)]
            }
            _ => Vec::new(),
        }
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
            Some(Content::Terminal(_)) => return self.abort(),
            Some(Content::Edit { .. }) => return self.leave_editor(),
            Some(Content::Form { .. }) => return self.leave_form().unwrap_or_else(|| self.pop()),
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
            Content::Channels => self.choose_listed(index),
            Content::Shelves { .. } => self.choose_shelf(index),
            Content::Choice { .. } => self.order(index),
            Content::Page { .. } => self.choose_on_page(index),
            Content::Value { screen, setting } => {
                let (setting, text) = (*setting, screen.text());
                self.take_typed(setting, &text)
            }
            Content::Form { .. } => self.choose_on_form(index),
            Content::Number { screen, place, takes } => {
                let (place, takes, text) = (*place, takes.clone(), screen.text());
                self.take_number(place, &takes, &text)
            }
            Content::Edit { .. } => self.choose_edited(index),
            Content::Named { screen, named } => {
                let (named, text) = (*named, screen.text());
                self.take_name(named, &text)
            }
            Content::Keep(what, _) => {
                let what = *what;
                let effects = self.pop();
                match (index, what) {
                    (0 | 1, Keeps::Bouquets) => self.end_editor(index == 0),
                    (0 | 1, Keeps::Addresses) => self.end_addresses(index == 0),
                    (0 | 1, Keeps::Web) => self.end_web(index == 0),
                    (0 | 1, Keeps::Timer) => self.end_timer(index == 0),
                    _ => effects,
                }
            }
            Content::Write { screen, words } => {
                let (words, text) = (words.clone(), screen.text());
                self.take_words(words, text)
            }
            Content::Events(_) => self.show_selected(index),
            Content::Timeline(_) => self.choose_in_timeline(),
            Content::Films(_) => self.choose_film(),
            Content::FilmWall(_) => self.choose_on_film_wall(),
            Content::Games(_) => self.start_tile(index),
            Content::Disk(_) => self.choose_on_disk(index),
            Content::Music(_) => self.choose_title(index),
            Content::Pictures(_) => self.show_photo(index, false),
            Content::Reel(_) => self.play_from_reel(index),
            // it stays until the plugin closes it, as its action may take some time
            Content::Menu { places, .. } => {
                let item = places[index];
                self.answer(Answer::Item(item), true)
            }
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
            Content::Line(input) => {
                let text = input.text();
                self.send_line(&text)
            }
            Content::Told(_) => self.pop(),
            Content::Ask { order, other, .. } => {
                let order = if index == 0 { Some(order) } else { other.as_deref().filter(|_| index == 1) }.cloned();
                let mut effects = self.pop();
                if let Some(order) = order {
                    effects.extend(self.follow(order, index));
                }
                effects
            }
            Content::Hint { .. }
            | Content::Panel { .. }
            | Content::Progress { .. }
            | Content::Info(_)
            | Content::Player(_)
            | Content::About(_)
            | Content::FilmAbout(_)
            | Content::Assistant(_)
            | Content::Facts(_)
            | Content::Scanning(_)
            | Content::Busy(..)
            | Content::Photo(_)
            | Content::Code(_)
            | Content::Terminal(_)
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
        if self.depth == 0 && self.stream.as_ref().is_some_and(streams::Stream::is_looked_for) {
            effects.extend(self.give_up(""));
        }
        effects
    }

    /// A short word to the viewer, over what is there.
    pub fn tell(&mut self, text: &str) -> Vec<Effect> {
        let answer = Choice::new(self.text("messagebox.ok")).leaving();
        let screen = self.dialog(self.text("messagebox.info"), text, vec![answer], 0);
        self.push(Content::Told(screen))
    }

    /// Nothing covers the picture.
    pub fn is_bare(&self) -> bool {
        self.layers.is_empty() && self.over.is_empty() && !self.has_page() && !self.is_away()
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
            Some(Content::Form { form, .. }) if form.is_of_tuners() && !self.has_tuner_forms() => {
                effects.push(Effect::Scan(scan::ScanOrder::Save));
            }
            // the device waits for an answer
            Some(Content::Write { words: setup::Words::Pin, .. }) => {
                effects.push(Effect::PairingAnswer(crate::network::Answer::Pin(None)));
            }
            Some(Content::Scanning(_)) => self.scanning = None,
            Some(Content::Shelves { before, .. }) => self.put_shelf_back(before),
            _ => {}
        }
        effects.extend(self.left_media());
        effects
    }

    /// What it takes to show the layers as they are now.
    pub fn refresh(&mut self) -> Vec<Effect> {
        match (self.rearranged, self.is_bare()) {
            (false, _) => Vec::new(),
            (true, false) => vec![Effect::Draw],
            (true, true) => {
                if self.backdrop().is_some() {
                    return vec![Effect::Draw];
                }
                self.rearranged = false;
                vec![Effect::Clear]
            }
        }
    }

    /// Nothing of what was drawn is there any more.
    pub fn screen_cleared(&mut self) {
        self.rearranged = true;
    }

    /// Draws what changed since the last time.
    pub fn draw(&mut self, canvas: &mut Canvas) {
        if self.draw_saver(canvas) || self.draw_deck(canvas) || self.draw_glow(canvas) {
            return;
        }
        self.draw_layers(canvas);
        self.draw_behind_wizard(canvas);
    }

    fn draw_layers(&mut self, canvas: &mut Canvas) {
        let cover = self.cover_beside();
        if !self.shows_clock() {
            // it would stay away below whatever is on top
            self.skin.colon_off.set(false);
        }
        // what lies over a screen that draws itself again would be spoilt
        let is_new = std::mem::take(&mut self.rearranged) || !self.over.is_empty();
        if !is_new && self.layers.is_empty() && self.backdrop().is_none() {
            return self.draw_marks(canvas, true);
        }
        let has_backdrop = self.backdrop().is_some();
        if let Some(Content::Info(bar)) = self.layers.last_mut().map(|layer| &mut layer.content)
            && let Some(places) = bar.set_over_picture(has_backdrop)
            && !is_new
        {
            for place in places {
                canvas.clipped(place, |canvas| {
                    canvas.fill(place, 0);
                    self.draw_radio_picture(canvas);
                });
            }
        }
        if !is_new && !self.is_marked() {
            if let Some(layer) = self.layers.last_mut() {
                let is_bare = matches!(&layer.content, Content::Music(screen) if screen.is_video_stale());
                layer.content.screen(&mut self.list).draw(canvas);
                if matches!(layer.content, Content::Music(_)) {
                    Self::draw_beside(&mut self.deck, canvas, cover.as_ref(), is_bare);
                }
            }
            return;
        }
        canvas.fill(canvas.bounds(), 0);
        self.draw_radio_picture(canvas);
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
            if matches!(layer.content, Content::Music(_)) {
                Self::draw_beside(&mut self.deck, canvas, cover.as_ref(), true);
            }
        }
        if let Some(over) = self.over.last_mut() {
            over.screen.invalidate();
            over.screen.draw(canvas);
        }
        self.draw_area(canvas);
        self.draw_marks(canvas, false);
    }

    fn menu(&self, title: &str, icon: &str, items: Vec<MenuItem>, selected: usize) -> MenuScreen {
        let items = self.with_switches(items);
        let data = MenuData { title: title.into(), icon: icon.into(), items, selected, foot: Vec::new() };
        MenuScreen::new(self.skin.clone(), self.profile.clone(), self.size, data)
    }

    fn dialog(&self, title: &str, text: &str, choices: Vec<Choice>, selected: usize) -> DialogScreen {
        DialogScreen::message(self.skin.clone(), &self.profile, self.size, title, text, choices, selected)
    }

    #[cfg(test)]
    pub(crate) fn top(&self) -> Option<&Content> {
        self.layers.last().map(|l| &l.content)
    }

    /// What a script has asked for is on the screen.
    pub(crate) fn asks(&self) -> bool {
        self.asked
    }

    fn change_volume(&mut self, up: bool) -> Vec<Effect> {
        if self.tv_has_volume() {
            return vec![Effect::TvVolume(if up { 1 } else { -1 })];
        }
        self.show_volume();
        let step = self.step;
        self.volume = if up { self.volume.saturating_add(step).min(100) } else { self.volume.saturating_sub(step) };
        let unmute = std::mem::take(&mut self.muted).then_some(Effect::Mute(false));
        unmute.into_iter().chain([Effect::Volume(self.volume)]).collect()
    }

    fn step(&mut self, by: isize) -> Vec<Effect> {
        if self.channels.is_empty() {
            return Vec::new();
        }
        let (bouquet, at) = self.next_to(self.current, by);
        if !self.can_zap(self.channels[at]) {
            return self.show_history();
        }
        self.home.open = bouquet;
        self.zap_to(at)
    }

    fn beside(&self, at: usize, by: isize) -> usize {
        self.next_to(at, by).1
    }

    fn zap_to(&mut self, index: usize) -> Vec<Effect> {
        if self.rest.is_standby && index < self.channels.len() {
            self.mark(index);
            return self.wake(true);
        }
        if let Some(channel) = self.channels.get(index).copied().filter(|_| self.is_elsewhere()) {
            return self.after_program(Later::Zap(channel)).unwrap_or_default();
        }
        let plays = !self.has_lost_stream() && self.film.is_none() && !self.has_own_page() && self.scanning.is_none();
        let plays = plays && !self.media.is_tv_gone;
        self.close_scan_window();
        // from a film it is the way back
        if index >= self.channels.len() {
            return Vec::new();
        }
        if index == self.current && plays {
            return self.offer_info();
        }
        self.mark(index);
        self.zap(self.channels[index])
    }

    /// It is the one that is on.
    fn mark(&mut self, index: usize) {
        let old = std::mem::replace(&mut self.current, index);
        self.go_home();
        for (at, channel) in self.shelf.clone().channels().iter().enumerate() {
            if [old, index].contains(channel) {
                let row = self.row(*channel);
                self.list.set_row(at, row);
            }
        }
        self.renew_editor();
    }

    fn zap(&mut self, channel: ChannelId) -> Vec<Effect> {
        let mut effects = self.end_film();
        effects.extend(self.tune_in(channel));
        effects
    }

    /// Live TV, with nothing else that plays.
    fn tune_in(&mut self, channel: ChannelId) -> Vec<Effect> {
        let gone = self.end_media();
        let page = self.drop_page("the channel or the mode changed");
        self.zaps += 1;
        let ended = self.forget_playing();
        let closed = self.forget_teletext();
        self.pick = None;
        self.history.store(channel, self.radio, Instant::now());
        let mut effects = gone;
        effects.extend(page);
        effects.extend(ended);
        effects.extend(self.bring_on(channel));
        effects.extend(closed);
        effects.extend(self.offer_info());
        effects
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod film_tool_tests;
#[cfg(test)]
mod power_tests;

#[cfg(test)]
mod bouquet_tests;

#[cfg(test)]
mod key_menu_tests;
#[cfg(test)]
mod manage_tests;
#[cfg(test)]
mod mark_tests;
#[cfg(test)]
mod network_tests;
#[cfg(test)]
mod update_tests;
#[cfg(test)]
mod volume_tests;
#[cfg(test)]
mod web_tests;

#[cfg(test)]
mod menu_tests;

#[cfg(test)]
mod hbbtv_tests;

#[cfg(test)]
mod away_tests;

#[cfg(test)]
mod cast_tests;
#[cfg(test)]
mod display_tests;
#[cfg(test)]
mod drive_tests;
#[cfg(test)]
mod film_wall_tests;
#[cfg(test)]
mod game_tests;
#[cfg(test)]
mod guide_scan_tests;
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod option_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod shelf_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod wizard_tests;

#[cfg(test)]
mod shift_tests;
#[cfg(test)]
mod timer_tests;
#[cfg(test)]
mod tuner_tests;

#[cfg(test)]
mod terminal_tests;
