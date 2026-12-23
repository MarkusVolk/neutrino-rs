//! What a script shows besides menus and dialogs: windows of its own, how far its work is; and the keys it listens to.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use mlua::{AnyUserData, Lua, MultiValue, Result, Table, UserData, UserDataMethods, Variadic};

use crate::api::{TIMEOUT, aborted, check_keys, code, missing, new_id, strict, text, title};
use crate::plugin::{Link, Request};
use crate::{Panel, Part, Place, Progress, View};

pub(crate) fn register(lua: &Lua, link: &Rc<Link>, ids: &Rc<Cell<u32>>) -> Result<()> {
    let globals = lua.globals();

    let l = link.clone();
    globals.set("neutrino", lua.create_function(move |_, _: MultiValue| Ok(Neutrino(l.clone())))?)?;

    // both are asked for only by scripts that need them
    let l = link.clone();
    let screen = lua.create_function(move |_, (_, name): (Table, String)| {
        let (width, height) = l.ask(Request::Screen).ok_or_else(aborted)?;
        match name.as_str() {
            "OFF_X" | "OFF_Y" => Ok(0),
            "END_X" | "X_RES" => Ok(width),
            "END_Y" | "Y_RES" => Ok(height),
            _ => Err(missing("SCREEN", &name)),
        }
    })?;
    globals.set("SCREEN", lazy(lua, screen)?)?;
    let l = link.clone();
    let dir = lua.create_function(move |_, (_, name): (Table, String)| {
        let dir = l.ask(|reply| Request::Directory(name.clone(), reply)).ok_or_else(aborted)?;
        dir.ok_or_else(|| missing("DIR", &name))
    })?;
    globals.set("DIR", lazy(lua, dir)?)?;

    let colours = lua.create_table()?;
    colours.set("BACKGROUND", 0)?;
    globals.set("COL", strict(lua, "COL", colours)?)?;

    let window = lua.create_table()?;
    let (l, next) = (link.clone(), ids.clone());
    window.set("new", lua.create_function(move |_, t: Table| ScriptPanel::new(&l, new_id(&next), &t))?)?;
    globals.set("cwindow", strict(lua, "cwindow", window)?)?;
    let picture = lua.create_table()?;
    picture.set("new", lua.create_function(|_, t: Table| add_part(&t, "cpicture", "image", Part::Picture))?)?;
    globals.set("cpicture", strict(lua, "cpicture", picture)?)?;
    let words = lua.create_table()?;
    words.set("new", lua.create_function(|_, t: Table| add_part(&t, "ctext", "text", Part::Text))?)?;
    globals.set("ctext", strict(lua, "ctext", words)?)?;

    let progress = lua.create_table()?;
    let (l, next) = (link.clone(), ids.clone());
    progress.set("new", lua.create_function(move |_, t: Table| ScriptProgress::new(&l, new_id(&next), &t))?)?;
    globals.set("cprogresswindow", strict(lua, "cprogresswindow", progress)?)
}

/// A table whose values a function finds.
fn lazy(lua: &Lua, find: mlua::Function) -> Result<Table> {
    let (table, meta) = (lua.create_table()?, lua.create_table()?);
    meta.set("__index", find)?;
    table.set_metatable(Some(meta))?;
    Ok(table)
}

/// What `neutrino()` returns.
struct Neutrino(Rc<Link>);

impl UserData for Neutrino {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("GetInput", |_, this, time: Option<u64>| {
            let key = this.0.listen(Duration::from_millis(time.unwrap_or(0)));
            if this.0.abort.is_set() {
                return Err(aborted());
            }
            Ok((key.map_or(TIMEOUT, code), 0))
        });
        methods.add_method("remoteView", |_, this, (title, text, viewer): (String, Option<String>, Option<bool>)| {
            let view = View { title, text: text.unwrap_or_default(), for_viewer: viewer.unwrap_or(false) };
            this.0.send(Request::View(Some(view)));
            Ok(())
        });
        methods.add_method("remoteClear", |_, this, ()| {
            this.0.send(Request::View(None));
            Ok(())
        });
        // windows take away themselves what they have drawn, so there is nothing to wipe
        methods.add_method("PaintBox", |_, _, place: Variadic<i64>| {
            if place.iter().take(4).all(|n| *n == -1) { Ok(()) } else { Err(missing("neutrino", "PaintBox")) }
        });
    }
}

