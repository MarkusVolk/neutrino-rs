//! A service on the system bus that shows its objects.

use dbus::arg::{AppendAll, PropMap, RefArg, Variant};
use dbus::blocking::LocalConnection;
use dbus::blocking::stdintf::org_freedesktop_dbus::{ObjectManager, Properties};
use dbus::channel::{MatchingReceiver, Sender, Token};
use dbus::message::MatchRule;
use dbus::{Error, Message, Path};
use std::collections::HashMap;
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(10);

type Objects = HashMap<Path<'static>, HashMap<String, PropMap>>;

pub(crate) struct Bus {
    connection: LocalConnection,
    service: &'static str,
    objects: Objects,
}

impl Bus {
    pub fn new(service: &'static str) -> Option<Self> {
        let connection = LocalConnection::new_system().ok()?;
        Some(Self { connection, service, objects: Objects::new() })
    }

    /// Looks at all objects anew.
    pub fn refresh(&mut self) -> bool {
        let objects = self.connection.with_proxy(self.service, "/", SHORT).get_managed_objects();
        let is_there = objects.is_ok();
        self.objects = objects.unwrap_or_default();
        is_there
    }

    /// Those that have this interface.
    pub fn with(&self, interface: &str) -> impl Iterator<Item = &Path<'static>> {
        self.objects.iter().filter(move |(_, has)| has.contains_key(interface)).map(|(path, _)| path)
    }

    fn value(&self, path: &Path<'static>, interface: &str, name: &str) -> Option<&dyn RefArg> {
        self.objects.get(path)?.get(interface)?.get(name).map(|Variant(value)| &**value)
    }

    pub fn text(&self, path: &Path<'static>, interface: &str, name: &str) -> String {
        self.value(path, interface, name).and_then(|value| value.as_str()).unwrap_or_default().to_owned()
    }

    pub fn number(&self, path: &Path<'static>, interface: &str, name: &str) -> Option<i64> {
        self.value(path, interface, name)?.as_i64()
    }

    pub fn is(&self, path: &Path<'static>, interface: &str, name: &str) -> bool {
        self.number(path, interface, name) == Some(1)
    }

    /// Meanwhile the agent answers.
    pub fn call(
        &self,
        path: &Path,
        (interface, method): (&str, &str),
        args: impl AppendAll,
        time: Duration,
    ) -> Result<(), Error> {
        self.connection.with_proxy(self.service, path, time).method_call(interface, method, args)
    }

    pub fn call_short(&self, path: &Path, method: (&str, &str), args: impl AppendAll) -> Result<(), Error> {
        self.call(path, method, args, SHORT)
    }

    pub fn ask<R: dbus::arg::ReadAll>(&self, path: &Path, (interface, method): (&str, &str)) -> Option<R> {
        self.connection.with_proxy(self.service, path, SHORT).method_call(interface, method, ()).ok()
    }

    pub fn set(&self, path: &Path, interface: &str, name: &str, on: bool) -> Result<(), Error> {
        self.connection.with_proxy(self.service, path, SHORT).set(interface, name, on)
    }

    pub fn wait(&self, time: Duration) {
        let _ = self.connection.process(time);
    }

    /// Answers calls to this object, but only those of the service. `answer` gets the interface-less name.
    pub fn serve(
        &self,
        path: &'static str,
        mut answer: impl FnMut(&Message, &str) -> Message + 'static,
    ) -> Option<Token> {
        let bus = self.connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", SHORT);
        let (owner,): (String,) = bus.method_call("org.freedesktop.DBus", "GetNameOwner", (self.service,)).ok()?;
        let mut rule = MatchRule::new_method_call();
        rule.path = Some(path.into());
        let receive = move |message: Message, connection: &LocalConnection| {
            let is_theirs = message.sender().is_some_and(|sender| *sender == *owner);
            let reply = match message.member().map(|member| member.to_string()) {
                Some(member) if is_theirs => answer(&message, &member),
                _ => refusal(&message, "org.freedesktop.DBus.Error.AccessDenied"),
            };
            if !message.get_no_reply() {
                let _ = connection.send(reply);
            }
            true
        };
        Some(self.connection.start_receive(rule, Box::new(receive)))
    }

    pub fn stop_serving(&self, token: Token) {
        self.connection.stop_receive(token);
    }
}

pub(crate) fn refusal(message: &Message, name: &str) -> Message {
    let name = dbus::strings::ErrorName::new(name).unwrap_or_else(|_| "org.freedesktop.DBus.Error.Failed".into());
    message.error(&name, c"")
}
