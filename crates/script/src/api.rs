//! The part of the old Lua API (1.103) that is provided. What is missing raises an error in the
//! script instead of being ignored, so that a gap shows.

#[cfg(panic = "abort")]
compile_error!("an error in a script would end the whole program");

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use mlua::{Error, HookTriggers, Lua, LuaString, Result, Table, UserData, UserDataMethods, Value, VmState};

use crate::menu::ScriptMenu;
use crate::plugin::{Link, Request};
use crate::{Abort, Button, Hint, Key, MessageBox, Outcome, Page, files, media, programs, screen};

const NONE: i64 = 0;
pub(crate) const REPAINT: i64 = 1;
pub(crate) const EXIT: i64 = 2;
pub(crate) const EXIT_ALL: i64 = 4;
const EXIT_REPAINT: i64 = 5;

/// Bounds the delay of an abort in a busy script.
const HOOK_INSTRUCTIONS: u32 = 10_000;

pub(crate) fn run(link: Link, script: PathBuf, args: Vec<String>) {
    let link = Rc::new(link);
    let result = execute(&link, script, args);
    // the Lua state is gone here, and the hints it still had are closed
    link.send(Request::Ended(match result {
        _ if link.abort.is_set() => Outcome::Aborted,
        Ok(None) => Outcome::Finished,
        Ok(Some(text)) => Outcome::Said(text),
        Err(e) => Outcome::Failed(e.to_string()),
    }));
}

fn execute(link: &Rc<Link>, script: PathBuf, args: Vec<String>) -> Result<Option<String>> {
    let lua = Lua::new();
    // compiled code runs no hooks, and the abort needs them
    lua.load("jit.off()").exec()?;
    hook(&lua, link.abort.clone(), HOOK_INSTRUCTIONS)?;
    register(&lua, link)?;
    let arg = lua.create_table()?;
    arg.set(0, script.to_string_lossy().into_owned())?;
    for (at, text) in args.into_iter().enumerate() {
        arg.set(at + 1, text)?;
    }
    lua.globals().set("arg", arg)?;
    let said: mlua::Value = lua.load(script).call(())?;
    let text = said.as_string().map(|text| text.to_string_lossy());
    Ok(text.filter(|text| !text.is_empty()))
}

fn hook(lua: &Lua, abort: Arc<Abort>, instructions: u32) -> Result<()> {
    lua.set_global_hook(HookTriggers::new().every_nth_instruction(instructions), move |lua, _| {
        if !abort.is_set() {
            return Ok(VmState::Continue);
        }
        // from now on at every instruction, or a pcall in a loop could catch each error
        if instructions > 1 {
            hook(lua, abort.clone(), 1)?;
        }
        Err(aborted())
    })
}

pub(crate) fn aborted() -> Error {
    Error::runtime("aborted")
}

fn register(lua: &Lua, link: &Rc<Link>) -> Result<()> {
    let globals = lua.globals();

    let rc = lua.create_table()?;
    for (name, key, code) in KEYS {
        rc.set(name, code)?;
        debug_assert_eq!(self::key(code), Some(key));
    }
    for n in 0..=9 {
        rc.set(n.to_string(), code(Key::Digit(n)))?;
    }
    rc.set("timeout", TIMEOUT)?;
    globals.set("RC", strict(lua, "RC", rc)?)?;

    let returns = lua.create_table()?;
    returns.set("NONE", NONE)?;
    returns.set("REPAINT", REPAINT)?;
    returns.set("EXIT", EXIT)?;
    returns.set("EXIT_ALL", EXIT_ALL)?;
    returns.set("EXIT_REPAINT", EXIT_REPAINT)?;
    globals.set("MENU_RETURN", strict(lua, "MENU_RETURN", returns)?)?;

    let misc = lua.create_table()?;
    let l = link.clone();
    misc.set("new", lua.create_function(move |_, ()| Ok(Misc(l.clone())))?)?;
    globals.set("misc", strict(lua, "misc", misc)?)?;

    let ids = Rc::new(Cell::new(0));

    let menu = lua.create_table()?;
    let (l, next) = (link.clone(), ids.clone());
    menu.set("new", lua.create_function(move |_, t: Table| ScriptMenu::new(&l, new_id(&next), &t))?)?;
    globals.set("menu", strict(lua, "menu", menu)?)?;

    let hintbox = lua.create_table()?;
    let (l, next) = (link.clone(), ids.clone());
    hintbox.set("new", lua.create_function(move |_, t: Table| ScriptHint::new(&l, new_id(&next), &t))?)?;
    globals.set("hintbox", strict(lua, "hintbox", hintbox)?)?;

    let messagebox = lua.create_table()?;
    let l = link.clone();
    messagebox.set("exec", lua.create_function(move |_, t: Table| message(&l, &t))?)?;
    globals.set("messagebox", strict(lua, "messagebox", messagebox)?)?;

    let browser = lua.create_table()?;
    let l = link.clone();
    browser.set("available", lua.create_function(move |_, ()| l.ask(Request::HasBrowser).ok_or_else(aborted))?)?;
    let l = link.clone();
    browser.set("open", lua.create_function(move |_, t: Table| open_page(&l, &t))?)?;
    globals.set("browser", strict(lua, "browser", browser)?)?;

    programs::register(lua, link)?;
    screen::register(lua, link, &ids)?;
    files::register(lua)?;
    media::register(lua, link)
}

