use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use crate::{Abort, Button, Commands, Hint, Host, Input, Menu, MessageBox, Page, Reply, api};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Finished,
    Aborted,
    /// The script stopped with this error.
    Failed(String),
}

pub(crate) enum Request {
    Language(Reply<String>),
    Menu(Menu, Reply<usize>),
    MenuClosed(u32),
    Input(Input, Reply<String>),
    Message(MessageBox, Reply<Button>),
    Hint(Hint),
    HintClosed(u32),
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
}

/// A running plugin. Dropping it aborts the script.
pub struct Plugin {
    requests: Receiver<Request>,
    abort: Arc<Abort>,
}

impl Plugin {
    /// Runs `script` on a thread of its own. `notify` is called there whenever
    /// [`pump`](Self::pump) has something to do, to wake the main loop.
    pub fn start(
        script: impl Into<PathBuf>,
        commands: impl Commands + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let script = script.into();
        let (tx, requests) = channel();
        let abort = Arc::new(Abort::default());
        let link = Link { abort: abort.clone(), commands: Box::new(commands), requests: tx, notify: Box::new(notify) };
        thread::Builder::new().name("plugin".into()).spawn(move || api::run(link, script))?;
        Ok(Self { requests, abort })
    }

    /// Hands what the plugin has asked for to the host, without waiting. Returns how the plugin
    /// ended, once it has; dialogs still open after an abort are the app's to take down.
    pub fn pump(&mut self, host: &mut dyn Host) -> Option<Outcome> {
        loop {
            match self.requests.try_recv() {
                Ok(Request::Language(reply)) => reply.send(host.language()),
                Ok(Request::Menu(menu, reply)) => host.menu(menu, reply),
                Ok(Request::MenuClosed(id)) => host.menu_closed(id),
                Ok(Request::Input(input, reply)) => host.input(input, reply),
                Ok(Request::Message(message, reply)) => host.message(message, reply),
                Ok(Request::Hint(hint)) => host.hint(hint),
                Ok(Request::HintClosed(id)) => host.hint_closed(id),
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

    pub fn abort(&self) {
        self.abort.fire();
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.abort.fire();
    }
}
