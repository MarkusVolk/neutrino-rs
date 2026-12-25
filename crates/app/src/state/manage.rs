//! Themes, and copies of the settings.

use super::browse::Aim;
use super::quick::Order;
use super::setup::Words;
use super::{Content, Effect, Exit, State};
use nn_config::{Settings, look, table};
use nn_ui::{MenuItem, Theme};
use std::path::{Path, PathBuf};

/// A theme in one of the directories for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub path: PathBuf,
    /// Made by the viewer.
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeOrder {
    List,
    Take(Found),
    /// That of now, under a name.
    Save(String),
}

/// What is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Settings,
    /// The whole directory of the settings, with the channels and what else the viewer wants.
    System,
    /// What the keys do.
    Keys,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ManageOrder {
    Save(What),
    Load(What),
    /// From this file, after a question.
    Take(What, PathBuf),
    /// True: with the tuners and the channels.
    Reset(bool),
    /// The viewer was asked.
    ResetNow(bool),
}

/// For the main loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManageJob {
    Export(PathBuf),
    Load(PathBuf),
    Backup(PathBuf),
    Restore(PathBuf),
    SaveKeys(PathBuf, String),
    LoadKeys(PathBuf),
    /// Deletes settings, tuners and channels and starts the box again.
    Forget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManageNews {
    BackedUp,
    BackupFailed,
    /// It was made by something else, or cannot be read.
    NoBackup,
}

/// Without what must not get into the name of a file. Empty if nothing is left.
pub(crate) fn file_name(text: &str, ending: &str) -> String {
    let clean: String = text.chars().filter(|c| *c != '/' && !c.is_control()).collect();
    let clean = clean.trim();
    let clean = clean.strip_suffix(ending).unwrap_or(clean).trim_end();
    if clean.chars().all(|c| c == '.') { String::new() } else { format!("{clean}{ending}") }
}

/// The theme the settings have.
pub fn theme_of(settings: &Settings) -> Theme {
    Theme::of(|key| settings.file().get(key)?.trim().parse().ok())
}

/// Puts a theme into the settings, with all it leaves open.
pub fn put_theme(settings: &mut Settings, name: &str, file: &str) {
    for (key, value) in Theme::values(file) {
        settings.set_raw(&key, &value.to_string());
    }
    settings.set_raw(look::THEME_NAME, name);
}

impl State {
    /// What the pages say about colours is what is seen.
    pub(super) fn renew_look(&mut self) {
        let theme = theme_of(&self.settings);
        let has_style = self.take_style();
        if *self.skin.theme == theme && !has_style {
            return;
        }
        if *self.skin.theme != theme {
            self.skin.theme.set(theme);
            self.skin.take_inks();
        }
        self.renew_list();
        self.kept.clear();
        self.renew_pages();
    }

    // --- themes ---

    pub fn show_themes(&mut self, themes: Vec<Found>) -> Vec<Effect> {
        let current = self.settings.file().get(look::THEME_NAME).unwrap_or_default().to_owned();
        let (own, given): (Vec<_>, Vec<_>) = themes.into_iter().partition(|theme| theme.own);
        let mut entries = vec![
            (MenuItem::entry(self.text("colorthememenu.save")), Some(Order::SaveTheme)),
            (MenuItem::separator(), None),
        ];
        let mut selected = 0;
        for (name, themes) in [("colorthememenu.select1", own), ("colorthememenu.select2", given)] {
            if themes.is_empty() {
                continue;
            }
            entries.push((MenuItem { name: self.text(name).to_owned(), ..MenuItem::separator() }, None));
            for theme in themes {
                let mut item = MenuItem::entry(theme.name.as_str());
                if theme.name == current {
                    selected = entries.len();
                    self.text("theme.current").clone_into(&mut item.value);
                }
                entries.push((item, Some(Order::Theme(ThemeOrder::Take(theme)))));
            }
        }
        let is_theme = |order: &Option<Order>| matches!(order, Some(Order::Theme(_)));
        let mut effects = Vec::new();
        if let Some(Content::Choice { orders, .. }) = self.layers.last().map(|layer| &layer.content)
            && orders.iter().any(is_theme)
        {
            effects.extend(self.pop());
        }
        let title = self.text("colormenu.themeselect").to_owned();
        effects.extend(self.show_choice(&title, entries, selected));
        effects
    }

    pub fn take_theme(&mut self, name: &str, file: &str) -> Vec<Effect> {
        put_theme(&mut self.settings, name, file);
        self.setting_changed(look::THEME_NAME)
    }

