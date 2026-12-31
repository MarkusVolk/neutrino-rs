//! What the web server asks of the program it belongs to, by subject. Every method may be called from any thread and
//! at the same time as others; one that has to wait for the main loop does so by itself and gives up after seconds.

use crate::pairing::Viewer;
use nn_config::lists::Share;
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use nn_epg::{Entry, NowNext};
use nn_timer::{Change, NewTimer, NoRule, Rule, Target, Timer, Tracks};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// All of it. Whatever has the parts is one.
pub trait Tv:
    Viewer + Look + Live + Guide + Timers + Recordings + Drives + Extras + Casts + Assistant + 'static
{
}

impl<T: Viewer + Look + Live + Guide + Timers + Recordings + Drives + Extras + Casts + Assistant + 'static> Tv for T {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colour(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    /// Of what is selected, and of the text on it.
    pub accent: Colour,
    pub accent_text: Colour,
    /// The other one of the theme, mostly of the head of a menu.
    pub second: Colour,
    pub rounded: bool,
}

/// How the box looks and speaks.
pub trait Look: Send + Sync {
    /// That of the OSD, as ISO 639-1; `en` if it has no code.
    fn language(&self) -> String;

    /// A text in that language, by its key.
    fn text(&self, key: &str) -> String;

    /// All texts whose key begins so, under the rest of the key; English where the language lacks one.
    fn texts(&self, start: &str) -> BTreeMap<String, String>;

    /// The name of a genre, as the content of an event has it.
    fn genre(&self, content: u8) -> String;

    fn theme(&self) -> Theme;
}

#[derive(Clone, Debug, Default)]
pub struct Bouquet {
    pub name: String,
    pub hidden: bool,
    pub locked: bool,
    /// Made by the user.
    pub user: bool,
    /// Made from a list of web channels.
    pub web: bool,
    pub tv: Vec<ChannelId>,
    pub radio: Vec<ChannelId>,
}

/// The lists as they are now. A change makes new ones.
#[derive(Clone, Debug, Default)]
pub struct Channels {
    /// Those that are there, see `Channel::present`.
    pub all: BTreeMap<ChannelId, Channel>,
    /// Channels that have their guide under the id of another.
    pub guides: HashMap<ChannelId, ChannelId>,
    /// Their places are the numbers a client knows them by, from 1.
    pub bouquets: Vec<Bouquet>,
    /// Whether the box has a list of all web channels.
    pub web_tv: bool,
    pub web_radio: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Tv,
    Radio,
    WebTv,
    WebRadio,
    Standby,
    /// A film, a recording or a plugin plays.
    Playback,
    Audio,
    Pictures,
    Upnp,
    AvInput,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    pub pid: u16,
    /// Such as `mp2`, `ac3`, `eac3`, `aac`, `aacplus`, `dts`, `dtshd`, `lpcm`, else `unknown`.
    pub codec: &'static str,
    pub description: String,
    pub selected: bool,
    /// For viewers who do not see the picture.
    pub describes: bool,
}

/// An application of the channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub app: u32,
    pub organisation: u32,
    pub name: String,
    pub url: String,
    pub autostart: bool,
}

/// What the channel that runs is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Streams {
    /// `mpeg2`, `h264`, `hevc`, `cavs`, else `unknown`; `none` without a picture.
    pub video: &'static str,
    pub video_pid: u16,
    pub audio: Vec<Sound>,
    /// The PMT is there.
    pub known: bool,
    /// None before it is known whether there are any.
    pub apps: Option<Vec<App>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// The program only.
    Restart,
    Reboot,
    Shutdown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    /// A window that waits for OK, else a note that goes by itself.
    pub popup: bool,
    /// Seconds, 0 for the usual time.
    pub timeout: u32,
    /// The window has nothing to press.
    pub silent: bool,
}

/// Why a program may not press a key or see the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoScreen {
    /// A question for the viewer, or a secret, is on it.
    ForTheViewer,
    /// The box cannot do it.
    Impossible,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shot {
    pub osd: bool,
    pub video: bool,
    /// Only the part the OSD covers.
    pub crop: bool,
    pub jpeg: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    pub vendor: String,
    pub name: String,
    /// `/control` calls it the architecture.
    pub chipset: String,
}

/// The channels and what is on the screen.
pub trait Live: Send + Sync {
    fn channels(&self) -> Arc<Channels>;
    fn mode(&self) -> Mode;
    fn current(&self) -> Option<ChannelId>;
    fn streams(&self) -> Streams;

    /// False if a recording runs and leaves no tuner for the channel.
    fn can_zap(&self, channel: ChannelId) -> bool;

