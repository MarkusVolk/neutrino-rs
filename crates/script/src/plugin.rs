use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use crate::{
    Abort, Button, Chosen, Commands, Hint, Host, Input, Key, Menu, MessageBox, Page, Panel, Played, Progress, Reply,
    Video, View, api,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Finished,
    /// The script has returned this text.
    Said(String),
    Aborted,
    /// The script stopped with this error.
    Failed(String),
}

pub(crate) enum Request {
    Language(Reply<String>),
    Screen(Reply<(i32, i32)>),
    Directory(String, Reply<Option<String>>),
    Menu(Menu, Reply<Chosen>),
    MenuClosed(u32),
    Input(Input, Reply<String>),
    Message(MessageBox, Reply<Button>),
    Hint(Hint),
    HintClosed(u32),
    Panel(Panel),
    Progress(Progress),
    PanelClosed(u32),
    View(Option<View>),
    Listen(Duration),
    Play(Video, Reply<Played>),
    StartPlugin(String, Reply<()>),
    HasBrowser(Reply<bool>),
    Page(Page, Reply<bool>),
    Ended(Outcome),
}

/// The plugin's end of the connection.
pub(crate) struct Link {
    pub abort: Arc<Abort>,
    pub commands: Box<dyn Commands>,
    requests: Sender<Request>,
    notify: Box<dyn Fn() + Send>,
    keys: Receiver<Option<Key>>,
    presses: Sender<Option<Key>>,
}

impl Link {
    pub fn send(&self, request: Request) {
        // the app may have dropped the plugin; it is being aborted then
        let _ = self.requests.send(request);
        (self.notify)();
    }

    /// Waits for the answer; None when the dialog was cancelled or the plugin aborted.
    pub fn ask<T: Send + 'static>(&self, request: impl FnOnce(Reply<T>) -> Request) -> Option<T> {
        let (tx, rx) = channel();
        let wake = tx.clone();
        let _waiting = self.abort.during(move || drop(wake.send(None)))?;
        self.send(request(Reply(tx)));
        rx.recv().ok().flatten()
    }

    /// The next key the viewer presses in this time.
    pub fn listen(&self, time: Duration) -> Option<Key> {
        self.send(Request::Listen(time));
        let wake = self.presses.clone();
        let _waiting = self.abort.during(move || {
            let _ = wake.send(None);
        })?;
        self.keys.recv_timeout(time).ok().flatten()
    }
}

/// A running plugin. Dropping it aborts the script.
pub struct Plugin {
    requests: Receiver<Request>,
    abort: Arc<Abort>,
    presses: Sender<Option<Key>>,
}

impl Plugin {
    /// Runs `script` on a thread of its own. `notify` is called there whenever
    /// [`pump`](Self::pump) has something to do, to wake the main loop.
    pub fn start(
        script: impl Into<PathBuf>,
        commands: impl Commands + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        Self::start_with(script, Vec::new(), commands, notify)
    }

    /// The same with arguments, which the script finds in `arg`.
    pub fn start_with(
        script: impl Into<PathBuf>,
        args: Vec<String>,
        commands: impl Commands + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let script = script.into();
        let (tx, requests) = channel();
        let abort = Arc::new(Abort::default());
        let (presses, keys) = channel();
        let link = Link {
            abort: abort.clone(),
            commands: Box::new(commands),
            requests: tx,
            notify: Box::new(notify),
            keys,
            presses: presses.clone(),
        };
        thread::Builder::new().name("plugin".into()).spawn(move || api::run(link, script, args))?;
        Ok(Self { requests, abort, presses })
    }

    /// Hands what the plugin has asked for to the host, without waiting. Returns how the plugin
    /// ended, once it has; dialogs still open after an abort are the app's to take down.
    pub fn pump(&mut self, host: &mut dyn Host) -> Option<Outcome> {
        loop {
            match self.requests.try_recv() {
                Ok(Request::Language(reply)) => reply.send(host.language()),
                Ok(Request::Screen(reply)) => reply.send(host.screen()),
                Ok(Request::Directory(name, reply)) => reply.send(host.directory(&name)),
                Ok(Request::Menu(menu, reply)) => host.menu(menu, reply),
                Ok(Request::MenuClosed(id)) => host.menu_closed(id),
                Ok(Request::Input(input, reply)) => host.input(input, reply),
                Ok(Request::Message(message, reply)) => host.message(message, reply),
                Ok(Request::Hint(hint)) => host.hint(hint),
                Ok(Request::HintClosed(id)) => host.hint_closed(id),
                Ok(Request::Panel(panel)) => host.panel(panel),
                Ok(Request::Progress(progress)) => host.progress(progress),
                Ok(Request::PanelClosed(id)) => host.panel_closed(id),
                Ok(Request::View(view)) => host.view(view),
                Ok(Request::Listen(time)) => host.listen(time),
                Ok(Request::Play(video, reply)) => host.play(video, reply),
                Ok(Request::StartPlugin(name, reply)) => host.start_plugin(name, reply),
                Ok(Request::HasBrowser(reply)) => reply.send(host.has_browser()),
                Ok(Request::Page(page, reply)) => host.page(page, reply),
                Ok(Request::Ended(outcome)) => return Some(outcome),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    return Some(Outcome::Failed("the plugin thread is gone".into()));
                }
            }
        }
    }

    /// A key while the plugin listens.
    pub fn press(&self, key: Key) {
        // it may have ended meanwhile
        let _ = self.presses.send(Some(key));
    }

    pub fn abort(&self) {
        self.abort.fire();
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.abort.fire();
    }
}