fn place(t: &Table) -> Result<Place> {
    let get = |name| Ok::<_, mlua::Error>(t.get::<Option<f64>>(name)?.unwrap_or(0.0) as i32);
    Ok(Place { x: get("x")?, y: get("y")?, width: get("dx")?, height: get("dy")? })
}

struct ScriptPanel {
    link: Rc<Link>,
    panel: RefCell<Panel>,
    shown: Cell<bool>,
}

impl ScriptPanel {
    fn new(link: &Rc<Link>, id: u32, t: &Table) -> Result<Self> {
        check_keys("cwindow", t, &["name", "title", "caption", "icon", "x", "y", "dx", "dy", "show_footer"])?;
        let icon = text(t, "icon")?.unwrap_or_default();
        let panel = Panel { id, title: title(t)?, icon, place: place(t)?, parts: Vec::new() };
        Ok(Self { link: link.clone(), panel: RefCell::new(panel), shown: Cell::new(false) })
    }

    fn hide(&self) {
        if self.shown.replace(false) {
            self.link.send(Request::PanelClosed(self.panel.borrow().id));
        }
    }
}

impl Drop for ScriptPanel {
    fn drop(&mut self) {
        self.hide();
    }
}

impl UserData for ScriptPanel {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("paint", |_, this, ()| {
            this.shown.set(true);
            this.link.send(Request::Panel(this.panel.borrow().clone()));
            Ok(())
        });
        methods.add_method("hide", |_, this, ()| {
            this.hide();
            Ok(())
        });
    }
}

/// Something in a window, which paints it.
struct ScriptPart;

impl UserData for ScriptPart {}

fn add_part(t: &Table, what: &str, key: &str, part: impl Fn(String) -> Part) -> Result<ScriptPart> {
    check_keys(what, t, &["parent", "x", "y", "dx", "dy", "text_mode", key])?;
    let parent: Option<AnyUserData> = t.get("parent")?;
    let parent = parent.ok_or_else(|| missing(what, "being without a parent"))?;
    let part = (place(t)?, part(text(t, key)?.unwrap_or_default()));
    parent.borrow::<ScriptPanel>()?.panel.borrow_mut().parts.push(part);
    Ok(ScriptPart)
}

struct ScriptProgress {
    link: Rc<Link>,
    progress: RefCell<Progress>,
    shown: Cell<bool>,
}

impl ScriptProgress {
    fn new(link: &Rc<Link>, id: u32, t: &Table) -> Result<Self> {
        check_keys("cprogresswindow", t, &["name", "title", "caption"])?;
        let progress = Progress { id, title: title(t)?, text: String::new(), done: 0 };
        Ok(Self { link: link.clone(), progress: RefCell::new(progress), shown: Cell::new(false) })
    }

    fn show_status(&self, t: &Table) -> Result<()> {
        check_keys("showStatus", t, &["prog", "max", "statusText"])?;
        let get = |name| Ok::<_, mlua::Error>(t.get::<Option<f64>>(name)?.unwrap_or(0.0));
        let (done, all) = (get("prog")?, get("max")?);
        let mut progress = self.progress.borrow_mut();
        progress.done = if all > 0.0 { (done / all).clamp(0.0, 1.0) * 1000.0 } else { 0.0 } as u16;
        progress.text = text(t, "statusText")?.unwrap_or_default();
        if self.shown.get() {
            self.link.send(Request::Progress(progress.clone()));
        }
        Ok(())
    }

    fn hide(&self) {
        if self.shown.replace(false) {
            self.link.send(Request::PanelClosed(self.progress.borrow().id));
        }
    }
}

impl Drop for ScriptProgress {
    fn drop(&mut self) {
        self.hide();
    }
}

impl UserData for ScriptProgress {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("paint", |_, this, ()| {
            this.shown.set(true);
            this.link.send(Request::Progress(this.progress.borrow().clone()));
            Ok(())
        });
        methods.add_method("showStatus", |_, this, t: Table| this.show_status(&t));
        methods.add_method("hide", |_, this, ()| {
            this.hide();
            Ok(())
        });
    }
}