    /// Wakes the box if it is in standby, and ends a playback. False if that was not taken.
    fn zap(&self, channel: ChannelId) -> bool;

    /// Without `cec` the TV set stays as it is, whatever the settings say. False if the box cannot do it, as with
    /// everything here that answers with a bool.
    fn standby(&self, on: bool, cec: bool) -> bool;

    fn power(&self, what: Power) -> bool;
    fn message(&self, message: Message);

    /// Presses and releases a key of the remote control, by its code in Linux. It never answers a question for the
    /// viewer.
    fn press(&self, key: u16) -> Result<(), NoScreen>;

    /// The picture as PNG or JPEG. Not while the screen shows what is for the viewer only.
    fn screenshot(&self, shot: Shot) -> Result<Vec<u8>, NoScreen>;

    /// The browser shows a page in place of the OSD. It changes without a key.
    fn has_page(&self) -> bool;

    /// The file of a channel's logo.
    fn logo(&self, channel: ChannelId) -> Option<PathBuf>;

    fn model(&self) -> Model;

    /// Where the box streams its channels, 0 if it streams nothing.
    fn stream_port(&self) -> u16;
}

/// A programme with its long text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Broadcast {
    pub id: u64,
    pub start: i64,
    pub duration: u32,
    pub title: String,
    pub info1: String,
    pub info2: String,
    /// Genre, two nibbles; 0 is unknown.
    pub content: u8,
    /// The lowest age in years.
    pub age: u8,
}

/// A film of a media library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub title: String,
    pub channel: String,
    pub start: i64,
    /// Seconds.
    pub duration: u64,
    pub address: String,
    pub about: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    /// The programme itself, if that is beyond doubt.
    pub sure: Option<Offer>,
    pub all: Vec<Offer>,
    /// Whether it is recorded from there rather than from the tuner.
    pub is_first: bool,
    /// It cannot be another edition of a show.
    pub is_certain: bool,
}

/// The programme guide. Channels are given by the id their guide is under, see `Channels::guide`.
pub trait Guide: Send + Sync {
    fn now_next(&self, channel: ChannelId) -> NowNext;

    /// All that is known, sorted by time.
    fn list(&self, channel: ChannelId) -> Vec<Entry>;

    /// `start` tells apart programmes with one id.
    fn broadcast(&self, id: u64, start: Option<i64>) -> Option<Broadcast>;

    /// Looks for the programme of a channel in the media libraries; this may take seconds. What went wrong in English.
    fn library(&self, channel: ChannelId, entry: &Entry) -> Result<Library, String>;

    /// The programmes of all channels with these words in the title, or `everywhere` in their texts, sorted by time.
    fn search(&self, words: &str, everywhere: bool) -> Vec<Entry>;
}

pub trait Timers: Send + Sync {
    fn timers(&self) -> Vec<Timer>;

    /// The timers a recording from `start` to `stop` cannot run beside.
    fn conflicts(&self, start: i64, stop: i64, channel: ChannelId) -> Vec<Timer>;

    /// Also if there are conflicts. The id, None if it was not taken.
    fn add_timer(&self, timer: NewTimer) -> Option<u32>;

    /// Starts a recording that ends by a timer.
    fn record_now(&self, target: Target, stop: i64) -> Option<u32>;

    /// Whether there was one.
    fn remove_timer(&self, id: u32) -> bool;

    /// `tracks` if they change, too.
    fn change_timer(&self, id: u32, change: Change, tracks: Option<Tracks>) -> bool;

    /// The seconds a recording begins before and ends after its programme.
    fn margins(&self) -> (i64, i64);

    fn series(&self) -> Vec<Rule>;

    /// The rule and how many timers it made at once.
    fn add_series(&self, title: &str, channel: ChannelId) -> Result<(Rule, usize), NoRule>;

    /// Whether there was one.
    fn remove_series(&self, id: &str) -> bool;
}

pub trait Recordings: Send + Sync {
    /// Where the recordings are.
    fn record_dir(&self) -> PathBuf;

    /// Where the timeshift goes if it has a place of its own, else empty.
    fn timeshift_dir(&self) -> PathBuf;

    fn set_record_dir(&self, dir: &Path) -> bool;

    /// A real recording runs, not just a timeshift.
    fn is_recording(&self) -> bool;

    /// Ends the timeshift that runs by itself.
    fn stop_timeshift(&self);

    /// A film or a recording plays.
    fn is_playing(&self) -> bool;

    /// Plays it with this title; false if the box does not take it.
    fn play(&self, file: &Path, title: &str) -> bool;

