//! Devices that were allowed on the TV: by the code it shows, or by a question it asks.
//! File: docs/contracts/files.md, section 1.13.

use crate::surroundings::Surroundings;
use crate::text::{cut, hex, same_secret};
use crate::{json, random};
use serde::Serialize;
use serde_json::ser::{PrettyFormatter, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const MOST_DEVICES: usize = 32;
/// How long the code on the TV is good, in seconds.
pub const CODE_LIFETIME: i64 = 300;
const CODE_TRIES: u32 = 10;
/// Without characters that are taken for one another.
const CODE_LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
/// How long the TV asks.
pub const ASK_TIME: i64 = 120;
/// No question for so long after a no or none at all.
const QUIET: i64 = 30;
const NAME: usize = 64;
/// The file is not written for every request of a device.
const SAVE_USE_EVERY: i64 = 3600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created: i64,
    pub last_used: i64,
}

/// A question for the viewer. It is asked on the TV only: no program may see or answer it, No is preselected, and it
/// goes away by itself after `ASK_TIME`.
pub struct Question {
    pub about: About,
    answer: Option<Box<dyn FnOnce(bool) + Send>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// A device wants to be paired. It shows the same digits.
    Pairing { name: String, client: IpAddr, digits: String },
    /// An assistant wants to operate the box; `host` is where it lives.
    Assistant { name: String, host: String },
}

impl Question {
    pub(crate) fn new(about: About, answer: impl FnOnce(bool) + Send + 'static) -> Self {
        Self { about, answer: Some(Box::new(answer)) }
    }

    pub fn answer(mut self, yes: bool) {
        self.answer.take().into_iter().for_each(|answer| answer(yes));
    }
}

/// One that is thrown away was not answered with yes.
impl Drop for Question {
    fn drop(&mut self) {
        self.answer.take().into_iter().for_each(|answer| answer(false));
    }
}

/// Puts a question on the TV and returns at once; false if the TV cannot ask now.
pub trait Viewer: Send + Sync {
    fn ask(&self, question: Question) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Pending,
    /// The token of the new device.
    Allowed(String),
    Refused,
    Unknown,
}

pub struct Pairing {
    file: PathBuf,
    surroundings: Arc<dyn Surroundings>,
    state: Mutex<State>,
}

struct State {
    devices: Vec<Stored>,
    /// All the file says besides them.
    rest: Map<String, Value>,
    code: Option<Code>,
    used_code: String,
    asked: HashMap<String, Asked>,
    quiet_until: i64,
}

struct Stored {
    device: Device,
    /// SHA-256 of the token; the token itself is with the device only.
    hash: String,
    saved_use: i64,
    raw: Map<String, Value>,
}

struct Code {
    text: String,
    until: i64,
    tries: u32,
}

struct Asked {
    name: String,
    started: i64,
    answer: Answer,
}

fn sha256(text: &str) -> String {
    hex(&Sha256::digest(text))
}

/// The token that shows that a request comes from the page of the device itself.
pub fn csrf_of(token: &str) -> String {
    sha256(&format!("csrf:{token}"))[..32].into()
}

