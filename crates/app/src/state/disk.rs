//! Looking for films, music and pictures on drives and media servers.

use super::media::MediaOrder;
use super::quick::Order;
use super::shelves::next_with_letter;
use super::{Content, Effect, State};
use crate::media::{By, Filter, Found, Goes, Item, Job, Kind, Place, Track, sort};
use nn_config::table;
use nn_ui::{Action, Colour, Command, ListLook, ListScreen, Row};
use std::collections::HashSet;
use std::path::PathBuf;

pub(crate) struct Disk {
    pub screen: ListScreen,
    /// None on a media server, where everything is shown.
    kind: Option<Kind>,
    /// Files of any name.
    all: bool,
    place: Place,
    above: Option<Place>,
    items: Vec<Item>,
    /// Those the viewer has marked, by their names.
    marked: HashSet<String>,
    /// What to select in the place that is read, by its name.
    selects: Option<String>,
    waits: bool,
}

impl Disk {
    /// The rows above the items: with music the first one adds all of the directory.
    fn head(&self) -> usize {
        let is_dir = matches!(self.place, Place::Dir(_)) && self.above.is_some();
        usize::from(self.kind == Some(Kind::Music) && is_dir && !self.items.is_empty())
    }

    /// The item of this row.
    fn item(&self, row: usize) -> Option<&Item> {
        self.items.get(row.checked_sub(self.head())?)
    }

    /// The row of the item with this name.
    fn row_of(&self, name: &str) -> Option<usize> {
        self.items.iter().position(|item| item.name == name).map(|at| at + self.head())
    }

    /// Where to begin: at the music itself with all of it, else at the first item.
    fn first_row(&self) -> usize {
        let is_music = |item: &Item| matches!(item.goes, Goes::Plays(Kind::Music, _));
        if self.items.iter().any(is_music) { 0 } else { self.head() }
    }
}

pub(super) fn slot(kind: Option<Kind>) -> usize {
    kind.map_or(3, |kind| kind as usize)
}

/// As ls shows them.
fn rights(mode: u32) -> String {
    (0..9).map(|at| if mode & 0o400 >> at == 0 { '-' } else { ['r', 'w', 'x'][at % 3] }).collect()
}

fn size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{} KB", bytes >> 10),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", bytes as f64 / 1_073_741_824.0),
    }
}

impl State {
    pub(super) fn start_of(&self, kind: Kind) -> PathBuf {
        let setting = match kind {
            Kind::Film => table::NETWORK_NFS_MOVIEDIR,
            Kind::Music => table::NETWORK_NFS_AUDIOPLAYERDIR,
            Kind::Picture => table::NETWORK_NFS_PICTUREDIR,
        };
        self.settings.get(setting).into()
    }

    /// Files of one kind, or the media servers.
    pub(super) fn show_disk(&mut self, kind: Option<Kind>) -> Vec<Effect> {
        let look = ListLook { icons: true, numbers: false, event_right: true, ..ListLook::default() };
        let mut screen = ListScreen::new(self.skin.clone(), self.profile.clone(), self.size, look);
        screen.set_clock(self.clock());
        let place = self.place_for(kind).unwrap_or(Place::Servers);
        let disk = Disk {
            screen,
            kind,
            all: false,
            place: place.clone(),
            above: None,
            items: Vec::new(),
            marked: HashSet::new(),
            selects: None,
            waits: true,
        };
        let mut effects = self.push(Content::Disk(Box::new(disk)));
        effects.extend(self.go_into(place));
        effects
    }

