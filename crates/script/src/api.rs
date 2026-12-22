//! The part of the old Lua API (1.103) that is provided. What is missing raises an error in the
//! script instead of being ignored, so that a gap shows.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use mlua::{Error, HookTriggers, Lua, LuaString, MultiValue, Result, Table, UserData, UserDataMethods, Value, VmState};

use crate::plugin::{Link, Request};
use crate::{Abort, Button, Hint, Input, Item, ItemKind, Key, Menu, MessageBox, Outcome, Page};

const NONE: i64 = 0;
const REPAINT: i64 = 1;
const EXIT: i64 = 2;
const EXIT_ALL: i64 = 4;
const EXIT_REPAINT: i64 = 5;

/// Bounds the delay of an abort in a busy script.
const HOOK_INSTRUCTIONS: u32 = 10_000;

pub(crate) fn run(link: Link, script: PathBuf) {
    let link = Rc::new(link);
    let result = execute(&link, script);
    // the Lua state is gone here, and the hints it still had are closed
    link.send(Request::Ended(match result {
        _ if link.abort.is_set() => Outcome::Aborted,
        Ok(()) => Outcome::Finished,
        Err(e) => Outcome::Failed(e.to_string()),
    }));
}

fn execute(link: &Rc<Link>, script: PathBuf) -> Result<()> {
    let lua = Lua::new();
    // compiled code runs no hooks, and the abort needs them
    lua.load("jit.off()").exec()?;
    hook(&lua, link.abort.clone(), HOOK_INSTRUCTIONS)?;
    register(&lua, link)?;
    lua.load(script).exec()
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

fn aborted() -> Error {
    Error::runtime("aborted")
}

fn register(lua: &Lua, link: &Rc<Link>) -> Result<()> {
    let globals = lua.globals();

    let rc = lua.create_table()?;
    for (name, key) in [("red", Key::Red), ("green", Key::Green), ("yellow", Key::Yellow), ("blue", Key::Blue)] {
        rc.set(name, code(key))?;
    }
    for n in 1..=9 {
        rc.set(n.to_string(), code(Key::Digit(n)))?;
    }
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
    let l = link.clone();
    hintbox.set("new", lua.create_function(move |_, t: Table| ScriptHint::new(&l, new_id(&ids), &t))?)?;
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

    // programs run through the link, so that an abort can end them
    let l = link.clone();
    let popen = lua.create_function(move |_, (command, mode): (LuaString, Option<String>)| {
        if mode.is_some_and(|m| m != "r") {
            return Err(missing("io.popen", "writing"));
        }
        let out = l.commands.run(OsStr::from_bytes(&command.as_bytes()), &l.abort)?;
        if l.abort.is_set() {
            return Err(aborted());
        }
        Ok(Pipe(RefCell::new(Some(out.stdout))))
    })?;
    globals.get::<Table>("io")?.set("popen", popen)?;
    let execute = lua.create_function(|_, _: MultiValue| Err::<(), _>(missing("os", "execute")))?;
    globals.get::<Table>("os")?.set("execute", execute)
}

fn missing(what: &str, part: &str) -> Error {
    Error::runtime(format!("{what}: {part} is not provided"))
}

fn new_id(ids: &Cell<u32>) -> u32 {
    ids.set(ids.get() + 1);
    ids.get()
}

/// Reading what the table has not got raises an error.
fn strict(lua: &Lua, name: &'static str, table: Table) -> Result<Table> {
    let meta = lua.create_table()?;
    let index = lua.create_function(move |lua, (_, key): (Table, Value)| {
        let key = lua.coerce_string(key)?.map(|k| k.to_string_lossy()).unwrap_or_default();
        Err::<(), _>(missing(name, &key))
    })?;
    meta.set("__index", index)?;
    table.set_metatable(Some(meta))?;
    Ok(table)
}

/// The input event codes, which the old `RC` had too.
fn code(key: Key) -> i64 {
    match key {
        Key::Red => 0x18e,
        Key::Green => 0x18f,
        Key::Yellow => 0x190,
        Key::Blue => 0x191,
        Key::Digit(n) => i64::from(n) + 1,
    }
}

fn key(code: i64) -> Option<Key> {
    let digits = (1..=9).map(Key::Digit);
    [Key::Red, Key::Green, Key::Yellow, Key::Blue].into_iter().chain(digits).find(|k| self::code(*k) == code)
}

fn check_keys(what: &str, table: &Table, known: &[&str]) -> Result<()> {
    for pair in table.pairs::<Value, Value>() {
        let name = pair?.0.to_string()?;
        if !known.contains(&name.as_str()) {
            return Err(missing(what, &name));
        }
    }
    Ok(())
}

/// A string or number, as the old `tableLookup` took it.
fn bytes(table: &Table, name: &str) -> Result<Option<Vec<u8>>> {
    Ok(match table.get::<Value>(name)? {
        Value::String(s) => Some(s.as_bytes().to_vec()),
        v @ (Value::Integer(_) | Value::Number(_)) => Some(v.to_string()?.into_bytes()),
        _ => None,
    })
}

/// The output of programs need not be UTF-8.
fn text(table: &Table, name: &str) -> Result<Option<String>> {
    Ok(bytes(table, name)?.map(|b| String::from_utf8_lossy(&b).into_owned()))
}

fn title(table: &Table) -> Result<String> {
    for name in ["name", "title", "caption"] {
        if let Some(title) = text(table, name)? {
            return Ok(title);
        }
    }
    Ok(String::new())
}

fn message(link: &Link, t: &Table) -> Result<&'static str> {
    check_keys("messagebox", t, &["name", "title", "caption", "text", "buttons", "default"])?;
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
    };
    show(link, message)
}