impl Pairing {
    pub fn new(file: impl Into<PathBuf>, surroundings: Arc<dyn Surroundings>) -> Self {
        let file = file.into();
        let mut rest = json::load(&file);
        let devices = match rest.remove("devices") {
            Some(Value::Array(list)) => list.into_iter().filter_map(Stored::read).collect(),
            _ => Vec::new(),
        };
        let (code, used_code, asked, quiet_until) = (None, String::new(), HashMap::new(), i64::MIN);
        Self { file, surroundings, state: Mutex::new(State { devices, rest, code, used_code, asked, quiet_until }) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The device of a token; marks it used.
    pub fn device_of(&self, token: &str) -> Option<Device> {
        if token.len() != 64 {
            return None;
        }
        let hash = sha256(token);
        let now = self.surroundings.now();
        let mut state = self.state();
        let found = state.devices.iter_mut().find(|stored| same_secret(&stored.hash, &hash))?;
        found.device.last_used = now;
        let device = found.device.clone();
        if (now - found.saved_use).abs() > SAVE_USE_EVERY {
            // the device is paired all the same if this does not work
            let _ = self.save(&mut state);
        }
        Some(device)
    }

    pub fn devices(&self) -> Vec<Device> {
        self.state().devices.iter().map(|stored| stored.device.clone()).collect()
    }

    /// The token of a new device, None if it could not be kept.
    pub fn add(&self, name: &str) -> Option<String> {
        self.add_to(&mut self.state(), name)
    }

    fn add_to(&self, state: &mut State, name: &str) -> Option<String> {
        let (token, id) = (random::hex::<32>().ok()?, random::hex::<6>().ok()?);
        let now = self.surroundings.now();
        let device = Device { id, name: shown(name), created: now, last_used: now };
        // the one that was not used for the longest time makes room
        let mut gone = None;
        if state.devices.len() >= MOST_DEVICES {
            let oldest = (0..state.devices.len()).min_by_key(|&i| state.devices[i].device.last_used);
            gone = oldest.map(|i| (i, state.devices.remove(i)));
        }
        state.devices.push(Stored { device, hash: sha256(&token), saved_use: now, raw: Map::new() });
        if self.save(state).is_err() {
            state.devices.pop();
            if let Some((at, stored)) = gone {
                state.devices.insert(at, stored);
            }
            return None;
        }
        Some(token)
    }

    /// Whether there was such a device.
    pub fn remove(&self, id: &str) -> bool {
        let mut state = self.state();
        let Some(at) = state.devices.iter().position(|stored| stored.device.id == id) else { return false };
        state.devices.remove(at);
        let _ = self.save(&mut state);
        true
    }

    pub fn remove_all(&self) {
        let mut state = self.state();
        state.devices.clear();
        let _ = self.save(&mut state);
    }

    fn save(&self, state: &mut State) -> std::io::Result<()> {
        let mut root = state.rest.clone();
        root.insert("devices".into(), state.devices.iter().map(Stored::write).collect());
        let mut text = Vec::new();
        root.serialize(&mut Serializer::with_formatter(&mut text, PrettyFormatter::with_indent(b"\t")))?;
        text.push(b'\n');
        json::save(&self.file, &text)?;
        state.devices.iter_mut().for_each(|stored| stored.saved_use = stored.device.last_used);
        Ok(())
    }

    /// A new code for the TV to show. It ends the one before and works once.
    pub fn new_code(&self) -> std::io::Result<String> {
        let mut text = String::new();
        while text.len() < 10 {
            // numbers that would make some letters more likely are left out
            let [byte] = random::bytes::<1>()?;
            let at = usize::from(byte);
            if at < 256 / CODE_LETTERS.len() * CODE_LETTERS.len() {
                text.push(CODE_LETTERS[at % CODE_LETTERS.len()].into());
            }
        }
        let until = self.surroundings.steady() + CODE_LIFETIME;
        self.state().code = Some(Code { text: text.clone(), until, tries: 0 });
        Ok(text)
    }

    /// Somebody used the code, so the TV can stop showing it.
    pub fn code_was_used(&self, code: &str) -> bool {
        !code.is_empty() && self.state().used_code == code
    }

    /// True once for the right code, while it is good. Guessing ends it.
    pub fn take_code(&self, given: &str) -> bool {
        let now = self.surroundings.steady();
        let mut state = self.state();
        let Some(code) = state.code.as_mut().filter(|code| now <= code.until) else { return false };
        code.tries += 1;
        if code.tries > CODE_TRIES {
            state.code = None;
            return false;
        }
        if !same_secret(given, &code.text) {
            return false;
        }
        state.used_code = given.into();
        state.code = None;
        true
    }

    /// Asks on the TV whether a device may be paired. The answer has an id to wait with and the digits both show;
    /// None while the TV asks already, or shortly after it was told no.
    pub fn ask(self: &Arc<Self>, name: &str, client: IpAddr, viewer: &dyn Viewer) -> Option<(String, String)> {
        let id = random::hex::<16>().ok()?;
        let digits = format!("{:04}", u32::from_le_bytes(random::bytes().ok()?) % 10_000);
        let name = shown(name);
        let now = self.surroundings.steady();
        {
            let mut state = self.state();
            state.asked.retain(|_, asked| now - asked.started <= ASK_TIME + 60);
            if now < state.quiet_until || state.asked.values().any(|asked| asked.answer == Answer::Pending) {
                return None;
            }
            state.asked.insert(id.clone(), Asked { name: name.clone(), started: now, answer: Answer::Pending });
        }
        let (own, of) = (self.clone(), id.clone());
        let about = About::Pairing { name, client, digits: digits.clone() };
        if !viewer.ask(Question::new(about, move |yes| own.answered(&of, yes))) {
            let mut state = self.state();
            state.asked.remove(&id);
            // nobody said no
            state.quiet_until = i64::MIN;
            return None;
        }
        Some((id, digits))
    }

    fn answered(&self, id: &str, yes: bool) {
        let mut state = self.state();
        let pending = state.asked.get(id).filter(|asked| asked.answer == Answer::Pending);
        let Some(name) = pending.map(|asked| asked.name.clone()) else { return };
        let token = if yes { self.add_to(&mut state, &name) } else { None };
        if !yes {
            state.quiet_until = self.surroundings.steady() + QUIET;
        }
        if let Some(asked) = state.asked.get_mut(id) {
            asked.answer = token.map_or(Answer::Refused, Answer::Allowed);
        }
    }

    /// What the viewer said so far; an answer is given out once.
    pub fn answer(&self, id: &str) -> Answer {
        let now = self.surroundings.steady();
        let mut state = self.state();
        match state.asked.get(id) {
            None => Answer::Unknown,
            Some(asked) if asked.answer == Answer::Pending && now - asked.started <= ASK_TIME + 30 => Answer::Pending,
            Some(_) => match state.asked.remove(id).map(|asked| asked.answer) {
                Some(Answer::Pending) | None => Answer::Refused,
                Some(answer) => answer,
            },
        }
    }
}

fn shown(name: &str) -> String {
    // on the TV a line break could make a text look like one of the box
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if name.trim().is_empty() { "Device".into() } else { cut(&name, NAME).into() }
}

impl Stored {
    fn read(value: Value) -> Option<Self> {
        let number = |name| value[name].as_i64().unwrap_or(0);
        let (id, name, hash) = (json::text(&value, "id"), json::text(&value, "name"), json::text(&value, "hash"));
        let device = Device { id, name, created: number("created"), last_used: number("last_used") };
        if device.id.is_empty() || hash.len() != 64 {
            return None;
        }
        let Value::Object(raw) = value else { return None };
        Some(Self { saved_use: device.last_used, device, hash, raw })
    }

    fn write(&self) -> Value {
        let mut raw = self.raw.clone();
        let Device { id, name, created, last_used } = &self.device;
        raw.insert("id".into(), id.as_str().into());
        raw.insert("name".into(), name.as_str().into());
        raw.insert("created".into(), (*created).into());
        raw.insert("last_used".into(), (*last_used).into());
        raw.insert("hash".into(), self.hash.as_str().into());
        Value::Object(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surroundings::fake::Fake;
    use crate::testdir::TestDir;
    use std::os::unix::fs::PermissionsExt;

    const CLIENT: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 0, 9));

    #[derive(Default)]
    struct Tv {
        questions: Mutex<Vec<Question>>,
        off: bool,
    }

    impl Viewer for Tv {
        fn ask(&self, question: Question) -> bool {
            if !self.off {
                self.questions.lock().unwrap().push(question);
            }
            !self.off
        }
    }

    impl Tv {
        fn say(&self, yes: bool) -> About {
            let question = self.questions.lock().unwrap().pop().unwrap();
            let about = question.about.clone();
            question.answer(yes);
            about
        }
    }

    fn pairing() -> (Arc<Pairing>, Arc<Fake>, TestDir) {
        let (dir, world) = (TestDir::new(), Arc::new(Fake::default()));
        (Arc::new(Pairing::new(dir.path().join("web-devices.json"), world.clone())), world, dir)
    }

    #[test]
    fn kept_in_the_file() {
        let (pairing, world, dir) = pairing();
        let file = dir.path().join("web-devices.json");
        let token = pairing.add("phone").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains(&token) && text.starts_with("{\n\t\"devices\": [\n\t\t{\n\t\t\t\"created\": 1800000000,")
        );
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);

        dir.write("web-devices.json", text.replace("\"id\"", "\"later\": 1, \"id\"").replacen('{', "{\"more\": 2,", 1));
        let again = Pairing::new(&file, world.clone());
        let device = again.device_of(&token).unwrap();
        assert_eq!((device.name.as_str(), device.id.len()), ("phone", 12));
        // the use is written once an hour, and what is not known here stays
        world.pass(3600);
        again.device_of(&token).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("1800003600"));
        world.pass(1);
        again.device_of(&token).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(["1800003601", "later", "more"].iter().all(|part| text.contains(part)));