pub(crate) fn missing(what: &str, part: &str) -> Error {
    Error::runtime(format!("{what}: {part} is not provided"))
}

pub(crate) fn new_id(ids: &Cell<u32>) -> u32 {
    ids.set(ids.get() + 1);
    ids.get()
}

/// Reading what the table has not got raises an error.
pub(crate) fn strict(lua: &Lua, name: &'static str, table: Table) -> Result<Table> {
    let meta = lua.create_table()?;
    let index = lua.create_function(move |lua, (_, key): (Table, Value)| {
        let key = lua.coerce_string(key)?.map(|k| k.to_string_lossy()).unwrap_or_default();
        Err::<(), _>(missing(name, &key))
    })?;
    meta.set("__index", index)?;
    table.set_metatable(Some(meta))?;
    Ok(table)
}

/// The names in `RC` and the input event codes, which the old one had too.
const KEYS: [(&str, Key, i64); 18] = [
    ("red", Key::Red, 0x18e),
    ("green", Key::Green, 0x18f),
    ("yellow", Key::Yellow, 0x190),
    ("blue", Key::Blue, 0x191),
    ("ok", Key::Ok, 0x160),
    ("home", Key::Home, 102),
    ("setup", Key::Setup, 139),
    ("up", Key::Up, 103),
    ("down", Key::Down, 108),
    ("left", Key::Left, 105),
    ("right", Key::Right, 106),
    ("page_up", Key::PageUp, 104),
    ("page_down", Key::PageDown, 109),
    ("info", Key::Info, 0x166),
    ("record", Key::Record, 167),
    ("play", Key::Play, 207),
    ("stop", Key::Stop, 128),
    ("next", Key::Next, 0x197),
];

/// Instead of a key when there was none.
pub(crate) const TIMEOUT: i64 = -1;

pub(crate) fn code(key: Key) -> i64 {
    match key {
        Key::Digit(0) => 11,
        Key::Digit(n) => i64::from(n) + 1,
        _ => KEYS.iter().find(|(_, known, _)| *known == key).map_or(TIMEOUT, |(.., code)| *code),
    }
}

fn key(code: i64) -> Option<Key> {
    let digit = || (0..=9).map(Key::Digit).find(|digit| self::code(*digit) == code);
    KEYS.iter().find(|(.., known)| *known == code).map(|(_, key, _)| *key).or_else(digit)
}

/// The key a table names.
pub(crate) fn direct_key(table: &Table) -> Result<Option<Key>> {
    let code: Option<i64> = table.get("directkey")?;
    code.map(|code| key(code).ok_or_else(|| missing("directkey", &code.to_string()))).transpose()
}

pub(crate) fn check_keys(what: &str, table: &Table, known: &[&str]) -> Result<()> {
    for pair in table.pairs::<Value, Value>() {
        let name = pair?.0.to_string()?;
        if !known.contains(&name.as_str()) {
            return Err(missing(what, &name));
        }
    }
    Ok(())
}

