//! Which entries the menus have, as the viewer wants them.

use super::pages::{Entry, MAIN, MULTIMEDIA, OSD, Page, SERVICE, SETTINGS};
use super::setup::{Does, Line, Place};
use super::*;
use nn_ui::MenuItem;

/// The hidden ones, as `page/entry` with commas between.
const HIDDEN: &str = "hidden_entries";

const PAGES: [&Page; 4] = [&MAIN, &MULTIMEDIA, &SETTINGS, &SERVICE];

/// An entry by the titles of its page and of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntryName(&'static str, &'static str);

/// What the old program calls them, where 0 hides one. As long as nothing was hidden here.
const OLD: [(&str, EntryName); 28] = [
    ("tv_radio_mode", EntryName(MAIN.title, "mainmenu.tvradio_switch")),
    ("timer", EntryName(MAIN.title, "timerlist.name")),
    ("media", EntryName(MAIN.title, "mainmenu.media")),
    ("games", EntryName(MAIN.title, "mainmenu.games")),
    ("lua", EntryName(MAIN.title, "mainmenu.lua")),
    ("video", EntryName(SETTINGS.title, "mainsettings.video")),
    ("audio", EntryName(SETTINGS.title, "mainsettings.audio")),
    ("network", EntryName(SETTINGS.title, "mainsettings.network")),
    ("recording", EntryName(SETTINGS.title, "mainsettings.recording")),
    ("osdlang", EntryName(SETTINGS.title, "mainsettings.language")),
    ("vfd", EntryName(SETTINGS.title, "mainsettings.lcd")),
    ("drives", EntryName(SETTINGS.title, "hdd_settings")),
    ("keybindings", EntryName(SETTINGS.title, "mainsettings.keybinding")),
    ("mediaplayer", EntryName(SETTINGS.title, "mainsettings.multimedia")),
    ("tuner", EntryName(SERVICE.title, "satsetup.fe_setup")),
    ("scants", EntryName(SERVICE.title, "servicemenu.scants")),
    ("reload_channels", EntryName(SERVICE.title, "servicemenu.reload")),
    ("bouquet_edit", EntryName(SERVICE.title, "bouqueteditor.name")),
    ("reset_channels", EntryName(SERVICE.title, "reset_channels")),
    ("restart", EntryName(SERVICE.title, "servicemenu.restart")),
    ("reload_plugins", EntryName(SERVICE.title, "servicemenu.getplugins")),
    ("softupdate", EntryName(SERVICE.title, "servicemenu.update")),
    ("media_audio", EntryName(MULTIMEDIA.title, "mainmenu.audioplayer")),
    ("media_intetplay", EntryName(MULTIMEDIA.title, "inetradio.name")),
    ("media_pviewer", EntryName(MULTIMEDIA.title, "mainmenu.pictureviewer")),
    ("media_upnp", EntryName(MULTIMEDIA.title, "upnpbrowser.head")),
    ("mplayer_mbrowser", EntryName(MAIN.title, "moviebrowser.head")),
    ("mplayer_fileplay_video", EntryName(MULTIMEDIA.title, "movieplayer.fileplayback_video")),
];

/// Without them nobody comes back to this page.
fn is_needed(entry: &Entry) -> bool {
    matches!(entry, Entry::Page(page, _) if std::ptr::eq(*page, &SETTINGS) || std::ptr::eq(*page, &OSD))
}

fn name_of(page: &Page, entry: &Entry) -> Option<EntryName> {
    let title = match entry {
        Entry::Order(title, ..) => title,
        Entry::Page(page, _) => page.title,
        _ => return None,
    };
    Some(EntryName(page.title, title))
}

impl State {
    fn hidden(&self) -> Vec<String> {
        let file = self.settings.file();
        if let Some(list) = file.get(HIDDEN) {
            return list.split(',').filter(|name| !name.is_empty()).map(str::to_owned).collect();
        }
        let old = OLD.iter().filter(|(key, _)| file.get(&format!("personalize_{key}")) == Some("0"));
        old.map(|(_, EntryName(page, entry))| format!("{page}/{entry}")).collect()
    }

