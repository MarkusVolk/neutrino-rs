//! What scripts read of files: whether they are there, and the settings in them.

use std::cell::RefCell;
use std::path::Path;

use mlua::{Lua, Result, UserData, UserDataMethods};
use nn_config::KeyValues;

use crate::api::{missing, strict};

pub(crate) fn register(lua: &Lua) -> Result<()> {
    let globals = lua.globals();
    let files = lua.create_table()?;
    files.set("new", lua.create_function(|_, ()| Ok(Files))?)?;
    globals.set("filehelpers", strict(lua, "filehelpers", files)?)?;
    let settings = lua.create_table()?;
    settings.set("new", lua.create_function(|_, ()| Ok(File::default()))?)?;
    globals.set("configfile", strict(lua, "configfile", settings)?)
}

struct Files;

impl UserData for Files {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("exist", |_, _, (path, kind): (String, String)| match kind.as_str() {
            "f" => Ok(Path::new(&path).is_file()),
            "d" => Ok(Path::new(&path).is_dir()),
            _ => Err(missing("exist", &kind)),
        });
    }
}

#[derive(Default)]
struct File(RefCell<KeyValues>);

impl File {
    fn number(&self, name: &str) -> Option<i64> {
        self.0.borrow().get(name)?.trim().parse().ok()
    }
}

impl UserData for File {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("loadConfig", |_, this, path: String| {
            let read = KeyValues::load(Path::new(&path))?;
            let is_there = read.is_some();
            *this.0.borrow_mut() = read.unwrap_or_default();
            Ok(is_there)
        });
        methods.add_method("getString", |_, this, (name, default): (String, String)| {
            Ok(this.0.borrow().get(&name).map_or(default, str::to_owned))
        });
        methods.add_method("getInt32", |_, this, (name, default): (String, i64)| {
            Ok(this.number(&name).unwrap_or(default))
        });
        methods.add_method("getBool", |_, this, (name, default): (String, bool)| {
            Ok(this.number(&name).map_or(default, |number| number != 0))
        });
    }
}
