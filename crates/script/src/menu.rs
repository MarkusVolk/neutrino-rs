//! The menus of a script. They stay open while the script does what was chosen.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Error, Lua, Result, Table, UserData, UserDataMethods, Value};

use crate::api::{EXIT, EXIT_ALL, REPAINT, aborted, bytes, check_keys, direct_key, missing, show, text, title};
use crate::plugin::{Link, Request};
use crate::{Button, Chosen, Input, Item, ItemKind, Key, Menu, MessageBox};

/// The global function an item calls, and what it is called with.
#[derive(Clone, Default)]
struct Action {
    function: String,
    id: Vec<u8>,
}

impl Action {
    fn new(t: &Table) -> Result<Self> {
        Ok(Self { function: text(t, "action")?.unwrap_or_default(), id: bytes(t, "id")?.unwrap_or_default() })
    }
}

/// What a chooser offers, in the order of the keys, which are numbers.
fn options(t: &Table) -> Result<Vec<String>> {
    let mut options = Vec::new();
    for pair in t.get::<Table>("options")?.pairs::<Value, Value>() {
        let (key, value) = pair?;
        options.push((key.to_string()?.parse::<i64>().unwrap_or(0), value.to_string()?));
    }
    options.sort_by_key(|(key, _)| *key);
    Ok(options.into_iter().map(|(_, value)| value).collect())
}

pub(crate) struct ScriptMenu {
    link: Rc<Link>,
    // an action may change the menu that runs it
    menu: RefCell<Menu>,
    actions: RefCell<Vec<Action>>,
    key_actions: RefCell<Vec<(Key, Action)>>,
}

impl UserData for ScriptMenu {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("addItem", |_, this, t: Table| this.add_item(&t));
        methods.add_method("addKey", |_, this, t: Table| this.add_key(&t));
        methods.add_method("setFooter", |_, this, t: Vec<Table>| this.set_footer(&t));
        methods.add_method("getSelected", |_, this, ()| Ok(this.menu.borrow().selected.map_or(-1, |at| at as i64)));
        methods.add_method("exec", |lua, this, ()| this.exec(lua));
        methods.add_method("hide", |_, this, ()| {
            this.link.send(Request::MenuClosed(this.menu.borrow().id));
            Ok(())
        });
    }
}

impl ScriptMenu {
    pub fn new(link: &Rc<Link>, id: u32, t: &Table) -> Result<Self> {
        check_keys("menu", t, &["name", "title", "icon"])?;
        let icon = text(t, "icon")?.unwrap_or_default();
        let menu = Menu {
            id,
            title: title(t)?,
            icon,
            items: Vec::new(),
            selected: None,
            keys: Vec::new(),
            footer: Vec::new(),
        };
        let (actions, key_actions) = Default::default();
        Ok(Self { link: link.clone(), menu: RefCell::new(menu), actions, key_actions })
    }

    /// The answer is the number of the item, from 1 on.
    fn add_item(&self, t: &Table) -> Result<usize> {
        // the icon is that of the key, which the menu knows itself
        let known = ["type", "name", "value", "hint", "action", "id", "directkey", "enabled", "icon", "options"];
        check_keys("menu item", t, &known)?;
        let kind = text(t, "type")?.unwrap_or_default();
        let kind = match kind.as_str() {
            "back" => ItemKind::Back,
            "separatorline" => ItemKind::Separator,
            "forwarder" => ItemKind::Forwarder,
            "keyboardinput" => ItemKind::Keyboard,
            "chooser" => ItemKind::Chooser(options(t)?),
            _ => return Err(missing("menu item", &format!("type {kind}"))),
        };
        let get = |name| Ok::<_, Error>(text(t, name)?.unwrap_or_default());
        let item = Item {
            kind,
            name: get("name")?,
            value: get("value")?,
            hint: get("hint")?,
            key: direct_key(t)?,
            enabled: t.get::<Option<bool>>("enabled")?.unwrap_or(true),
        };
        self.menu.borrow_mut().items.push(item);
        self.actions.borrow_mut().push(Action::new(t)?);
        Ok(self.menu.borrow().items.len())
    }

    fn add_key(&self, t: &Table) -> Result<()> {
        check_keys("menu key", t, &["directkey", "id", "action"])?;
        if let Some(key) = direct_key(t)? {
            self.menu.borrow_mut().keys.push(key);
            self.key_actions.borrow_mut().push((key, Action::new(t)?));
        }
        Ok(())
    }

    fn set_footer(&self, labels: &[Table]) -> Result<()> {
        let mut footer = Vec::new();
        for label in labels {
            footer.push((text(label, "icon")?.unwrap_or_default(), text(label, "text")?.unwrap_or_default()));
        }
        self.menu.borrow_mut().footer = footer;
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
            let index = match self.link.ask(|reply| Request::Menu(shown, reply)) {
                None => return Ok(()),
                Some(Chosen::Item(index)) => index,
                Some(Chosen::Key(key, selected)) => {
                    self.menu.borrow_mut().selected = selected;
                    let actions = self.key_actions.borrow();
                    let action = actions.iter().find(|(known, _)| *known == key).map(|(_, action)| action.clone());
                    drop(actions);
                    if matches!(self.call(lua, action.unwrap_or_default(), None)?, EXIT | EXIT_ALL) {
                        return Ok(());
                    }
                    continue;
                }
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
                ItemKind::Chooser(options) => {
                    let Some(value) = self.choose(&item.name, &item.value, &options) else { continue };
                    self.menu.borrow_mut().items[index].value.clone_from(&value);
                    Some(value)
                }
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

    /// The other one of two; of more the viewer chooses in a menu of their own.
    fn choose(&self, title: &str, now: &str, options: &[String]) -> Option<String> {
        let selected = options.iter().position(|option| option == now);
        if options.len() <= 2 {
            return options.get(selected.map_or(0, |at| (at + 1) % options.len())).cloned();
        }
        let item = |name: &String| Item {
            kind: ItemKind::Forwarder,
            name: name.clone(),
            value: String::new(),
            hint: String::new(),
            key: None,
            enabled: true,
        };
        // the numbers of the menus of the script are small
        let id = u32::MAX - self.menu.borrow().id;
        let menu = Menu {
            id,
            title: title.into(),
            icon: self.menu.borrow().icon.clone(),
            items: options.iter().map(item).collect(),
            selected,
            keys: Vec::new(),
            footer: Vec::new(),
        };
        let chosen = self.link.ask(|reply| Request::Menu(menu, reply));
        self.link.send(Request::MenuClosed(id));
        let Some(Chosen::Item(at)) = chosen else { return None };
        options.get(at).cloned()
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
                    time: None,
                };
                show(&self.link, message).map(|_| REPAINT)
            }
        }
    }
}