fn show(link: &Link, message: MessageBox) -> Result<&'static str> {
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

/// The global function an item calls, and what it is called with.
#[derive(Clone, Default)]
struct Action {
    function: String,
    id: Vec<u8>,
}

struct ScriptMenu {
    link: Rc<Link>,
    // an action may change the menu that runs it
    menu: RefCell<Menu>,
    actions: RefCell<Vec<Action>>,
}

impl UserData for ScriptMenu {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("addItem", |_, this, t: Table| this.add_item(&t));
        methods.add_method("exec", |lua, this, ()| this.exec(lua));
    }
}

impl ScriptMenu {
    fn new(link: &Rc<Link>, id: u32, t: &Table) -> Result<Self> {
        check_keys("menu", t, &["name", "title", "icon"])?;
        let icon = text(t, "icon")?.unwrap_or_default();
        let menu = Menu { id, title: title(t)?, icon, items: Vec::new(), selected: None };
        Ok(Self { link: link.clone(), menu: RefCell::new(menu), actions: RefCell::default() })
    }

    fn add_item(&self, t: &Table) -> Result<()> {
        check_keys("menu item", t, &["type", "name", "value", "hint", "action", "id", "directkey", "enabled"])?;
        let kind = text(t, "type")?.unwrap_or_default();
        let kind = match kind.as_str() {
            "back" => ItemKind::Back,
            "separatorline" => ItemKind::Separator,
            "forwarder" => ItemKind::Forwarder,
            "keyboardinput" => ItemKind::Keyboard,
            _ => return Err(missing("menu item", &format!("type {kind}"))),
        };
        let get = |name| Ok::<_, Error>(text(t, name)?.unwrap_or_default());
        let code: Option<i64> = t.get("directkey")?;
        let item = Item {
            kind,
            name: get("name")?,
            value: get("value")?,
            hint: get("hint")?,
            key: code.map(|c| key(c).ok_or_else(|| missing("directkey", &c.to_string()))).transpose()?,
            enabled: t.get::<Option<bool>>("enabled")?.unwrap_or(true),
        };
        self.menu.borrow_mut().items.push(item);
        self.actions.borrow_mut().push(Action { function: get("action")?, id: bytes(t, "id")?.unwrap_or_default() });
        Ok(())
    }

    fn exec(&self, lua: &Lua) -> Result<()> {
        let result = self.answer(lua);
        self.link.send(Request::MenuClosed(self.menu.borrow().id));
        if self.link.abort.is_set() { Err(aborted()) } else { result }
    }

    fn answer(&self, lua: &Lua) -> Result<()> {
        loop {
            let shown = self.menu.borrow().clone();
            let Some(index) = self.link.ask(|reply| Request::Menu(shown, reply)) else {
                return Ok(());
            };
            let Some(item) = self.menu.borrow().items.get(index).filter(|i| i.selectable()).cloned() else {
                continue;
            };
            self.menu.borrow_mut().selected = Some(index);
            let action = self.actions.borrow()[index].clone();
            let value = match item.kind {
                ItemKind::Back => return Ok(()),
                ItemKind::Separator => continue,
                ItemKind::Forwarder => None,
                ItemKind::Keyboard => {
                    let input = Input { title: item.name, text: item.value.clone() };
                    let text = self.link.ask(|reply| Request::Input(input, reply));
                    if self.link.abort.is_set() {
                        return Ok(());
                    }
                    // the old one calls the action after a cancelled input too, with the old text
                    let text = text.unwrap_or(item.value);
                    self.menu.borrow_mut().items[index].value.clone_from(&text);
                    Some(text)
                }
            };
            if matches!(self.call(lua, action, value)?, EXIT | EXIT_ALL) {
                return Ok(());
            }
        }
    }

    /// An error in an action is shown and the menu stays, as in the old one.
    fn call(&self, lua: &Lua, action: Action, value: Option<String>) -> Result<i64> {
        if action.function.is_empty() {
            return Ok(REPAINT);
        }
        let mut args = vec![lua.create_string(action.id)?];
        args.extend(value.map(|v| lua.create_string(v)).transpose()?);
        let result = lua
            .globals()
            .get::<mlua::Function>(action.function.as_str())
            .and_then(|f| f.call::<Value>(mlua::Variadic::from_iter(args)));
        match result {
            Ok(Value::Integer(n)) => Ok(n),
            Ok(Value::Number(n)) => Ok(n as i64),
            Ok(_) => Ok(REPAINT),
            Err(_) if self.link.abort.is_set() => Err(aborted()),
            Err(e) => {
                let message = MessageBox {
                    title: "Lua Script Error:".into(),
                    text: e.to_string(),
                    buttons: vec![Button::Ok],
                    default: None,
                };
                show(&self.link, message).map(|_| REPAINT)
            }
        }
    }
}

/// What `io.popen` returns: the output of a program that has ended. None once closed.
struct Pipe(RefCell<Option<Vec<u8>>>);

impl UserData for Pipe {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("read", |lua, this, format: LuaString| {
            if *format.as_bytes() != *b"*a" {
                return Err(missing("read", &format.to_string_lossy()));
            }
            let mut rest = this.0.borrow_mut();
            let rest = rest.as_mut().ok_or_else(|| Error::runtime("attempt to use a closed file"))?;
            lua.create_string(std::mem::take(rest))
        });
        // LuaJIT without its 5.2 mode returns true whatever the program did
        methods.add_method("close", |_, this, ()| Ok(this.0.borrow_mut().take().is_some()));
    }
}
