use std::sync::mpsc::Sender;
use std::time::Duration;

/// A key a script may bind to a menu item, or listen to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Red,
    Green,
    Yellow,
    Blue,
    Digit(u8),
    Ok,
    Home,
    Setup,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Info,
    Record,
    Play,
    Stop,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// Closes the menu.
    Back,
    Separator,
    Forwarder,
    /// Asks for a text with [`Host::input`].
    Keyboard,
    /// Has one of these values.
    Chooser(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub name: String,
    pub value: String,
    pub hint: String,
    pub key: Option<Key>,
    pub enabled: bool,
}

impl Item {
    pub fn selectable(&self) -> bool {
        self.enabled && self.kind != ItemKind::Separator
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// Names the menu while it is open; other menus and dialogs may come on top.
    pub id: u32,
    pub title: String,
    pub icon: String,
    pub items: Vec<Item>,
    /// The item chosen last.
    pub selected: Option<usize>,
    /// Keys that do something else than choose an item.
    pub keys: Vec<Key>,
    /// What to say about them at the bottom: the name of an icon and a text.
    pub footer: Vec<(String, String)>,
}

/// What the viewer has done in a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Item(usize),
    /// One of the keys of the menu, and the item that was selected.
    Key(Key, Option<usize>),
}

/// In the order the old message box shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Button {
    Ok,
    No,
    Yes,
    Cancel,
    Back,
}

impl Button {
    pub(crate) const ALL: [Self; 5] = [Self::Ok, Self::No, Self::Yes, Self::Cancel, Self::Back];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Cancel => "cancel",
            Self::Back => "back",
            Self::Ok => "ok",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageBox {
    pub title: String,
    pub text: String,
    pub buttons: Vec<Button>,
    pub default: Option<Button>,
    /// How long it stays without an answer.
    pub time: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub title: String,
    pub text: String,
}

/// A text without keys, shown while the plugin works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub id: u32,
    pub title: String,
    pub text: String,
}

/// From the left and the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// A PNG file.
    Picture(String),
}

/// A window of the plugin's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    pub id: u32,
    pub title: String,
    pub icon: String,
    pub place: Place,
    /// Their places are inside of the window, below its title.
    pub parts: Vec<(Place, Part)>,
}

/// How far some work is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub id: u32,
    pub title: String,
    pub text: String,
    /// In thousandths.
    pub done: u16,
}

/// What clients learn about a screen of the plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub title: String,
    pub text: String,
    /// No client may see it or press a key.
    pub for_viewer: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Video {
    pub title: String,
    pub address: String,
    /// Where the sound is, if it comes from elsewhere.
    pub sound: String,
    /// What to say about it.
    pub about: Vec<String>,
    /// The parts to leave out.
    pub skips: Vec<(Duration, Duration)>,
}

/// Why a video has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Played {
    ToTheEnd,
    Stopped,
    /// Something else wants the screen, so the plugin should end, too.
    LeaveAll,
}

/// A page of the web in the browser, which takes the place of live TV.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    pub name: String,
    /// A script that runs in the page.
    pub script: String,
    /// A shell command that finds the streams of what the page wants to play.
    pub resolver: String,
    /// Where its logins are, if not with those of the applications of the channels.
    pub data: String,
    /// It takes the keys as applications of the channels do.
    pub is_app: bool,
}

/// The way back to the waiting plugin. Dropping it cancels the dialog, so the plugin never hangs.
pub struct Reply<T>(pub(crate) Sender<Option<T>>);

impl<T> Reply<T> {
    pub fn send(self, answer: T) {
        // the plugin may have been aborted meanwhile
        let _ = self.0.send(Some(answer));
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        // after an answer nobody listens any more
        let _ = self.0.send(None);
    }
}

/// What the app does for a plugin. The methods run in [`Plugin::pump`](crate::Plugin::pump) and
/// must not block: keep the reply and send it when the viewer has answered.
pub trait Host {
    /// The language of the OSD, named as the old locale files are.
    fn language(&mut self) -> String;

    /// The size of the OSD.
    fn screen(&mut self) -> (i32, i32);
    /// One of the directories of the program, by the name it had in the old one.
    fn directory(&mut self, name: &str) -> Option<String>;

    /// Shows a menu, or an open one again with new contents.
    fn menu(&mut self, menu: Menu, reply: Reply<Chosen>);
    fn menu_closed(&mut self, id: u32);

    fn input(&mut self, input: Input, reply: Reply<String>);
    fn message(&mut self, message: MessageBox, reply: Reply<Button>);

    fn hint(&mut self, hint: Hint);
    fn hint_closed(&mut self, id: u32);

    fn panel(&mut self, panel: Panel);
    fn progress(&mut self, progress: Progress);
    /// Both kinds.
    fn panel_closed(&mut self, id: u32);
    fn view(&mut self, view: Option<View>);

    /// For so long the plugin wants the keys, which go to [`Plugin::press`](crate::Plugin::press).
    fn listen(&mut self, time: Duration);

    /// The answer comes when the video has ended.
    fn play(&mut self, video: Video, reply: Reply<Played>);

    /// Starts the plugin with this name in its `.cfg`; the answer comes when it has ended.
    fn start_plugin(&mut self, name: String, reply: Reply<()>);

    fn has_browser(&mut self) -> bool;
    /// The answer comes when the page has ended, at once if it cannot be opened.
    fn page(&mut self, page: Page, reply: Reply<bool>);
}