/// A string or number, as the old `tableLookup` took it.
pub(crate) fn bytes(table: &Table, name: &str) -> Result<Option<Vec<u8>>> {
    Ok(match table.get::<Value>(name)? {
        Value::String(s) => Some(s.as_bytes().to_vec()),
        v @ (Value::Integer(_) | Value::Number(_)) => Some(v.to_string()?.into_bytes()),
        _ => None,
    })
}

/// The output of programs need not be UTF-8.
pub(crate) fn text(table: &Table, name: &str) -> Result<Option<String>> {
    Ok(bytes(table, name)?.map(|b| String::from_utf8_lossy(&b).into_owned()))
}

pub(crate) fn title(table: &Table) -> Result<String> {
    for name in ["name", "title", "caption"] {
        if let Some(title) = text(table, name)? {
            return Ok(title);
        }
    }
    Ok(String::new())
}

fn message(link: &Link, t: &Table) -> Result<&'static str> {
    check_keys("messagebox", t, &["name", "title", "caption", "text", "buttons", "default", "icon", "timeout"])?;
    let button =
        |name: String| Button::ALL.into_iter().find(|b| b.name() == name).ok_or_else(|| missing("messagebox", &name));
    let mut buttons = Vec::new();
    for name in t.get::<Option<Vec<String>>>("buttons")?.unwrap_or_default() {
        buttons.push(button(name)?);
    }
    if buttons.is_empty() {
        buttons.extend(Button::ALL);
    }
    buttons.sort_unstable();
    let message = MessageBox {
        title: title(t)?,
        text: text(t, "text")?.unwrap_or_default(),
        buttons,
        default: text(t, "default")?.map(button).transpose()?,
        time: t.get::<Option<u64>>("timeout")?.filter(|time| *time > 0).map(Duration::from_secs),
    };
    show(link, message)
}

pub(crate) fn show(link: &Link, message: MessageBox) -> Result<&'static str> {
    let answer = link.ask(|reply| Request::Message(message, reply));
    if link.abort.is_set() {
        return Err(aborted());
    }
    Ok(answer.unwrap_or(Button::Cancel).name())
}

fn open_page(link: &Link, t: &Table) -> Result<bool> {
    check_keys("browser", t, &["url", "name", "script", "resolver", "data", "hbbtv"])?;
    let get = |name| Ok::<_, Error>(text(t, name)?.unwrap_or_default());
    let page = Page {
        url: get("url")?,
        name: get("name")?,
        script: get("script")?,
        resolver: get("resolver")?,
        data: get("data")?,
        is_app: t.get::<Option<bool>>("hbbtv")?.unwrap_or(false),
    };
    if page.url.is_empty() {
        return Ok(false);
    }
    let opened = link.ask(|reply| Request::Page(page, reply));
    if link.abort.is_set() { Err(aborted()) } else { Ok(opened.unwrap_or(false)) }
}

struct Misc(Rc<Link>);

impl UserData for Misc {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getLanguage", |_, this, ()| this.0.ask(Request::Language).ok_or_else(aborted));
        methods.add_method("startPlugin", |_, this, name: LuaString| {
            let name = name.to_string_lossy();
            this.0.ask(|reply| Request::StartPlugin(name, reply));
            if this.0.abort.is_set() { Err(aborted()) } else { Ok(()) }
        });
    }
}

struct ScriptHint {
    link: Rc<Link>,
    hint: Hint,
    shown: Cell<bool>,
}

impl ScriptHint {
    fn new(link: &Rc<Link>, id: u32, t: &Table) -> Result<Self> {
        check_keys("hintbox", t, &["name", "title", "caption", "text"])?;
        let hint = Hint { id, title: title(t)?, text: text(t, "text")?.unwrap_or_default() };
        Ok(Self { link: link.clone(), hint, shown: Cell::new(false) })
    }

    fn hide(&self) {
        if self.shown.replace(false) {
            self.link.send(Request::HintClosed(self.hint.id));
        }
    }
}

impl Drop for ScriptHint {
    fn drop(&mut self) {
        self.hide();
    }
}

impl UserData for ScriptHint {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("paint", |_, this, ()| {
            this.shown.set(true);
            this.link.send(Request::Hint(this.hint.clone()));
            Ok(())
        });
        methods.add_method("hide", |_, this, ()| {
            this.hide();
            Ok(())
        });
    }
}
