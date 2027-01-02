//! The menus of the program itself, and choosing a channel in the infobar.

use super::ad_zap::AdOrder;
use super::manage::{ManageOrder, ThemeOrder};
use super::pip::PipOrder;
use super::timer_page::Picks;
use super::{Content, Effect, Exit, State};
use crate::films;
use crate::plugins::Found;
use nn_config::table;
use nn_dvb::ChannelId;
use nn_dvb::ait::App;
use nn_dvb::psi::Subtitle;
use nn_epg::{Entry, NowNext};
use nn_script::{Key, Kind};
use nn_text::teletext;
use nn_timer::NewTimer;
use nn_ui::{Action, Colour, Command, MenuItem, Shortcut};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What an entry of a menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    Quick,
    Power,
    /// The sizes of a group of texts.
    DefaultSizes(&'static str),
    /// The setting gets this number.
    Set(&'static nn_config::Setting, i64),
    /// The same for the key of a text.
    SetText(String, String),
    Events,
    Timeline,
    About,
    Sounds,
    /// The track with this PID.
    Sound(u16),
    /// How loud the track is made.
    Find(super::finder::FindOrder),
    /// Something about the way back from the advertisements.
    Ads(super::ad_zap::AdOrder),
    Loudness,
    MakeLoud(u8),
    ForgetLoudness,
    /// The setting for the display; tried first.
    TryVideoMode(i64),
    KeepVideoMode(i64),
    /// Back to the one that is set.
    OldVideoMode,
    History,
    Zap(ChannelId),
    Teletext,
    /// Something on the page of the teletext.
    Page(teletext::Action),
    Search,
    /// A page of settings.
    Show(&'static super::pages::Page),
    /// The running channel becomes a favourite.
    Favourite,
    /// Those of one kind.
    PluginsOf(Kind),
    /// The menu of a coloured key.
    Key(usize, super::own_menus::KeyOrder),
    Bind(super::bindings::BindOrder),
    Drive(super::drives::DriveOrder),
    /// All times windows stay open are those of the beginning.
    OldTimes,
    /// Takes the channel lists that came with the program.
    InitialChannels,
    Subtitles,
    Subtitle(Option<Subtitle>),
    Apps,
    App(App),
    Plugins,
    Games,
    /// By the name of its files.
    Plugin(String),
    /// Of the menu below.
    PluginKey(nn_script::Key),
    /// A command of the screen below.
    Command(String),
    /// The channel that is on; true even if it is recorded already.
    Record(bool),
    /// The one that is marked in the channel list.
    RecordMarked,
    /// Holds live TV, or lets it go on.
    Hold,
    BackInTime,
    Pip(super::pip::PipOrder),
    /// The timeshift becomes a recording; true with all of it.
    KeepShift(bool),
    StopRecording(u32),
    StopRadio(u32),
    /// True without a question.
    StopAll(bool),
    Timers,
    Timer(u32),
    /// Something with the other boxes at home.
    Other(super::other_boxes::OtherOrder),
    Assistant(super::assistant::AssistantOrder),
    NewTimer,
    EditTimer(u32),
    /// The one on its page.
    SaveTimer,
    /// After all questions but the one about conflicts.
    PlanRecording(ChannelId, Box<Entry>),
    /// A broadcast of the programme to be recorded, by its place.
    Screening(usize),
    /// The rule with this id; the second after a question.
    EndSeries(String),
    EndSeriesNow(String),
    AddTimer(Box<NewTimer>),
    /// True: the viewer was asked.
    DeleteTimer(u32),
    /// As the viewer wants it in the list of the timers.
    RemoveTimer(u32),
    Programme(ChannelId, Box<Entry>),
    Films,
    /// From this place on.
    Film(PathBuf, Duration),
    DeleteFilm(PathBuf),
    /// Something with the films of the list.
    OfFilms(super::film_tools::FilmsOrder),
    Write(super::setup::Words),
    /// Something of the media libraries.
    Online(Box<crate::online::Hit>),
    KeepOnline(Box<(ChannelId, Entry, crate::online::Hit)>),
    /// Something about the films, the music and the pictures of the viewer.
    Media(super::media::MediaOrder),
    // --- of the film that is on ---
    LeaveFilm,
    FilmSound(i32),
    FilmSubtitles(Option<i32>),
    FilmTitle(i32),
    GoTo(Duration),
    AddMark,
    Here(super::player::Here),
    // --- standby and off ---
    Standby,
    SleepTimer,
    /// The remote control; true after a question.
    Lock(bool),
    /// In so many minutes, None for never.
    Sleep(Option<i64>),
    ShutDown,
    /// True: the viewer was asked.
    Exit(Exit, bool),
    // --- service ---
    ReloadLists,
    /// The pages of the channel search.
    Scan,
    /// The setup of the tuners.
    Tuners,
    Put(super::setup::Place, i64),
    /// A page.
    Open(super::setup::Form),
    StartScan(super::scan::What),
    AbortScan,
    TestSignal(nn_dvb::sources::Kind),
    /// Turns the dish by hand.
    Finder,
    Dish(super::dish::DishOrder),
    Bouquets,
    /// Television or radio, the one that is not on.
    Radio,
    /// Choosing a channel: the bouquets or the channels of one.
    PickBouquet(Picks, Option<usize>),
    AddToBouquet(ChannelId, String),
    ForgetHistory,
    PickChannel(Picks, ChannelId),
    /// In the bouquet editor, after a question.
    Remove(super::bouquets::Removal),
    /// All, or those that are gone; the second is true once the viewer was asked.
    DeleteChannels(bool, bool),
    // --- update of the software ---
    OnlineImages,
    LocalImage,
    Slots,
    Image(Box<crate::update::Image>),
    LoadImage(Box<crate::update::Image>),
    ChooseSlot(crate::update::Zip),
    StartSlot {
        slot: u32,
        own: bool,
    },
    WriteSlot {
        zip: crate::update::Zip,
        slot: u32,
        own: bool,
    },
    AskToBoot(crate::update::Zip, u32),
    /// The viewer was asked.
    UpdateNow(crate::update::Job),
    Net(super::network::NetOrder),
    /// Lists of web channels or guides.
    Source(nn_config::lists::Sources, super::sources::SourceOrder),
    /// A password for the setting with this key; and its name.
    Password(&'static str, &'static str),
    // --- a directory or a file ---
    Browse(super::browse::Aim, PathBuf),
    Picked(super::browse::Aim, PathBuf),
    Type(&'static nn_config::Setting),
    ReloadPlugins,
    Theme(ThemeOrder),
    SaveTheme,
    Manage(ManageOrder),
    /// What is known about the box or about the software.
    Tell(super::about::Kind),
}

/// A channel looked at in the infobar while another one is on.
pub(crate) struct Pick {
    /// None for a number nobody has.
    pub channel: Option<usize>,
    /// The number as far as it is typed.
    pub typed: Option<u32>,
    /// How many programmes after the running one.
    pub later: usize,
}

impl Pick {
    /// How long the infobar waits for a key once channels are looked at.
    const TIME: Duration = Duration::from_secs(15);
}

pub(super) fn colour(name: &str) -> Option<Colour> {
    [Colour::Red, Colour::Green, Colour::Yellow, Colour::Blue].into_iter().find(|c| c.name() == name)
}

/// A plugin in a menu.
pub(super) fn plugin_item(plugin: &Found) -> MenuItem {
    let colour = match plugin.about.key {
        Some(Key::Red) => Some(Colour::Red),
        Some(Key::Green) => Some(Colour::Green),
        Some(Key::Yellow) => Some(Colour::Yellow),
        Some(Key::Blue) => Some(Colour::Blue),
        _ => None,
    };
    let hint = plugin.about.description.clone();
    let icon = plugin.icon(Path::new(crate::plugins::ICONS));
    let picture = icon.map_or_else(|| "hint_plugin".into(), |path| path.display().to_string());
    MenuItem { hint, picture, key: colour.map(Shortcut::Colour), ..MenuItem::entry(plugin.about.name.clone()) }
}

pub(super) fn plugin_entry(plugin: &Found) -> (MenuItem, Option<Order>) {
    (plugin_item(plugin), Some(Order::Plugin(plugin.stem.clone())))
}

/// Digits for the first nine that are no lines.
pub(super) fn number(entries: &mut [(MenuItem, Option<Order>)]) {
    let line = MenuItem::separator();
    for (at, (item, _)) in entries.iter_mut().filter(|(item, _)| *item != line).take(9).enumerate() {
        item.key.get_or_insert(Shortcut::Digit(at as u8 + 1));
    }
}

impl State {
    // --- menus ---

    pub(super) fn show_choice(
        &mut self,
        title: &str,
        entries: Vec<(MenuItem, Option<Order>)>,
        selected: usize,
    ) -> Vec<Effect> {
        let item = |(item, order): (MenuItem, Option<Order>)| (MenuItem { disabled: order.is_none(), ..item }, order);
        let (items, orders) = entries.into_iter().map(item).unzip();
        let screen = self.menu(title, "", items, selected);
        self.push(Content::Choice { screen, orders })
    }

    /// Blue opens it, so the main menu need not.
    pub(super) fn quick_has_key(&self) -> bool {
        self.profile.key_for(&nn_ui::Action::Command("blue".into())).is_some()
    }

    /// What is a key away in the main menu is not in it: it fits on the screen without scrolling.
    pub(super) fn show_quick(&mut self) -> Vec<Effect> {
        let entry = |key: &str, order| (MenuItem::entry(self.text(key)), Some(order));
        let mut text = entry("web.key.text", Order::Teletext);
        text.1.take_if(|_| !self.has_teletext());
        let mut apps = entry("infoviewer.hbbtv", Order::Apps);
        apps.1.take_if(|_| !self.has_apps());
        let hold = if self.is_held() { "mpkey.play" } else { "mpkey.pause" };
        let line = || (MenuItem::separator(), None);
        let mut entries = vec![
            entry("eventlist.name", Order::Events),
            entry("EPGMenu.epgplus", Order::Timeline),
            entry("EPGMenu.eventinfo", Order::About),
            entry("eventfinder.head", Order::Find(super::finder::FindOrder::Open)),
            line(),
            entry("AUDIOSelectMenue.head", Order::Sounds),
            entry("subtitles.head", Order::Subtitles),
            text,
            apps,
        ];
        if self.pip_fits() {
            entries.push(entry("pip.title", Order::Pip(PipOrder::Turn)));
            if self.pip().is_some() {
                entries.push(entry("pip.swap", Order::Pip(PipOrder::Swap)));
            }
        }
        entries.extend([line(), entry(hold, Order::Hold)]);
        if self.has_tape() {
            entries.push(entry("extra.key_timeshift_back", Order::BackInTime));
        }
        entries.extend([
            entry("recordingmenu.multimenu.rec_akt", Order::Record(false)),
            line(),
            entry("channellist.history", Order::History),
        ]);
        entries.extend(self.function("12"));
        entries.push(entry("adzap", Order::Ads(if self.ads.is_some() { AdOrder::End } else { AdOrder::Open })));
        entries.extend(self.function("35"));
        entries.push(line());
        entries.extend(self.function("19"));
        entries.push(entry("plugins.title", Order::Plugins));
        number(&mut entries);
        let title = self.text("quick.title").to_owned();
        self.show_choice(&title, entries, 0)
    }

    pub(super) fn show_plugins(&mut self) -> Vec<Effect> {
        let listed = self.plugins.iter().filter(|p| !p.about.hide && p.is_listed() && p.about.kind != Kind::Game);
        let entries = listed.map(plugin_entry).collect();
        self.show_list("plugins.title", entries, "plugins.none", 0)
    }

    fn show_plugins_of(&mut self, kind: Kind) -> Vec<Effect> {
        let title = match kind {
            Kind::Script => "mainmenu.scripts",
            Kind::Tool => "mainmenu.tools",
            _ => "mainmenu.lua",
        };
        self.show_list(title, self.plugins_of_kind(&[kind]), "plugins.none", 0)
    }

    /// The entries, or a text that there are none.
    pub(super) fn show_list(
        &mut self,
        title: &str,
        mut entries: Vec<(MenuItem, Option<Order>)>,
        none: &str,
        selected: usize,
    ) -> Vec<Effect> {
        number(&mut entries);
        if entries.is_empty() {
            entries.push((MenuItem::entry(self.text(none)), None));
        }
        let title = self.text(title).to_owned();
        self.show_choice(&title, entries, selected)
    }

    pub(super) fn show_sounds(&mut self) -> Vec<Effect> {
        if self.stream.is_some() {
            return self.show_film_sounds();
        }
        let sounds = self.sounds();
        let selected = sounds.iter().position(|(pid, _)| Some(*pid) == self.sound()).unwrap_or(0);
        let entry = |(pid, name)| (MenuItem::entry(name), Some(Order::Sound(pid)));
        let entries = sounds.into_iter().map(entry).chain(self.loudness_entry()).collect();
        self.show_list("AUDIOSelectMenue.head", entries, "infoviewer.notavailable", selected)
    }

    /// The channels seen last, but for the one that is on.
    pub(super) fn show_history(&mut self) -> Vec<Effect> {
        let current = self.current();
        let seen = self.history.iter().map(|(id, _)| id).filter(|id| Some(*id) != current);
        let entry = |id: ChannelId| {
            let name = self.lists.channel(id)?.display_name();
            let order = self.is_known(id).then_some(Order::Zap(id));
            Some((MenuItem { value: self.on_air(id).0, ..MenuItem::entry(name) }, order))
        };
        let mut entries: Vec<_> = seen.filter_map(entry).collect();
        if !entries.is_empty() {
            entries.push((MenuItem::separator(), None));
            entries.push((MenuItem::entry(self.text("channellist.history_clear")), Some(Order::ForgetHistory)));
        }
        self.show_list("channellist.history", entries, "channellist.history_empty", 0)
    }

    /// The commands of the topmost screen.
    pub(super) fn show_options(&mut self) -> Vec<Effect> {
        if let Some(Content::Channels) = self.layers.last().map(|layer| &layer.content) {
            // some go by the marked channel
            self.name_list();
        }
        let commands = match self.layers.last().map(|l| &l.content) {
            Some(Content::Channels) => self.list.commands(),
            Some(Content::Shelves { screen, .. }) => screen.commands(),
            Some(Content::Edit { screen, .. }) => screen.commands(),
            Some(Content::Events(events)) => events.screen.commands(),
            Some(Content::Timeline(line)) => line.screen.commands(),
            Some(Content::Films(list)) => list.screen.commands(),
            Some(Content::FilmWall(wall)) => wall.screen.commands(),
            Some(Content::Games(wall)) => wall.screen.commands(),
            Some(Content::Disk(disk)) => disk.screen.commands(),
            Some(Content::Music(screen) | Content::Pictures(screen) | Content::Reel(screen)) => screen.commands(),
            Some(Content::About(about)) => about.screen.commands(),
            Some(Content::Assistant(screen)) => screen.commands(),
            Some(Content::Teletext(_)) => return self.show_teletext_menu(0),
            Some(Content::Terminal(_)) => return self.show_terminal_menu(),
            _ => return Vec::new(),
        };
        let entry = |c: &Command| {
            let item = MenuItem { key: c.colour.map(Shortcut::Colour), ..MenuItem::entry(c.label.clone()) };
            (item, Some(Order::Command(c.name.clone())))
        };
        let series = self.series_command();
        let entries = commands.iter().chain(&series).map(entry).collect();
        let title = self.text("action.options").to_owned();
        self.show_choice(&title, entries, 0)
    }

    pub(super) fn order(&mut self, index: usize) -> Vec<Effect> {
        let Some(Content::Choice { orders, .. }) = self.layers.last().map(|l| &l.content) else { return Vec::new() };
        match orders.get(index).cloned().flatten() {
            Some(order) => self.obey(order, index),
            None => self.pop(),
        }
    }

    /// An entry of a menu was chosen; `index` is its place.
    pub(super) fn obey(&mut self, order: Order, index: usize) -> Vec<Effect> {
        match order {
            // its orders are for the film, not for the menu below
            Order::Quick if self.film.is_some() => {
                let mut effects = self.close_menus();
                effects.extend(self.show_film_menu());
                return effects;
            }
            Order::Quick => return self.show_quick(),
            Order::Power => return self.show_power(),
            Order::Set(setting, number) => {
                let mut effects = self.pop();
                effects.extend(self.set_number(setting, number));
                return effects;
            }
            Order::SetText(key, text) => {
                let mut effects = self.pop();
                effects.extend(self.set_text(&key, &text));
                return effects;
            }
            // these open above the menu
            Order::Events => return self.show_events(self.current),
            Order::Timeline => return self.show_timeline(),
            Order::About => return self.show_running(self.current),
            Order::Sounds => return self.show_sounds(),
            Order::Ads(order) if !matches!(order, AdOrder::Start(_) | AdOrder::End) => return self.ad_order(order),
            Order::Find(order) => return self.find_order(order),
            Order::OfFilms(order) => {
                use super::film_tools::FilmsOrder;
                // what is gone from the list is not to be seen in it
                let mut effects = if matches!(order, FilmsOrder::Edit(_)) { self.pop() } else { Vec::new() };
                effects.extend(self.films_order(order));
                return effects;
            }
            Order::Write(words) => {
                let mut effects = self.pop();
                effects.extend(self.write(words));
                return effects;
            }
            Order::Online(hit) => {
                // after the film the viewer is where he looked for it
                let mut effects = self.pop();
                effects.extend(self.play_online(&hit));
                return effects;
            }
            Order::KeepOnline(what) => {
                let (channel, entry, hit) = *what;
                let mut effects = self.pop();
                effects.extend(self.keep_online(channel, &entry, &hit, false));
                return effects;
            }
            Order::Loudness => return self.show_loudness(),
            Order::MakeLoud(percent) => return self.make_loud(percent),
            Order::ForgetLoudness => return self.forget_loudness(),
            Order::TryVideoMode(mode) => return self.try_video_mode(mode),
            Order::History => return self.show_history(),
            Order::Plugins => return self.show_plugins(),
            Order::Games => return self.show_games(),
            Order::Plugin(name) => return self.start_from_menu(&name),
            Order::Subtitles => return self.show_subtitles(),
            Order::Show(page) => return self.show_page(page),
            Order::PluginsOf(kind) => return self.show_plugins_of(kind),
            Order::Key(at, order) => return self.key_order(at, order),
            Order::Bind(order) => return self.bind_order(order),
            Order::Drive(order) => return self.drive_order(order),
            Order::Timers => return self.show_timers(),
            Order::Timer(id) => return self.show_timer(id),
            Order::Other(order) => return self.other_order(order),
            Order::Assistant(order) => return self.assistant_order(order),
            Order::NewTimer => return self.new_timer(),
            Order::EditTimer(id) => return self.edit_timer(id),
            Order::SaveTimer => return self.save_timer(),
            Order::Screening(at) => return self.turn_screening(at),
            Order::EndSeries(id) => return self.ask_to_end_series(id),
            Order::RemoveTimer(id) => {
                let mut effects = self.pop();
                effects.extend(self.delete_timer(id, false));
                return effects;
            }
            Order::Programme(channel, entry) => return self.show_about(channel, *entry),
            Order::ReloadLists => return vec![Effect::ReloadLists],
            Order::Scan => return self.show_scan(),
            Order::Tuners => return self.show_tuners(),
            Order::Bouquets => return self.show_editor(),
            Order::PickBouquet(picks, at) => return self.pick_bouquet(picks, at),
            Order::PickChannel(picks, id) => return self.pick_channel(picks, id),
            Order::DefaultSizes(group) => return self.reset_sizes(group),
            Order::Open(form) => return self.show_form(form),
            Order::DeleteChannels(gone_only, sure) => return self.delete_channels(gone_only, sure),
            Order::OnlineImages => return self.find_images(),
            Order::LocalImage => return self.choose_zip(),
            Order::Slots => return self.list_slots(None),
            Order::Image(image) => return self.ask_for_image(image),
            Order::StartSlot { slot, own } => return self.ask_to_start(slot, own),
            Order::WriteSlot { zip, slot, own } => return self.ask_to_write(zip, slot, own),
            Order::Net(order) => return self.net_order(order),
            Order::Source(of, order) => return self.source_order(of, order),
            Order::Password(key, name) => return self.write(super::setup::Words::Secret(key.into(), name)),
            Order::Browse(aim, dir) => return vec![Effect::Browse(aim, dir)],
            Order::Picked(aim, path) => return self.picked(aim, path),
            Order::Type(setting) => return self.type_path(setting),
            Order::Theme(order) => return vec![Effect::Theme(order)],
            Order::SaveTheme => return self.write(super::setup::Words::ThemeName),
            Order::Manage(order) => return self.manage_order(order),
            Order::Put(place, number) => {
                let mut effects = self.pop();
                effects.extend(self.put(place, number));
                return effects;
            }
            Order::StartScan(what) => return self.start_scan(what),
            Order::TestSignal(kind) => return self.test_signal(kind),
            Order::Finder => return self.show_finder(),
            Order::OldTimes => return self.reset_times(),
            Order::ReloadPlugins => {
                let mut effects = vec![Effect::FindPlugins];
                effects.extend(self.tell_of("service.plugins_read"));
                return effects;
            }
            Order::Tell(super::about::Kind::Channel) => return self.show_reception(),
            Order::Tell(kind) => return vec![Effect::Inquire(kind)],
            Order::Command(name) => {
                let mut effects = self.pop();
                effects.extend(self.command(&name));
                return effects;
            }
            _ => {}
        }
        let mut effects = self.close_menus();
        effects.extend(self.follow(order, index));
        effects
    }

    /// Does it, with the menus gone. `index` is the place of the entry.
    pub(super) fn follow(&mut self, order: Order, index: usize) -> Vec<Effect> {
        self.keep_power_choice(&order);
        match order {
            Order::Sound(pid) => self.choose_sound(pid),
            Order::Zap(id) => self.zap_to_channel(id),
            Order::AddToBouquet(id, name) => vec![Effect::AddToBouquet(id, name)],
            Order::ForgetHistory => {
                self.history = Default::default();
                Vec::new()
            }
            Order::Radio => self.switch_mode(),
            Order::Subtitle(subtitle) => self.choose_subtitle(subtitle),
            Order::KeepVideoMode(mode) => self.set_number(table::VIDEO_MODE.info(), mode),
            Order::OldVideoMode => vec![Effect::VideoMode(self.settings.get(table::VIDEO_MODE))],
            Order::Teletext => self.show_teletext(),
            Order::Apps => self.show_apps(),
            Order::App(app) => self.open_app(app),
            // the first two entries lead back
            Order::Page(action) => self.act_on_page(action, index),
            Order::Search => self.ask_search(),
            Order::Favourite => self.current().map(Effect::AddFavourite).into_iter().collect(),
            Order::Media(order) => self.media_order(order),
            Order::Films => self.show_films(),
            Order::Film(path, at) => self.start_film(&path, at),
            Order::DeleteFilm(path) => self.delete_film(path),
            Order::LeaveFilm => self.leave_film(),
            Order::PluginKey(key) => self.press_menu_key(key),
            Order::FilmSound(id) => self.choose_film_sound(id),
            Order::FilmSubtitles(id) => self.choose_film_subtitles(id),
            Order::FilmTitle(id) => vec![Effect::Film(films::Order::Title(id))],
            Order::GoTo(at) => self.go_to(at),
            Order::AddMark => self.add_mark(),
            Order::Here(what) => self.mark_here(what),
            Order::Plugin(name) => self.start_from_menu(&name),
            Order::Record(again) => self.record_channel(again),
            Order::RecordMarked => self.record_marked(true),
            Order::Hold => self.hold_live(),
            Order::BackInTime => self.go_back_in_time(),
            Order::KeepShift(from_start) => self.keep_shift(from_start),
            Order::StopRecording(id) => self.end_recording(id),
            Order::StopRadio(id) => self.stop_station(id),
            Order::StopAll(sure) => self.end_all_recordings(sure),
            Order::AddTimer(new) => self.add_timer(*new),
            Order::DeleteTimer(id) => self.delete_timer(id, true),
            Order::PlanRecording(channel, entry) => self.plan_recording(channel, &entry),
            Order::EndSeriesNow(id) => {
                self.end_series(&id);
                self.refresh()
            }
            Order::Standby => self.go_to_standby(true),
            Order::SleepTimer => self.show_sleep(),
            Order::Lock(false) => self.ask_for_lock(),
            Order::Lock(true) => self.set_locked(true),
            Order::Sleep(minutes) => self.set_sleep(minutes),
            Order::Pip(PipOrder::Turn) => self.turn_pip(),
            Order::Pip(PipOrder::Swap) => self.swap_pip(),
            Order::Remove(removal) => self.remove_edited(removal),
            Order::DeleteChannels(gone_only, sure) => self.delete_channels(gone_only, sure),
            Order::LoadImage(image) => self.load_image(*image),
            Order::ChooseSlot(zip) => self.list_slots(Some(zip)),
            Order::AskToBoot(zip, slot) => self.ask_to_boot(zip, slot),
            Order::UpdateNow(job) => self.update_now(job),
            Order::Net(order) => self.net_order(order),
            Order::Source(of, order) => self.source_order(of, order),
            Order::Manage(order) => self.manage_order(order),
            Order::Bind(order) => self.bind_order(order),
            Order::Drive(order) => self.drive_order(order),
            Order::OfFilms(order) => self.films_order(order),
            Order::Other(order) => self.other_order(order),
            Order::Assistant(order) => self.assistant_order(order),
            Order::Dish(order) => self.dish_order(order),
            Order::Ads(order) => self.ad_order(order),
            Order::InitialChannels => self.take_initial_channels(),
            Order::AbortScan => self.end_scan(None),
            Order::ShutDown => self.shut_down(),
            Order::Exit(exit, sure) => self.exit(exit, sure),
            _ => Vec::new(),
        }
    }

    /// Runs a command of the topmost screen, or of live TV.
    pub(super) fn command(&mut self, name: &str) -> Vec<Effect> {
        if self.film.is_some() && (self.layers.is_empty() || self.bar_shown()) {
            return self.act_on_film(Action::Command(name.to_owned()));
        }
        match (self.layers.last().map(|l| &l.content), name) {
            (None, "films") => self.show_films(),
            (None, "epg") => self.show_guide(),
            (Some(Content::Events(_) | Content::Timeline(_)), "epg") => self.turn_guide(),
            (None, "teletext") => self.show_teletext(),
            (None, "history") => self.show_history(),
            (None, "transponder") => self.show_transponder(self.current()),
            (None, "last-channel") => self.zap_back(),
            (None | Some(Content::Channels), "tv-radio") => self.set_mode(!self.is_radio()),
            (None, "subtitles") => self.show_subtitles(),
            (None, "record") => self.record_channel(false),
            (None, "timers") => self.show_timers(),
            (None, "yellow") if self.yellow_is_pip() => self.turn_pip(),
            (None, "pip") => self.turn_pip(),
            (None, "pip-swap" | "next") => self.swap_pip(),
            (None, "pip-corner") => self.next_pip_corner(),
            (Some(Content::Channels), "pip") => self.turn_pip_marked(),
            (None, "red") if self.red_starts_app() => self.press_red(),
            (None, "blue") => self.show_quick(),
            (None, _) if colour(name).is_some() || name.starts_with("menu-") => self.open_key_menu(name),
            (None | Some(Content::Channels), "television") => self.set_mode(false),
            (None | Some(Content::Channels), "radio") => self.set_mode(true),
            (
                None | Some(Content::Channels | Content::Shelves { .. }),
                "satellites" | "favourites" | "web-channels",
            ) => self.shelf_command(name),
            (None, "shelves") => self.show_shelves(),
            (Some(Content::Shelves { .. }), name) => self.shelf_command(name),
            (Some(Content::Channels), "epg") => self.listed_now().map(|at| self.show_events(at)).unwrap_or_default(),
            (Some(Content::Channels), "shelves") => self.show_shelves(),
            (Some(Content::Channels), "sort") => self.sort_channels(),
            (Some(Content::Channels), "when") => self.turn_when(),
            (Some(Content::Channels), "beside") => self.turn_beside(),
            (Some(Content::Channels), "along") => self.turn_zapping(),
            (Some(Content::Channels), "record") => self.record_marked(false),
            (Some(Content::Channels), "edit") => self.edit_listed(),
            (Some(Content::Edit { .. }), name) => self.edit_command(name),
            (Some(Content::Channels), "favourite") => self.add_marked(),
            (Some(Content::Channels), "add") => self.show_own_bouquets(),
            (Some(Content::Channels), "not-new") => self.take_mark_of_new(false),
            (Some(Content::Channels), "none-new") => self.take_mark_of_new(true),
            (Some(Content::Channels), "transponder") => {
                self.show_transponder(self.listed_now().map(|at| self.channels[at]))
            }
            (Some(Content::Channels), "about") => self.listed_now().map(|at| self.show_running(at)).unwrap_or_default(),
            (Some(Content::Films(_)), "sort") => self.show_film_sorts(),
            (Some(Content::Films(_)), "filter") => self.films_order(super::film_tools::FilmsOrder::Filters(None)),
            (Some(Content::Films(_)), "mark") => self.mark_film(),
            (Some(Content::Films(_) | Content::FilmWall(_)), "edit") => self.edit_selected(),
            (Some(Content::Films(_) | Content::FilmWall(_)), "cut") => self.show_ways_to_cut(),
            (Some(Content::Films(_) | Content::FilmWall(_)), "cover") => self.change_cover(),
            (Some(Content::Films(_) | Content::FilmWall(_)), "delete") => self.delete_selected(),
            (Some(Content::Films(_) | Content::FilmWall(_)), "about") => self.show_selected_film(),
            (Some(Content::Films(_) | Content::FilmWall(_)), "view") => self.change_film_view(),
            (Some(Content::Games(_)), "covers") => self.fetch_covers(),
            (Some(Content::Games(_)), "sort") => self.sort_games(),
            (Some(Content::Games(_)), "about") => self.show_selected_game(),
            (Some(Content::Disk(_)), name) => self.disk_command(name),
            (Some(Content::Music(_)), name) => self.music_command(name),
            (Some(Content::Pictures(_)), name) => self.gallery_command(name),
            (Some(Content::Reel(_)), name) => self.reel_command(name),
            (Some(Content::Photo(_)), name) => self.photo_command(name),
            (Some(Content::Events(_)), "sort") => self.sort_events(),
            (Some(Content::Events(_) | Content::Timeline(_) | Content::About(_)), "series") => self.turn_series(),
            (Some(Content::Timeline(_)), name) => self.timeline_command(name),
            (Some(Content::Events(_)), "timeline") => self.show_timeline(),
            (Some(Content::Events(_)), "find") => self.find_order(super::finder::FindOrder::Open),
            (Some(Content::Events(_)), "timers") => self.show_timers(),
            (Some(Content::Events(_) | Content::About(_)), "timer" | "record") => self.timer_for_shown(true),
            (Some(Content::Events(_) | Content::About(_)), "zap-timer") => self.timer_for_shown(false),
            (Some(Content::Assistant(_)), name) => self.assistant_command(name),
            (Some(Content::Terminal(_)), name) => self.terminal_command(name),
            (Some(Content::About(_)), "online") => self.look_online(super::media::Aim::Watch),
            (Some(Content::About(_)), "large") => self.change_size(),
            _ => Vec::new(),
        }
    }

    // --- choosing a channel in the infobar ---

    /// The channel in the infobar, by its place.
    pub(super) fn looked_at(&self) -> Option<usize> {
        match &self.pick {
            Some(pick) => pick.channel,
            None => (self.current < self.channels.len()).then_some(self.current),
        }
    }

    pub(super) fn picked_number(&self) -> Option<String> {
        let typed = self.pick.as_ref()?.typed?;
        Some(format!("{typed:-<width$}", width = self.places()))
    }

    /// The programmes to show of a channel that is looked at.
    pub(super) fn picked_programmes(&self, channel: ChannelId, found: NowNext) -> NowNext {
        let later = self.pick.as_ref().map_or(0, |pick| pick.later);
        if later == 0 {
            return found;
        }
        let mut list: Vec<Entry> = self.coming(channel);
        list.drain(..later.min(list.len()));
        let mut list = list.into_iter();
        NowNext { current: list.next(), next: list.next(), ..found }
    }

    /// What is on and what follows.
    pub(super) fn coming(&self, channel: ChannelId) -> Vec<Entry> {
        let mut list = self.programmes.list(channel);
        list.retain(|entry| entry.end() > self.moment.now);
        list
    }

    pub(super) fn pick_time(&self) -> Option<Duration> {
        self.pick.as_ref().map(|pick| if pick.typed.is_some() { self.viewing.number_time } else { Pick::TIME })
    }

    /// As many as the highest number has.
    fn places(&self) -> usize {
        let number = |id: &ChannelId| self.lists.channel(*id).map_or(0, |c| c.number);
        self.channels.iter().map(number).max().unwrap_or(0).to_string().len()
    }

    fn pick_number(&mut self, number: u32) -> Vec<Effect> {
        let has = |id: &ChannelId| self.lists.channel(*id).is_some_and(|c| c.number == number);
        let channel = self.channels.iter().position(has);
        self.pick = Some(Pick { channel, typed: Some(number), later: 0 });
        self.show_info()
    }

    pub(super) fn type_digit(&mut self, digit: u8) -> Vec<Effect> {
        let typed = self.pick.as_ref().and_then(|pick| pick.typed).unwrap_or(0);
        let full = typed > 0 && typed.to_string().len() >= self.places();
        self.pick_number(if full { 0 } else { typed * 10 } + u32::from(digit))
    }

    /// Another channel in the infobar, while the picture stays.
    pub(super) fn look_beside(&mut self, by: isize) -> Vec<Effect> {
        let channel = self.looked_at().map(|at| self.beside(at, by));
        self.pick = Some(Pick { channel, typed: None, later: 0 });
        self.show_info()
    }

    /// Keys while a channel is chosen; None for those that mean nothing special then.
    pub(super) fn act_on_pick(&mut self, action: &Action) -> Option<Vec<Effect>> {
        let pick = self.pick.as_ref()?;
        let (channel, typed, later) = (pick.channel, pick.typed, pick.later);
        Some(match (action, typed) {
            (Action::Digit(digit), _) => self.type_digit(*digit),
            (Action::Up | Action::ChannelUp, Some(number)) => self.pick_number(number.saturating_add(1)),
            (Action::Down | Action::ChannelDown, Some(number)) => self.pick_number(number.saturating_sub(1).max(1)),
            (Action::Left, Some(0..=9)) | (Action::Back, _) => self.pop(),
            (Action::Left, Some(number)) => self.pick_number(number / 10),
            (Action::Right, Some(_)) => Vec::new(),
            (Action::Left, None) => self.look_beside(-1),
            (Action::Right, None) => self.look_beside(1),
            (Action::Up | Action::Down, None) => {
                let last = channel.map_or(0, |at| self.coming(self.channels[at]).len().saturating_sub(1));
                let later = if *action == Action::Down { later.saturating_sub(1) } else { (later + 1).min(last) };
                self.pick = Some(Pick { channel, typed, later });
                self.show_info()
            }
            (Action::Confirm, _) => self.take_pick(),
            (Action::Command(name), _) if name == "epg" || colour(name) == Some(Colour::Red) => {
                let mut effects = self.pop();
                effects.extend(channel.map(|at| self.show_events(at)).unwrap_or_default());
                effects
            }
            _ => return None,
        })
    }

    pub(super) fn take_pick(&mut self) -> Vec<Effect> {
        let pick = self.pick.take();
        let is_typed = pick.as_ref().is_some_and(|pick| pick.typed.is_some());
        let mut effects = self.pop();
        if let Some(at) = pick.and_then(|pick| pick.channel) {
            effects.extend(self.zap_to(at));
            if is_typed && self.settings.get(table::CHANNELLIST_NUMERIC_ADJUST) {
                self.show_first_shelf(at);
            }
        }
        effects
    }
}