    fn disk(&mut self) -> Option<&mut Disk> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Disk(disk) => Some(&mut **disk),
            _ => None,
        })
    }

    fn go_into(&mut self, place: Place) -> Vec<Effect> {
        let Some(disk) = self.disk() else { return Vec::new() };
        disk.waits = true;
        let filter = Filter { kind: disk.kind, all: disk.all };
        let look = self.ask_media(|id| Job::Look(id, place, filter));
        self.fill_disk();
        vec![look, Effect::Draw]
    }

    pub(super) fn disk_read(&mut self, found: Found) -> Vec<Effect> {
        let by = By::from_number(self.settings.get(table::FILEBROWSER_SORTMETHOD));
        let Some(disk) = self.disk() else { return Vec::new() };
        let mut items = found.items;
        sort(&mut items, by);
        if disk.place != found.place {
            disk.marked.clear();
        }
        let selected = disk.selects.take().or_else(|| {
            let old = disk.item(disk.screen.selected()).filter(|_| disk.place == found.place)?;
            Some(old.name.clone())
        });
        (disk.items, disk.place, disk.above, disk.waits) = (items, found.place.clone(), found.above, false);
        let at = selected.and_then(|name| disk.row_of(&name)).unwrap_or_else(|| disk.first_row());
        let title = found.title;
        let slot = slot(disk.kind);
        disk.screen.set_title(title);
        self.media.places[slot] = Some(found.place);
        self.fill_disk();
        if let Some(disk) = self.disk() {
            disk.screen.select(at);
        }
        let mut effects = vec![Effect::Draw];
        if let Some(why) = found.trouble {
            effects.extend(self.tell(&why));
        }
        effects
    }

    /// A file may have come or gone.
    pub(super) fn disk_changed(&mut self) -> Vec<Effect> {
        let place = self.disk().map(|disk| disk.place.clone());
        place.map(|place| self.go_into(place)).unwrap_or_default()
    }

    fn fill_disk(&mut self) {
        let at = self.layers.iter().rposition(|layer| matches!(layer.content, Content::Disk(_)));
        let Some(Content::Disk(disk)) = at.map(|at| &self.layers[at].content) else { return };
        let shows_rights = self.settings.get(table::FILEBROWSER_SHOWRIGHTS);
        let row = |item: &Item| {
            let is_folder = item.is_folder();
            let lead = match &item.goes {
                _ if disk.marked.contains(&item.name) => "btn_checked",
                Goes::Into(_) => "folder",
                Goes::Plays(Kind::Film, _) => "movie",
                Goes::Plays(Kind::Music, _) => "mp3",
                Goes::Plays(Kind::Picture, _) => "picture",
            };
            let length = match &item.goes {
                Goes::Plays(_, track) if !track.length.is_zero() => super::jukebox::clock(track.length),
                _ => String::new(),
            };
            let date = if item.time > 0 { self.date(item.time) } else { String::new() };
            let size = if is_folder || item.size == 0 { String::new() } else { size(item.size) };
            let rights = item.mode.filter(|_| shows_rights && !is_folder).map_or_else(String::new, rights);
            let about = [length, rights, size, date].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>();
            Row { name: item.name.clone(), event: about.join("  "), lead: Some(lead), ..Row::default() }
        };
        let all = || Row { name: self.text("media.add_directory").to_owned(), lead: Some("folder"), ..Row::default() };
        let mut rows: Vec<_> = std::iter::repeat_with(all).take(disk.head()).collect();
        rows.extend(disk.items.iter().map(row));
        let servers = disk.place == Place::Servers;
        if rows.is_empty() {
            let text = match (disk.waits, servers) {
                (true, true) => "upnpbrowser.scanning",
                (true, false) => "plugins.wait",
                (false, true) => "upnpbrowser.noservers",
                (false, false) => "media.nothing",
            };
            rows.push(Row { name: self.text(text).to_owned(), dimmed: true, ..Row::default() });
        }
        let command = |name: &str, key: &str| Command::new(name, self.text(key));
        let mut commands = Vec::new();
        if let Some(kind) = disk.kind {
            let play = if kind == Kind::Picture { "pictureviewer.slideshow" } else { "audioplayer.play" };
            commands.push(command("sort", self.sorting()).on(Colour::Red));
            commands.push(command("mark", "filebrowser.mark").on(Colour::Yellow));
            let filter = if disk.all { "filebrowser.filter.inactive" } else { "filebrowser.filter.active" };
            commands.push(command("filter", filter).on(Colour::Blue));
            commands.push(command("play", play));
            commands.push(command("delete", "filebrowser.delete"));
        } else if servers {
            commands.push(command("again", "upnpbrowser.rescan").on(Colour::Blue));
        } else {
            commands.push(command("play", "audioplayer.play").on(Colour::Green));
        }
        if self.jukebox_plays() {
            commands.push(command("stop", "audioplayer.stop"));
        }
        let confirm = self.text(if disk.kind.is_some() { "filebrowser.select" } else { "messagebox.ok" }).to_owned();
        let options = self.text("action.options").to_owned();
        let title = if servers { "upnpbrowser.head" } else { "filebrowser.head" };
        let (title, is_new) = (self.text(title).to_owned(), disk.screen.title().is_empty());
        let Some(disk) = self.disk() else { return };
        let selected = disk.screen.selected();
        if servers || is_new {
            disk.screen.set_title(title);
        }
        disk.screen.set_rows(rows);
        disk.screen.select(selected);
        disk.screen.set_commands(confirm, options, commands);
    }

    fn sorting(&self) -> &'static str {
        const NAMES: [&str; 5] = [
            "filebrowser.sort.name",
            "filebrowser.sort.namedirsfirst",
            "filebrowser.sort.type",
            "filebrowser.sort.date",
            "filebrowser.sort.size",
        ];
        NAMES[By::from_number(self.settings.get(table::FILEBROWSER_SORTMETHOD)) as usize]
    }

    /// The place above, unless the viewer wants to stay below the first one.
    fn go_up(&mut self) -> Vec<Effect> {
        let stays = self.settings.get(table::FILEBROWSER_DENYDIRECTORYLEAVE);
        let Some(disk) = self.disk() else { return Vec::new() };
        let (above, place, kind) = (disk.above.clone(), disk.place.clone(), disk.kind);
        if stays && kind.is_some_and(|kind| place == Place::Dir(self.start_of(kind))) {
            return Vec::new();
        }
        let name = match &place {
            Place::Dir(dir) => dir.file_name().map(|name| name.to_string_lossy().into_owned()),
            Place::Shared(folder) => Some(folder.name.clone()),
            Place::Servers => None,
        };
        let Some(above) = above else { return Vec::new() };
        if let Some(disk) = self.disk() {
            disk.selects = name;
        }
        self.go_into(above)
    }

    pub(super) fn choose_on_disk(&mut self, index: usize) -> Vec<Effect> {
        let Some(disk) = self.disk().filter(|disk| !disk.waits) else { return Vec::new() };
        let Some(item) = disk.item(index).cloned() else { return self.take_directory(index, false) };
        if disk.marked.is_empty()
            && let Goes::Into(place) = item.goes
        {
            return self.go_into(place);
        }
        self.take_from_disk(&item, false)
    }

    /// All of the directory that is shown, if this row stands for it.
    fn take_directory(&mut self, row: usize, plays: bool) -> Vec<Effect> {
        let Some(disk) = self.disk().filter(|disk| row < disk.head()) else { return Vec::new() };
        disk.marked.clear();
        let place = disk.place.clone();
        self.collect(vec![Goes::Into(place)], Kind::Music, plays)
    }

    /// What is marked, or else this one.
    fn take_from_disk(&mut self, item: &Item, plays: bool) -> Vec<Effect> {
        let Some(disk) = self.disk() else { return Vec::new() };
        let Some(kind) = disk.kind else { return self.play_shared(item, plays) };
        let marked: Vec<_> =
            disk.items.iter().filter(|item| disk.marked.contains(&item.name)).map(|item| item.goes.clone()).collect();
        let chosen = if marked.is_empty() { vec![item.goes.clone()] } else { marked };
        disk.marked.clear();
        self.collect(chosen, kind, plays)
    }

    fn collect(&mut self, chosen: Vec<Goes>, kind: Kind, plays: bool) -> Vec<Effect> {
        let collect = self.ask_media(|id| Job::Collect(id, chosen, kind, plays));
        let mut effects = self.wait_for_media("filebrowser.head", "filebrowser.scan");
        effects.push(collect);
        effects
    }

    /// On a media server: all of a folder, or what is beside the chosen one, from there on.
    fn play_shared(&mut self, item: &Item, all: bool) -> Vec<Effect> {
        let beside = |disk: &Disk, wanted: Kind| -> Vec<Track> {
            let of_kind = disk.items.iter().filter_map(|item| match &item.goes {
                Goes::Plays(kind, track) if *kind == wanted => Some(track.clone()),
                _ => None,
            });
            of_kind.collect()
        };
        let Goes::Plays(kind, track) = &item.goes else {
            return if all { self.collect(vec![item.goes.clone()], Kind::Music, true) } else { Vec::new() };
        };
        let Some(tracks) = self.disk().map(|disk| beside(disk, *kind)) else { return Vec::new() };
        let at = tracks.iter().position(|other| other == track).unwrap_or(0);
        match kind {
            Kind::Film if all => self.start_reel(tracks, at),
            Kind::Film => self.start_reel(vec![track.clone()], 0),
            Kind::Music => self.play_these(tracks, at),
            Kind::Picture => self.show_these(tracks, at),
        }
    }

    pub(super) fn disk_command(&mut self, name: &str) -> Vec<Effect> {
        let Some(disk) = self.disk() else { return Vec::new() };
        let selected = disk.screen.selected();
        let item = disk.item(selected).cloned();
        match (name, item) {
            ("sort", _) => {
                let next =
                    (By::from_number(self.settings.get(table::FILEBROWSER_SORTMETHOD)) as usize + 1) % By::ALL.len();
                self.settings.set(table::FILEBROWSER_SORTMETHOD, next as i64);
                let by = By::from_number(next as i64);
                if let Some(disk) = self.disk() {
                    let name = disk.item(selected).map(|item| item.name.clone());
                    sort(&mut disk.items, by);
                    let at = name.and_then(|name| disk.row_of(&name));
                    at.into_iter().for_each(|at| disk.screen.select(at));
                }
                self.fill_disk();
                vec![Effect::SaveSettings, Effect::Draw]
            }
            ("filter", _) => {
                disk.all = !disk.all;
                self.disk_changed()
            }
            ("mark", Some(item)) => {
                if !disk.marked.remove(&item.name) {
                    disk.marked.insert(item.name);
                }
                let next = (selected + 1).min(disk.head() + disk.items.len() - 1);
                disk.screen.select(next);
                self.fill_disk();
                vec![Effect::Draw]
            }
            ("again", _) => self.disk_changed(),
            ("play", Some(item)) => self.take_from_disk(&item, true),
            ("play", None) => self.take_directory(selected, true),
            ("stop", _) => {
                let mut effects = self.stop_music();
                self.fill_disk();
                effects.push(Effect::Draw);
                effects
            }
            ("delete", Some(item)) => {
                let path = match item.goes {
                    Goes::Into(Place::Dir(path)) => path,
                    Goes::Plays(_, track) if !track.is_remote() => track.address.into(),
                    _ => return Vec::new(),
                };
                let text = format!(
                    "{} {} {}",
                    self.text("filebrowser.dodelete1"),
                    path.display(),
                    self.text("filebrowser.dodelete2")
                );
                self.ask(&text, false, Order::Media(MediaOrder::Delete(path)))
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn delete_file(&mut self, path: PathBuf) -> Vec<Effect> {
        let mut effects = self.forget_picture(&path);
        effects.push(Effect::Media(Job::Delete(path)));
        effects
    }

    /// Keys the list itself has no use for.
    pub(super) fn act_on_disk(&mut self, action: Action) -> Vec<Effect> {
        let Some(disk) = self.disk() else { return Vec::new() };
        match action {
            Action::Left => self.go_up(),
            Action::Right => match disk.item(disk.screen.selected()).map(|item| item.goes.clone()) {
                Some(Goes::Into(place)) if !disk.waits => self.go_into(place),
                _ => Vec::new(),
            },
            Action::Digit(digit) => {
                let Some(at) = next_with_letter(&disk.screen, digit) else { return Vec::new() };
                disk.screen.select(at);
                vec![Effect::Draw]
            }
            Action::PlayPause => self.disk_command("play"),
            Action::Stop => self.disk_command("stop"),
            Action::Mute if disk.kind.is_some() => self.disk_command("delete"),
            action => self.act_on_sound(action),
        }
    }
}
