//! Programs and files. Programs run through the link, so that an abort can end them.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use mlua::{Error, Function, Lua, LuaString, Result, Table, UserData, UserDataMethods};

use crate::api::{aborted, missing};
use crate::plugin::Link;

pub(crate) fn register(lua: &Lua, link: &Rc<Link>) -> Result<()> {
    let globals = lua.globals();

    let l = link.clone();
    let popen = lua.create_function(move |_, (command, mode): (LuaString, Option<String>)| {
        if mode.is_some_and(|m| m != "r") {
            return Err(missing("io.popen", "writing"));
        }
        let out = l.commands.run(OsStr::from_bytes(&command.as_bytes()), &l.abort)?;
        if l.abort.is_set() {
            return Err(aborted());
        }
        Ok(Pipe(Rc::new(RefCell::new(Some(out.stdout)))))
    })?;
    globals.get::<Table>("io")?.set("popen", popen)?;

    let l = link.clone();
    let execute = lua.create_function(move |_, command: Option<LuaString>| {
        // without a command it is asked whether there is a shell
        let Some(command) = command else { return Ok(1) };
        let code = l.commands.execute(OsStr::from_bytes(&command.as_bytes()), &l.abort)?;
        if l.abort.is_set() { Err(aborted()) } else { Ok(code << 8) }
    })?;
    globals.get::<Table>("os")?.set("execute", execute)?;

    // only what a script needs to find the files beside it
    let getinfo = lua.create_function(|lua, (level, _): (usize, Option<String>)| {
        let source = lua.inspect_stack(level, |frame| frame.source().source.map(|source| source.into_owned()));
        let info = lua.create_table()?;
        info.set("source", source.flatten().unwrap_or_default())?;
        Ok(info)
    })?;
    let debug = lua.create_table()?;
    debug.set("getinfo", getinfo)?;
    globals.set("debug", debug)
}

type Rest = Rc<RefCell<Option<Vec<u8>>>>;

/// What `io.popen` returns: the output of a program that has ended. None once closed.
struct Pipe(Rest);

/// The next line without its end; None at the end of the output.
fn next_line(rest: &Rest) -> Result<Option<Vec<u8>>> {
    let mut rest = rest.borrow_mut();
    let rest = rest.as_mut().ok_or_else(closed)?;
    if rest.is_empty() {
        return Ok(None);
    }
    let end = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
    let line = rest[..end].to_vec();
    rest.drain(..rest.len().min(end + 1));
    Ok(Some(line))
}

fn closed() -> Error {
    Error::runtime("attempt to use a closed file")
}

fn lines(lua: &Lua, rest: Rest) -> Result<Function> {
    lua.create_function(move |lua, ()| next_line(&rest)?.map(|line| lua.create_string(line)).transpose())
}

impl UserData for Pipe {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("read", |lua, this, format: Option<LuaString>| {
            let format = format.map(|format| format.to_string_lossy());
            let text = match format.as_deref() {
                None | Some("*l") => next_line(&this.0)?,
                Some("*a") => Some(std::mem::take(this.0.borrow_mut().as_mut().ok_or_else(closed)?)),
                Some(other) => return Err(missing("read", other)),
            };
            text.map(|text| lua.create_string(text)).transpose()
        });
        methods.add_method("lines", |lua, this, ()| lines(lua, this.0.clone()));
        // LuaJIT without its 5.2 mode returns true whatever the program did
        methods.add_method("close", |_, this, ()| Ok(this.0.borrow_mut().take().is_some()));
    }
}