    /// Brings a film of a media library to the recordings; what the guide says goes with it if it is `is_sure` that it
    /// is this programme. False if it is on its way already.
    fn load(&self, channel: ChannelId, entry: &Entry, offer: &Offer, is_sure: bool) -> bool;

    /// Fetches a cover for a recording. A running one gets its poster only, no picture of its own.
    fn fetch_cover(&self, file: &Path, is_running: bool) -> bool;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    /// As below /dev.
    pub name: String,
    pub label: String,
    pub file_system: String,
    pub mounted: bool,
    pub points: Vec<PathBuf>,
    /// The system runs from it.
    pub is_system: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mount {
    pub device: String,
    pub point: PathBuf,
    /// The file system, such as `ext4` or `cifs`.
    pub kind: String,
    /// It is one of the shares of the settings, or in fstab.
    pub is_known: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoMount {
    AlreadyMounted,
    NotSupported,
    Timeout,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub address: String,
    pub name: String,
    pub smb: bool,
    pub nfs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoList {
    NeedsLogin,
    /// The programs for it are missing.
    NotSupported,
    Failed,
}

/// The drives of the box and the shares of other computers.
pub trait Drives: Send + Sync {
    /// Mounting needs root. A desktop mounts by itself.
    fn can_mount(&self) -> bool;
    fn mounts(&self) -> Vec<Mount>;
    fn drives(&self) -> Vec<Drive>;
    fn mount_drive(&self, name: &str) -> bool;
    fn unmount_drive(&self, name: &str) -> bool;

    /// All slots of the settings; an empty one has no host.
    fn shares(&self) -> Vec<Share>;
    fn has_password(&self, slot: usize) -> bool;

    /// Keeps the password if none is given; an empty one removes it. False if it was not stored.
    fn set_share(&self, slot: usize, share: &Share, password: Option<&str>) -> bool;

    /// The text says in English what went wrong.
    fn mount_share(&self, slot: usize) -> Result<(), (NoMount, String)>;
    fn unmount(&self, point: &Path) -> bool;

    /// The computers of the home network that have shares.
    fn find_hosts(&self) -> Result<Vec<Host>, String>;
    fn can_list_shares(&self) -> bool;

    /// Names and comments of the shares of one.
    fn list_shares(
        &self,
        host: &str,
        nfs: bool,
        user: &str,
        password: &str,
    ) -> Result<Vec<(String, String)>, (NoList, String)>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Such as `50fps`, else `unknown`.
    pub rate: &'static str,
    /// `automatic`, `4:3`, `14:9`, `16:9`, `20:9`, else `unknown`.
    pub format: &'static str,
}

/// How good the reception is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signal {
    /// Percent.
    pub strength: u32,
    pub quality: u32,
    pub errors: u32,
}

/// A sound track as the PMT has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub pid: u16,
    /// The name of its language, or what the PMT says.
    pub language: String,
    /// What the guide calls it.
    pub component: Option<String>,
    pub ac3: bool,
    pub aac: bool,
    pub eac3: bool,
}

/// 0 for one that is not there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pids {
    pub video: u16,
    pub audio: Vec<Track>,
    pub teletext: u16,
    pub pmt: u16,
    pub pcr: u16,
}

/// A change to the bouquets. Places count from 0. It lasts to the next start unless they are saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Hide(usize, bool),
    Lock(usize, bool),
    Move(usize, usize),
    Delete(usize),
    Add(String),
    Rename(usize, String),
    /// The channels of the current mode, TV or radio.
    Channels(usize, Vec<ChannelId>),
}

/// Lists of addresses in the settings; None stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebLists {
    pub web_tv: Option<Vec<String>>,
    pub web_radio: Option<Vec<String>>,
    pub xmltv: Option<Vec<String>>,
}

/// What only the old interface `/control` asks for.
pub trait Extras: Send + Sync {
    fn set_mode(&self, radio: bool) -> bool;

    /// Starts or ends a recording of the channel that runs.
    fn record(&self, on: bool) -> bool;

    /// The picture and the sound of the channel.
    fn is_decoding(&self) -> bool;
    fn set_decoding(&self, on: bool) -> bool;

    /// The guide is read from the channels.
    fn is_guide_read(&self) -> bool;
    fn set_guide_read(&self, on: bool) -> bool;

    /// Percent.
    fn volume(&self) -> u8;
    fn is_muted(&self) -> bool;
    fn set_volume(&self, percent: u8);
    fn set_muted(&self, on: bool);

    /// The remote control does nothing.
    fn is_locked(&self) -> bool;
    fn set_locked(&self, on: bool) -> bool;

    fn picture(&self) -> Picture;

