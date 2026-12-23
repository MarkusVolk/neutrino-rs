//! Videos, and what a script loads from the web.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use mlua::{Lua, LuaString, Result, Table, UserData, UserDataMethods, Value, Variadic};

use crate::api::{aborted, check_keys, missing, strict, text};
use crate::plugin::{Link, Request};
use crate::{Played, Video, quoted};

const OK: i64 = 0;
const NO_ADDRESS: i64 = 2;
const FAILED: i64 = 4;

pub(crate) fn register(lua: &Lua, link: &Rc<Link>) -> Result<()> {
    let globals = lua.globals();

    let states = lua.create_table()?;
    for (name, state) in [("NORMAL", 0), ("STOP", 1), ("NEXT", 2), ("PREV", 3), ("LEAVE_ALL", 4)] {
        states.set(name, state)?;
    }
    globals.set("PLAYSTATE", strict(lua, "PLAYSTATE", states)?)?;
    let video = lua.create_table()?;
    let l = link.clone();
    video.set(
        "new",
        lua.create_function(move |_, ()| Ok(ScriptVideo { link: l.clone(), skips: RefCell::default() }))?,
    )?;
    globals.set("video", strict(lua, "video", video)?)?;

    let results = lua.create_table()?;
    for (name, result) in [("OK", OK), ("ERR_NO_URL", NO_ADDRESS), ("ERR_CURL", FAILED)] {
        results.set(name, result)?;
    }
    globals.set("CURL", strict(lua, "CURL", results)?)?;
    let curl = lua.create_table()?;
    let l = link.clone();
    curl.set("new", lua.create_function(move |_, ()| Ok(Curl(l.clone())))?)?;
    globals.set("curl", strict(lua, "curl", curl)?)
}

struct ScriptVideo {
    link: Rc<Link>,
    /// For the next video only.
    skips: RefCell<Vec<(Duration, Duration)>>,
}

fn seconds(number: f64) -> Duration {
    Duration::try_from_secs_f64(number).unwrap_or_default()
}

impl UserData for ScriptVideo {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // here the script always goes on after one video
        methods.add_method("setSinglePlay", |_, _, _: Option<bool>| Ok(()));
        methods.add_method("setSkipRanges", |_, this, parts: Vec<Vec<f64>>| {
            let part = |part: &Vec<f64>| part.first().zip(part.get(1)).map(|(from, to)| (seconds(*from), seconds(*to)));
            *this.skips.borrow_mut() = parts.iter().filter_map(part).filter(|(from, to)| from < to).collect();
            Ok(())
        });
        methods.add_method("PlayFile", |_, this, texts: Variadic<LuaString>| {
            let text = |at: usize| texts.get(at).map(|text| text.to_string_lossy()).unwrap_or_default();
            if text(1).is_empty() {
                return Err(missing("PlayFile", "a video without an address"));
            }
            let video = Video {
                title: text(0),
                address: text(1),
                sound: text(4),
                about: vec![text(2), text(3)].into_iter().filter(|text| !text.is_empty()).collect(),
                skips: this.skips.take(),
            };
            let played = this.link.ask(|reply| Request::Play(video, reply));
            if this.link.abort.is_set() {
                return Err(aborted());
            }
            Ok(match played {
                None | Some(Played::ToTheEnd) => 0,
                Some(Played::Stopped) => 1,
                Some(Played::LeaveAll) => 4,
            })
        });
    }
}

/// Loads with the program of the same name.
struct Curl(Rc<Link>);

impl UserData for Curl {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("download", |lua, this, t: Table| this.download(lua, &t));
    }
}

impl Curl {
    fn download(&self, lua: &Lua, t: &Table) -> Result<(i64, Value)> {
        let known = [
            "url",
            "o",
            "outputfile",
            "A",
            "userAgent",
            "P",
            "postfields",
            "data",
            "httpheader",
            "connectTimeout",
            // these are followed anyway
            "followRedir",
            "maxRedirs",
            "ipv4",
            "s",
            "silent",
            "v",
            "verbose",
        ];
        check_keys("curl", t, &known)?;
        let either = |a, b| Ok::<_, mlua::Error>(text(t, a)?.or(text(t, b)?));
        let told = |code, text: &str| Ok((code, Value::String(lua.create_string(text)?)));
        let Some(address) = text(t, "url")?.filter(|address| !address.is_empty()) else {
            return told(NO_ADDRESS, "no url given.");
        };
        let time: u64 = t.get::<Option<u64>>("connectTimeout")?.unwrap_or(20);
        let mut command = format!(
            "curl -sSfLg --compressed --proto '=http,https' --max-redirs 20 --connect-timeout {time} --max-time {}",
            4 * time
        );
        if t.get::<Option<bool>>("ipv4")? == Some(true) {
            command.push_str(" -4");
        }
        let mut add = |option: &str, value: &str| command.push_str(&format!(" {option} {}", quoted(value)));
        if let Some(agent) = either("A", "userAgent")? {
            add("-A", &agent);
        }
        if let Some(body) = either("P", "postfields")?.or(text(t, "data")?).filter(|body| !body.is_empty()) {
            add("--data-raw", &body);
        }
        for header in t.get::<Option<Vec<String>>>("httpheader")?.unwrap_or_default() {
            add("-H", &header);
        }
        if let Some(file) = either("o", "outputfile")? {
            add("-o", &file);
        }
        add("--url", &address);
        command.push_str(" 2>&1");
        let output = self.0.commands.run(OsStr::new(&command), &self.0.abort)?;
        if self.0.abort.is_set() {
            return Err(aborted());
        }
        let code = if output.code == 0 { OK } else { FAILED };
        Ok((code, Value::String(lua.create_string(output.stdout)?)))
    }
}
