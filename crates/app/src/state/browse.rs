//! Choosing a directory or a file from the disks.

use super::manage::What;
use super::pages::Setting;
use super::quick::Order;
use super::{Content, Effect, State};
use nn_config::lists::Sources;
use nn_ui::MenuItem;
use std::path::{Path, PathBuf};

/// What is looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aim {
    /// A directory for this setting.
    Folder(&'static Setting),
    /// A file with one of these endings.
    File(&'static Setting, &'static [&'static str]),
    /// An image to be written.
    Image,
    /// A directory for a copy of the settings.
    SaveTo(What),
    /// Such a copy.
    Saved(What),
    /// A list, instead of the one at this place.
    Source(Sources, Option<usize>),
    /// The directory of the timer that is edited.
    Timer,
}

impl Aim {
    fn endings(self) -> &'static [&'static str] {
        match self {
            Self::Folder(_) | Self::SaveTo(_) | Self::Timer => &[],
            Self::Saved(What::Settings) => &["conf"],
            Self::Saved(What::System) => &["tar", "gz"],
            Self::File(_, endings) => endings,
            Self::Image => &["zip"],
            Self::Source(of, _) => super::sources::endings(of),
        }
    }
}

/// What is in a directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub dir: PathBuf,
    pub folders: Vec<String>,
    pub files: Vec<String>,
}

impl Listing {
    /// Of the directory, or of the next one above that is there. Hidden ones are left out.
    pub fn read(dir: &Path, aim: Aim) -> Self {
        let there = dir.ancestors().find_map(|dir| Some((dir, std::fs::read_dir(dir).ok()?)));
        let Some((dir, entries)) = there else { return Self { dir: "/".into(), ..Self::default() } };
        let mut listing = Self { dir: dir.to_owned(), ..Self::default() };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let ending = Path::new(&name).extension().and_then(|ending| ending.to_str()).unwrap_or_default();
            if entry.path().is_dir() {
                listing.folders.push(name);
            } else if aim.endings().iter().any(|wanted| wanted.eq_ignore_ascii_case(ending)) {
                listing.files.push(name);
            }
        }
        for names in [&mut listing.folders, &mut listing.files] {
            names.sort_by_cached_key(|name| name.to_lowercase());
        }
        listing
    }
}

impl State {
    pub fn show_listing(&mut self, aim: Aim, listing: &Listing) -> Vec<Effect> {
        let go = |to: PathBuf| Some(Order::Browse(aim, to));
        let mut entries = Vec::new();
        if let Aim::Folder(_) | Aim::SaveTo(_) | Aim::Timer = aim {
            entries.push((MenuItem::entry(self.text("browse.this")), Some(Order::Picked(aim, listing.dir.clone()))));
        }
        if let Some(above) = listing.dir.parent() {
            entries.push((MenuItem::entry(self.text("browse.above")), go(above.to_owned())));
        }
        for name in &listing.folders {
            entries.push((MenuItem::entry(format!("{name}/")), go(listing.dir.join(name))));
        }
        for name in &listing.files {
            entries.push((MenuItem::entry(name.as_str()), Some(Order::Picked(aim, listing.dir.join(name)))));
        }
        if let Aim::Folder(setting) | Aim::File(setting, _) = aim {
            entries.push((MenuItem::separator(), None));
            entries.push((MenuItem::entry(self.text("browse.type")), Some(Order::Type(setting))));
        }
        let mut effects = self.close_listing();
        effects.extend(self.show_choice(&listing.dir.display().to_string(), entries, 0));
        effects
    }

    /// The directory looked into before.
    fn close_listing(&mut self) -> Vec<Effect> {
        let is_listing = |order: &Option<Order>| matches!(order, Some(Order::Browse(..) | Order::Picked(..)));
        match self.layers.last().map(|layer| &layer.content) {
            Some(Content::Choice { orders, .. }) if orders.iter().any(is_listing) => self.pop(),
            _ => Vec::new(),
        }
    }

    pub(super) fn picked(&mut self, aim: Aim, path: PathBuf) -> Vec<Effect> {
        let mut effects = self.close_listing();
        effects.extend(match aim {
            Aim::Folder(setting) | Aim::File(setting, _) => self.set_text(setting.key, &path.display().to_string()),
            Aim::Image => self.zip_chosen(path),
            Aim::Timer => self.timer_directory(path),
            Aim::Source(of, at) => self.source_picked(of, at, path),
            Aim::SaveTo(_) | Aim::Saved(_) => self.copy_picked(aim, path),
        });
        effects
    }

    /// It is typed after all.
    pub(super) fn type_path(&mut self, setting: &'static Setting) -> Vec<Effect> {
        let mut effects = self.close_listing();
        effects.extend(self.type_value(setting));
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_and_wanted_files() {
        let dir = std::env::temp_dir().join(format!("nn-browse-{}", std::process::id()));
        for name in ["b", "A", ".hidden"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        for name in ["z.ZIP", "a.zip", "a.txt"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let listing = Listing::read(&dir.join("gone/for/good"), Aim::Image);
        assert_eq!((listing.dir, listing.folders), (dir.clone(), vec!["A".to_owned(), "b".into()]));
        assert_eq!(listing.files, ["a.zip", "z.ZIP"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
