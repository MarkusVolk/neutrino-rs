use crate::{Programme, Repeat};
use nn_dvb::ChannelId;

/// Longest texts, in bytes; the old program cuts them there when it reads them.
const MESSAGE: usize = 30;
const PLUGIN: usize = 255;
const DIR: usize = 1024;
const TITLE: usize = 50;

/// How long before its start a recording from the guide is announced, for a disk or a share to wake up.
const ANNOUNCE_RECORDING: i64 = 180;
const ANNOUNCE_ZAP: i64 = 60;

/// Far enough away, and sums of a few of them still fit.
const LAST_MOMENT: i64 = 1 << 40;

pub(crate) fn moment(at: i64) -> i64 {
    at.clamp(0, LAST_MOMENT)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    #[default]
    Scheduled,
    Announced,
    Running,
    Finished,
    Terminated,
}

impl State {
    pub(crate) fn from_number(number: i64) -> Self {
        match number {
            1 => Self::Announced,
            2 => Self::Running,
            3 => Self::Finished,
            4 => Self::Terminated,
            _ => Self::Scheduled,
        }
    }
}

/// Which audio tracks a recording takes, a mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tracks(pub u8);

impl Tracks {
    /// As the settings say.
    pub const CONFIGURED: Self = Self(0);
    pub const STANDARD: Self = Self(1);
    pub const ALTERNATIVE: Self = Self(2);
    pub const AC3: Self = Self(4);
    pub const ALL: Self = Self(0xff);
}

/// What a recording or a zap is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub channel: ChannelId,
    /// The programme in the guide, 0 while none is found.
    pub epg_id: u64,
    pub epg_start: i64,
    pub tracks: Tracks,
    /// Where to record to, empty for the directory of the settings.
    pub dir: String,
    pub title: String,
    /// The title came with the timer, the guide does not change it.
    pub title_given: bool,
    /// The times of the timer have the margins before and after in them.
    pub margins: bool,
    /// Follow the guide when the programme moves.
    pub adjust: bool,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            channel: ChannelId(0),
            epg_id: 0,
            epg_start: 0,
            tracks: Tracks::CONFIGURED,
            dir: String::new(),
            title: String::new(),
            title_given: false,
            margins: true,
            adjust: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Shutdown,
    Sleep,
    /// True goes to standby, false leaves it.
    Standby(bool),
    Zap(Target),
    Record(Target),
    Remind(String),
    Plugin(String),
}

impl Action {
    pub(crate) fn cut_texts(&mut self) {
        match self {
            Self::Remind(text) => cut(text, MESSAGE),
            Self::Plugin(name) => cut(name, PLUGIN),
            Self::Zap(target) | Self::Record(target) => cut(&mut target.dir, DIR),
            _ => {}
        }
    }

    pub(crate) fn cut_title(&mut self) {
        if let Self::Zap(target) | Self::Record(target) = self {
            cut(&mut target.title, TITLE);
            target.title_given = !target.title.is_empty();
        }
    }
}

fn cut(text: &mut String, len: usize) {
    text.truncate(text.floor_char_boundary(len));
}

/// All times are seconds since 1970, 0 for none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timer {
    /// Never 0; new after every start of the program.
    pub id: u32,
    pub state: State,
    pub previous: State,
    pub announce: i64,
    pub alarm: i64,
    /// Only a recording has one.
    pub stop: i64,
    pub repeat: Repeat,
    /// How many times are left, 0 for no end.
    pub count: u32,
    pub action: Action,
    /// Keys of the file that are not known here, without the id.
    pub(crate) extra: Vec<(String, String)>,
}

impl Timer {
    pub(crate) fn new(id: u32, new: NewTimer) -> Self {
        let stop = if matches!(new.action, Action::Record(_)) { moment(new.stop) } else { 0 };
        Self {
            id,
            state: State::Scheduled,
            previous: State::Scheduled,
            announce: moment(new.announce),
            alarm: moment(new.alarm),
            stop,
            repeat: new.repeat,
            count: new.count,
            action: new.action,
            extra: Vec::new(),
        }
    }

    pub fn target(&self) -> Option<&Target> {
        match &self.action {
            Action::Record(target) | Action::Zap(target) => Some(target),
            _ => None,
        }
    }

    pub(crate) fn target_mut(&mut self) -> Option<&mut Target> {
        match &mut self.action {
            Action::Record(target) | Action::Zap(target) => Some(target),
            _ => None,
        }
    }

    /// The target of a recording.
    pub fn recording(&self) -> Option<&Target> {
        if let Action::Record(target) = &self.action { Some(target) } else { None }
    }

    pub(crate) fn set_state(&mut self, state: State) {
        self.previous = self.state;
        self.state = state;
    }

    /// When the box has to be up for it.
    pub(crate) fn first_moment(&self) -> i64 {
        if self.announce > 0 { self.announce } else { self.alarm }
    }
}

/// A timer to add. A recording and its announcement are given with the times of the programme, the margins are added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTimer {
    pub announce: i64,
    pub alarm: i64,
    pub stop: i64,
    pub repeat: Repeat,
    pub count: u32,
    pub action: Action,
}

impl NewTimer {
    pub fn once(announce: i64, alarm: i64, action: Action) -> Self {
        Self { announce, alarm, stop: 0, repeat: Repeat::Once, count: 0, action }
    }

    /// A recording from the guide. One that is about to begin does not follow the guide any more.
    pub fn recording(channel: ChannelId, programme: &Programme, now: i64) -> Self {
        let announce = programme.start - ANNOUNCE_RECORDING;
        let target = Target { adjust: announce > now, ..Target::for_programme(channel, programme) };
        Self { stop: programme.stop, ..Self::once(announce, programme.start, Action::Record(target)) }
    }

    /// A zap from the guide, `before` seconds ahead of the start.
    pub fn zap(channel: ChannelId, programme: &Programme, before: i64) -> Self {
        let alarm = programme.start - before;
        Self::once(alarm - ANNOUNCE_ZAP, alarm, Action::Zap(Target::for_programme(channel, programme)))
    }
}

impl Target {
    fn for_programme(channel: ChannelId, programme: &Programme) -> Self {
        Self { channel, epg_id: programme.id, epg_start: programme.start, ..Self::default() }
    }
}

/// A timer on another box, for the lists that show both. In the web interface its kind has the number 10.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTimer {
    pub box_name: String,
    /// The margins of that box.
    pub lead: i64,
    pub lag: i64,
    pub timer: Timer,
}

/// What is to be done now. `id` is the timer, for the recorder to tell it when it stops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    ShutdownAnnounced,
    Shutdown,
    SleepAnnounced,
    Sleep,
    Standby(bool),
    ZapAnnounced { id: u32, target: Target },
    Zap { id: u32, target: Target },
    RecordingAnnounced { id: u32, target: Target },
    RecordingStart { id: u32, stop: i64, target: Target },
    RecordingStop { id: u32, channel: ChannelId },
    Remind(String),
    Plugin(String),
}
