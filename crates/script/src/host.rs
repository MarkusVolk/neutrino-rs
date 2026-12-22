use std::sync::mpsc::Sender;

/// A key a script may bind to a menu item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Red,
    Green,
    Yellow,
    Blue,
    /// 1 to 9
    Digit(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// Closes the menu.
    Back,
    Separator,
    Forwarder,
    /// Asks for a text with [`Host::input`].
    Keyboard,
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

    /// Shows a menu, or an open one again with new contents. The answer is the index of an item.
    fn menu(&mut self, menu: Menu, reply: Reply<usize>);
    fn menu_closed(&mut self, id: u32);

    fn input(&mut self, input: Input, reply: Reply<String>);
    fn message(&mut self, message: MessageBox, reply: Reply<Button>);

    fn hint(&mut self, hint: Hint);
    fn hint_closed(&mut self, id: u32);

    /// Starts the plugin with this name in its `.cfg`; the answer comes when it has ended.
    fn start_plugin(&mut self, name: String, reply: Reply<()>);

    fn has_browser(&mut self) -> bool;
    /// The answer comes when the page has ended, at once if it cannot be opened.
    fn page(&mut self, page: Page, reply: Reply<bool>);
}
