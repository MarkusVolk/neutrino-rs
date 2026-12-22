//! What the web server asks of the program it belongs to, by subject. Every method may be called from any thread and
//! at the same time as others; one that has to wait for the main loop does so by itself and gives up after seconds.

use crate::pairing::Viewer;
use nn_config::lists::Share;
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use nn_epg::{Entry, NowNext};
use nn_timer::{NewTimer, NoRule, Rule, Target, Timer};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// All of it. Whatever has the parts is one.
pub trait Tv: Viewer + Look + Live + Guide + Timers + Recordings + Drives + Assistant + 'static {}

impl<T: Viewer + Look + Live + Guide + Timers + Recordings + Drives + Assistant + 'static> Tv for T {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colour(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    /// Of what is selected, and of the text on it.
    pub accent: Colour,
    pub accent_text: Colour,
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

    /// Without `cec` the TV set stays as it is, whatever the settings say.
    fn standby(&self, on: bool, cec: bool);

    fn power(&self, what: Power);
    fn message(&self, message: Message);

    /// Presses and releases a key of the remote control, by its code in Linux. It never answers a question for the
    /// viewer.
    fn press(&self, key: u16) -> Result<(), NoScreen>;

    /// The picture as PNG or JPEG. Not while the screen shows what is for the viewer only.
    fn screenshot(&self, shot: Shot) -> Result<Vec<u8>, NoScreen>;

    /// The file of a channel's logo.
    fn logo(&self, channel: ChannelId) -> Option<PathBuf>;

    fn model(&self) -> Model;

    /// Where the box streams its channels.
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

/// The programme guide. Channels are given by the id their guide is under, see `Channels::guide`.
pub trait Guide: Send + Sync {
    fn now_next(&self, channel: ChannelId) -> NowNext;

    /// All that is known, sorted by time.
    fn list(&self, channel: ChannelId) -> Vec<Entry>;

    /// `start` tells apart programmes with one id.
    fn broadcast(&self, id: u64, start: Option<i64>) -> Option<Broadcast>;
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

    /// Fetches a cover for a recording. A running one gets its poster only, no picture of its own.
    fn fetch_cover(&self, file: &Path, is_running: bool);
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
