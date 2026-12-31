use crate::{Bool, Choice, Int, KeyValues, Kind, Setting, Typed, look, migrate, table};
use std::collections::HashMap;
use std::io::Result;
use std::path::{Path, PathBuf};

/// Whether the start wizard is due. Without it, a file that has no theme yet tells.
const WIZARD: &str = "start_wizard";

/// The settings of the program, in a file the scripts and plugins read, too.
#[derive(Debug)]
pub struct Settings {
    path: PathBuf,
    file: KeyValues,
    /// Defaults that depend on the box.
    defaults: HashMap<&'static str, String>,
    changed: bool,
    first_start: bool,
}

impl Settings {
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let found = KeyValues::load(&path)?;
        let is_new = found.is_none();
        let mut file = found.unwrap_or_default();
        let first_start = file.get(WIZARD).map_or(!file.contains(look::FIRST), |due| due == "1");
        let before = file.clone();
        migrate::migrate(&mut file);
        let changed = is_new || file != before;
        Ok(Self { path, file, defaults: HashMap::new(), changed, first_start })
    }

    /// The start wizard is due: there are at most the settings that came with the package, or it was cut off.
    pub fn is_first_start(&self) -> bool {
        self.first_start
    }

    /// As long as it is due, each start is the first one.
    pub fn set_wizard(&mut self, due: bool) {
        self.set_raw(WIZARD, if due { "1" } else { "0" });
    }

    pub fn set_default<T: Typed>(&mut self, setting: T, value: T::Value) {
        self.defaults.insert(setting.setting().key, setting.write(value));
    }

    pub fn get<T: Typed>(&self, setting: T) -> T::Value {
        setting.read(self.text(setting.setting()))
    }

    pub fn set<T: Typed>(&mut self, setting: T, value: T::Value) {
        self.changed |= self.file.set(setting.setting().key, &setting.write(value));
    }

    /// As the file has it, or the default.
    pub fn text_of(&self, setting: &Setting) -> String {
        self.text(setting).map_or_else(|| setting.default_text(), str::to_owned)
    }

    /// A switch, a number or a choice as its number; None for texts and for what is no number.
    pub fn number_of(&self, setting: &'static Setting) -> Option<i64> {
        Some(match setting.kind {
            Kind::Bool { .. } => self.get(Bool(setting)).into(),
            Kind::Int { .. } => self.get(Int(setting)),
            Kind::Choice { .. } => self.get(Choice(setting)),
            Kind::Text { .. } => return None,
        })
    }

    /// Texts stay as they are; numbers are brought into range.
    pub fn set_number(&mut self, setting: &'static Setting, value: i64) {
        match setting.kind {
            Kind::Bool { .. } => self.set(Bool(setting), value != 0),
            Kind::Int { .. } => self.set(Int(setting), value),
            Kind::Choice { .. } => self.set(Choice(setting), value),
            Kind::Text { .. } => {}
        }
    }

    pub fn reset<T: Typed>(&mut self, setting: T) {
        self.changed |= self.file.remove(setting.setting().key);
    }

    /// Keys that are not in the table: lists with numbers, themes, what plugins add.
    pub fn file(&self) -> &KeyValues {
        &self.file
    }

    pub fn set_raw(&mut self, key: &str, value: &str) {
        self.changed |= self.file.set(key, value);
    }

    pub fn remove_raw(&mut self, key: &str) {
        self.changed |= self.file.remove(key);
    }

    /// As if there had never been a file, but without the wizard.
    pub fn clear(&mut self) {
        self.file = KeyValues::default();
        self.changed = true;
        self.set_wizard(false);
    }

    /// Takes those of another file instead. None: there is no such file.
    pub fn replace(&mut self, path: &Path) -> Result<Option<()>> {
        let Some(mut file) = KeyValues::load(path)? else { return Ok(None) };
        migrate::migrate(&mut file);
        self.file = file;
        self.changed = true;
        Ok(Some(()))
    }

    /// Reads the file again after others have written it.
    pub fn reload(&mut self) -> Result<()> {
        let path = self.path.clone();
        self.replace(&path).map(drop)
    }

    /// Writes the file if anything changed.
    pub fn save(&mut self) -> Result<()> {
        if self.changed {
            self.complete().save(&self.path)?;
            self.changed = false;
        }
        Ok(())
    }

    /// A copy elsewhere, always written.
    pub fn export(&self, path: &Path) -> Result<()> {
        self.complete().save(path)
    }

    /// With the defaults: scripts look for the keys in the file and know none.
    fn complete(&self) -> KeyValues {
        let mut file = self.file.clone();
        for setting in table::ALL {
            if !file.contains(setting.key) {
                let default = self.defaults.get(setting.key).cloned().unwrap_or_else(|| setting.default_text());
                file.set(setting.key, &default);
            }
        }
        file
    }

    fn text(&self, setting: &Setting) -> Option<&str> {
        self.file.get(setting.key).or_else(|| self.defaults.get(setting.key).map(String::as_str))
    }
}