        assert!(again.device_of(&"0".repeat(64)).is_none() && again.device_of("").is_none());
        assert!(again.remove(&device.id) && !again.remove(&device.id));
        assert!(again.device_of(&token).is_none());
        assert!(Pairing::new(&file, world).devices().is_empty());
    }

    #[test]
    fn a_broken_file_is_set_aside() {
        let (_, world, dir) = pairing();
        let file = dir.write("web-devices.json", "{ broken");
        let pairing = Pairing::new(&file, world.clone());
        pairing.add("x").unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("web-devices.json.broken")).unwrap(), "{ broken");
        dir.write("web-devices.json", r#"{"devices":[1,{"id":"a"},{"id":"","hash":""},{"id":{},"hash":[]}]}"#);
        assert!(Pairing::new(&file, world.clone()).devices().is_empty());
        // one that cannot be stored is none
        let pairing = Pairing::new("/proc/none/file", world);
        assert!(pairing.add("x").is_none() && pairing.devices().is_empty());
    }

    #[test]
    fn the_oldest_makes_room() {
        let (pairing, world, _dir) = pairing();
        let tokens: Vec<String> = (0..MOST_DEVICES)
            .map(|i| {
                world.pass(1);
                pairing.add(&i.to_string()).unwrap()
            })
            .collect();
        world.pass(1);
        pairing.device_of(&tokens[0]).unwrap();
        pairing.add(&"ä".repeat(40)).unwrap();
        assert_eq!(pairing.devices().len(), MOST_DEVICES);
        assert!(pairing.device_of(&tokens[0]).is_some() && pairing.device_of(&tokens[1]).is_none());
        assert_eq!(pairing.devices()[MOST_DEVICES - 1].name, "ä".repeat(32));
        pairing.remove_all();
        assert!(pairing.devices().is_empty());
    }

    #[test]
    fn codes() {
        let (pairing, world, _dir) = pairing();
        assert!(!pairing.take_code(""));
        let first = pairing.new_code().unwrap();
        assert!(first.len() == 10 && first.bytes().all(|b| CODE_LETTERS.contains(&b)));
        let second = pairing.new_code().unwrap();
        assert!(!pairing.take_code(&first) && !pairing.code_was_used(&second));
        assert!(pairing.take_code(&second) && pairing.code_was_used(&second));
        assert!(!pairing.take_code(&second) && !pairing.code_was_used(""));

        let late = pairing.new_code().unwrap();
        world.pass(CODE_LIFETIME + 1);
        assert!(!pairing.take_code(&late));

        let guessed = pairing.new_code().unwrap();
        assert!((0..CODE_TRIES).all(|_| !pairing.take_code("wrong")));
        assert!(!pairing.take_code(&guessed) && !pairing.take_code(&guessed));
    }

    #[test]
    fn asked_on_the_tv() {
        let (pairing, world, _dir) = pairing();
        let tv = Tv::default();
        let (id, digits) = pairing.ask("pho\nne", CLIENT, &tv).unwrap();
        assert!(digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(pairing.answer(&id), Answer::Pending);
        assert!(pairing.ask("other", CLIENT, &tv).is_none());
        assert_eq!(tv.say(true), About::Pairing { name: "pho ne".into(), client: CLIENT, digits });
        let Answer::Allowed(token) = pairing.answer(&id) else { panic!() };
        assert_eq!(pairing.device_of(&token).unwrap().name, "pho ne");
        // given out once
        assert_eq!(pairing.answer(&id), Answer::Unknown);

        let (id, _) = pairing.ask("", CLIENT, &tv).unwrap();
        assert!(matches!(tv.say(false), About::Pairing { name, .. } if name == "Device"));
        assert_eq!((pairing.answer(&id), pairing.answer(&id)), (Answer::Refused, Answer::Unknown));
        world.pass(QUIET - 1);
        assert!(pairing.ask("x", CLIENT, &tv).is_none());
        world.pass(1);
        // no answer at all
        let (id, _) = pairing.ask("x", CLIENT, &tv).unwrap();
        world.pass(ASK_TIME + 30);
        assert_eq!(pairing.answer(&id), Answer::Pending);
        world.pass(1);
        assert_eq!(pairing.answer(&id), Answer::Refused);
        // a yes that comes too late pairs nobody
        tv.say(true);
        assert_eq!(pairing.devices().len(), 1);
    }

    #[test]
    fn a_tv_that_cannot_ask() {
        let (pairing, _world, _dir) = pairing();
        assert!(pairing.ask("x", CLIENT, &Tv { off: true, ..Tv::default() }).is_none());
        let tv = Tv::default();
        let (id, _) = pairing.ask("x", CLIENT, &tv).unwrap();
        tv.questions.lock().unwrap().clear();
        assert_eq!(pairing.answer(&id), Answer::Refused);
    }
}