    /// Takes one of the names of `Picture::format`.
    fn set_format(&self, format: &str) -> bool;

    /// Such as `MPEG stereo (48000)`.
    fn sound(&self) -> String;

    /// The systems the channel is scrambled with.
    fn ca_systems(&self) -> Vec<u16>;
    fn pids(&self) -> Pids;

    /// None without a tuner.
    fn signal(&self) -> Option<Signal>;

    /// Other parts of what runs, such as cameras of a race.
    fn sub_channels(&self) -> Vec<(ChannelId, String)>;
    fn zap_sub(&self, channel: ChannelId) -> bool;

    fn edit_bouquets(&self, edit: Edit) -> bool;
    fn save_bouquets(&self) -> bool;

    /// `hard` reads them from the files, else they are saved first.
    fn reload_channels(&self, hard: bool) -> bool;
    fn reload_settings(&self) -> bool;
    fn reload_plugins(&self) -> bool;
    fn start_plugin(&self, name: &str) -> bool;
    fn set_web_lists(&self, lists: WebLists) -> bool;

    /// Where `services.xml` and the bouquets are.
    fn channel_dir(&self) -> PathBuf;

    /// Those the movie browser is set to.
    fn movie_dirs(&self) -> Vec<PathBuf>;

    fn mac_address(&self) -> String;
    fn wake(&self, mac: &str) -> bool;

    /// Moves the recording timers to another box of the settings, given by its name or its address; `force` removes
    /// them here also when that box did not take them. False if there is no such box.
    fn send_timers(&self, to: &str, by_name: bool, force: bool) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastKind {
    Film,
    Music,
    Picture,
}

/// What a phone or a program at home gives to the box to play.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cast {
    pub address: String,
    /// None if nobody said it.
    pub kind: Option<CastKind>,
    pub title: String,
    pub by: String,
    /// The address of a picture.
    pub cover: String,
    pub length: Duration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Stopped,
    Opening,
    Plays,
    Stands,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Casting {
    pub stage: Stage,
    pub at: Duration,
    /// 0 as long as it is not known.
    pub length: Duration,
}

/// Playing what others at home hand over. All but `cast` is only about that.
pub trait Casts: Send + Sync {
    /// The viewer wants it.
    fn takes_casts(&self) -> bool;

    /// False while the viewer has something else on.
    fn cast(&self, cast: &Cast) -> bool;
    fn casting(&self) -> Casting;

    /// False if nothing of this plays.
    fn hold_cast(&self, on: bool) -> bool;
    fn seek_cast(&self, to: Duration) -> bool;
    fn stop_cast(&self);
}

/// The server for assistants, as it is set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssistantSettings {
    pub enabled: bool,
    pub token: String,
    /// The address on the internet, see `Surroundings::public_url`.
    pub public_url: String,
}

pub trait Assistant: Send + Sync {
    fn assistant(&self) -> AssistantSettings;

    /// Changes and saves them; false if that did not work in time.
    fn set_assistant(&self, settings: AssistantSettings) -> bool;

    /// Does what a tool is for. The names and what each takes are in mcp/tools.json; the arguments are texts, numbers
    /// and booleans, and one list of them for `tv_menu`, but not checked further. The answer says whether it worked and
    /// is for the client to read. An error says why there is none after `time`; the wait `tv_screen` is asked for comes
    /// before that.
    fn run_tool(&self, name: &str, arguments: &Map<String, Value>, time: Duration) -> Result<(bool, String), String>;
}

impl Channels {
    pub fn get(&self, id: ChannelId) -> Option<&Channel> {
        self.all.get(&id)
    }

    /// The id the guide of a channel is under.
    pub fn guide(&self, id: ChannelId) -> ChannelId {
        self.guides.get(&id).copied().unwrap_or(id)
    }

    /// All of a kind in the order of their numbers.
    pub fn all_of(&self, radio: bool) -> Vec<&Channel> {
        let mut list: Vec<_> = self.all.values().filter(|channel| channel.is_radio() == radio).collect();
        list.sort_by_key(|channel| channel.number);
        list
    }

    /// The web channels of a kind in the order of their numbers, empty if the box has no list of them.
    pub fn web(&self, radio: bool) -> Vec<&Channel> {
        if !(if radio { self.web_radio } else { self.web_tv }) {
            return Vec::new();
        }
        let mut list = self.all_of(radio);
        list.retain(|channel| channel.url.as_ref().is_some_and(|url| !url.is_empty()));
        list
    }
}

impl Bouquet {
    pub fn holds(&self, id: ChannelId) -> bool {
        self.tv.contains(&id) || self.radio.contains(&id)
    }
}