    fn is_shown(&self, EntryName(page, entry): EntryName) -> bool {
        !self.hidden().contains(&format!("{page}/{entry}"))
    }

    /// The entries of a page without the hidden ones, and without the lines that then part nothing.
    pub(super) fn shown_entries(&self, page: &Page) -> Vec<&'static Entry> {
        let is_shown = |entry: &&Entry| is_needed(entry) || name_of(page, entry).is_none_or(|name| self.is_shown(name));
        page.entries.iter().filter(is_shown).collect()
    }

    pub(super) fn shown_number(&self, name: EntryName) -> i64 {
        i64::from(self.is_shown(name))
    }

    pub(super) fn set_shown(&mut self, name: EntryName, number: i64) -> Vec<Effect> {
        let EntryName(page, entry) = name;
        let name = format!("{page}/{entry}");
        let mut hidden = self.hidden();
        hidden.retain(|other| *other != name);
        if number == 0 {
            hidden.push(name);
        }
        self.settings.set_raw(HIDDEN, &hidden.join(","));
        self.renew_pages();
        vec![Effect::SaveSettings, Effect::Draw]
    }

    pub(super) fn shown_lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for page in PAGES {
            lines.push((MenuItem { name: self.text(page.title).to_owned(), ..MenuItem::separator() }, Does::Nothing));
            for entry in page.entries.iter().filter(|entry| !is_needed(entry)) {
                if matches!(entry, Entry::Order(_, _, _, Order::Quick)) && self.quick_has_key() {
                    continue;
                }
                let Some(name) = name_of(page, entry) else { continue };
                lines.push(self.value_line(MenuItem::entry(self.text(name.1)), Place::Shown(name), self.on_off()));
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::super::menu_tests::open;
    use super::super::setup::Form;
    use super::*;

    fn names(s: &State) -> Vec<String> {
        let Some(Content::Page { screen, .. }) = s.top() else { panic!("no page") };
        screen.items().iter().map(|item| item.name.clone()).collect()
    }

    /// GUI-PERS-04, GUI-PERS-05
    #[test]
    fn hiding_entries() {
        let Some(mut s) = open("shown", &[]) else { return };
        let all = names(&s);
        s.show_form(Form::Shown);
        let films = EntryName(MAIN.title, "moviebrowser.head");
        assert!(s.put(Place::Shown(films), 0).contains(&Effect::SaveSettings));
        s.act(Action::Back);
        let less = names(&s);
        assert!(less.len() == all.len() - 1 && !less.contains(&"moviebrowser.head".to_owned()));
        // a line with nothing behind it goes, too
        let last = ["quick.title", "mainmenu.poweroff_menu"].map(|entry| Place::Shown(EntryName(MAIN.title, entry)));
        for place in last {
            s.put(place, 0);
        }
        assert_eq!(names(&s).len(), less.len() - 3);
        for place in last {
            s.put(place, 1);
        }
        s.put(Place::Shown(films), 1);
        assert_eq!(names(&s), all);
        // the way to this page stays
        assert!(!s.shown_lines().iter().any(|(item, _)| item.name == s.text(OSD.title)));
    }

    #[test]
    fn what_the_old_program_hid() {
        for (key, EntryName(page, entry)) in OLD {
            let is_there = |of: &&Page| {
                of.title == page && of.entries.iter().any(|e| name_of(of, e).is_some_and(|n| n.1 == entry))
            };
            assert!(PAGES.iter().any(is_there), "{key}: {entry}");
        }
        let Some(mut s) = open("shown-old", &[]) else { return };
        s.settings.set_raw("personalize_timer", "0");
        s.settings.set_raw("personalize_audio", "2");
        assert_eq!(s.hidden(), ["mainmenu.head/timerlist.name"]);
        s.settings.set_raw(HIDDEN, "");
        assert!(s.hidden().is_empty());
    }
}