    /// As it is written into a file.
    pub fn theme_file(&self) -> String {
        let all = self.settings.file().keys().filter_map(|key| Some((key, self.settings.file().get(key)?)));
        let text: String = all.map(|(key, value)| format!("{key}={value}\n")).collect();
        let known: std::collections::HashSet<String> = Theme::values("").into_iter().map(|(key, _)| key).collect();
        let own = Theme::values(&text).into_iter().filter(|(key, _)| known.contains(key));
        own.map(|(key, value)| format!("{key}={value}\n")).collect()
    }

    // --- copies ---

    pub(super) fn manage_order(&mut self, order: ManageOrder) -> Vec<Effect> {
        let browse = |aim| vec![Effect::Browse(aim, self.settings.get(table::BACKUP_DIR).into())];
        match order {
            ManageOrder::Save(what) => browse(Aim::SaveTo(what)),
            ManageOrder::Load(what) => browse(Aim::Saved(what)),
            ManageOrder::Take(What::Settings, path) => vec![Effect::Manage(ManageJob::Load(path))],
            ManageOrder::Take(What::Keys, path) => vec![Effect::Manage(ManageJob::LoadKeys(path))],
            ManageOrder::Take(What::System, path) => vec![Effect::Manage(ManageJob::Restore(path))],
            ManageOrder::Reset(all) => {
                let title = self.text(if all { "reset_all" } else { "reset_settings" });
                let text = format!("{title}\n{}", self.text("reset_confirm"));
                self.ask(&text, false, Order::Manage(ManageOrder::ResetNow(all)))
            }
            ManageOrder::ResetNow(true) => vec![Effect::Manage(ManageJob::Forget)],
            ManageOrder::ResetNow(false) => {
                self.settings.clear();
                self.start_anew()
            }
        }
    }

    /// The settings are others now, and much is only read at the start.
    pub fn start_anew(&mut self) -> Vec<Effect> {
        self.settings_changed();
        self.exit(Exit::Restart, false)
    }

    pub(super) fn copy_picked(&mut self, aim: Aim, path: PathBuf) -> Vec<Effect> {
        let dir = if matches!(aim, Aim::SaveTo(_)) { Some(&*path) } else { path.parent() };
        if let Some(dir) = dir {
            self.settings.set(table::BACKUP_DIR, dir.display().to_string());
        }
        match aim {
            Aim::SaveTo(what) => self.write(Words::SaveAs(what, path)),
            Aim::Saved(What::Keys) => self.manage_order(ManageOrder::Take(What::Keys, path)),
            Aim::Saved(what) => {
                let key = if what == What::System { "settings.restore_warn" } else { "manage.load_ask" };
                let name = path.file_name().unwrap_or_default().display();
                let text = format!("{name}\n{}", self.text(key));
                self.ask(&text, false, Order::Manage(ManageOrder::Take(what, path)))
            }
            _ => Vec::new(),
        }
    }

    /// With the time of now in it.
    pub(super) fn copy_name(&self, what: What) -> String {
        let nn_hal::LocalTime { year, month, day, hour, minute, .. } = nn_hal::local_time(self.moment.now);
        let time = format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}");
        match what {
            What::System => format!("settings_{time}"),
            What::Settings => format!("neutrino_{time}.conf"),
            What::Keys => format!("keys_{time}.conf"),
        }
    }

    pub(super) fn save_copy(&mut self, what: What, dir: &Path, name: &str) -> Vec<Effect> {
        let ending = if what == What::System { ".tar.gz" } else { ".conf" };
        let name = file_name(name, ending);
        if name.is_empty() {
            return Vec::new();
        }
        let path = dir.join(name);
        vec![Effect::Manage(match what {
            What::System => ManageJob::Backup(path),
            What::Settings => ManageJob::Export(path),
            What::Keys => ManageJob::SaveKeys(path, self.own_keys()),
        })]
    }

    pub fn manage_news(&mut self, news: ManageNews) -> Vec<Effect> {
        self.tell_of(match news {
            ManageNews::BackedUp => "manage.saved",
            ManageNews::BackupFailed => "settings.backup_failed",
            ManageNews::NoBackup => "manage.no_backup",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files() {
        assert_eq!(file_name(" ../a b.theme ", ".theme"), "..a b.theme");
        assert_eq!(file_name("..theme", ".theme"), "");
        assert_eq!(file_name("  ", ".conf"), "");
        assert_eq!(file_name("x", ".tar.gz"), "x.tar.gz");
    }
}
