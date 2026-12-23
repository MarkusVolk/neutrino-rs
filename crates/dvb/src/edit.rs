//! Changing bouquets and the stored channels. The files are changed, not written anew: entries and attributes
//! nobody knows stay. Afterwards the lists have to be loaded again.
//! Formats: docs/contracts/files.md, sections 2.1 to 2.3.

mod scanned;
mod services;
mod xml;

pub use scanned::{Found, Pids, Scanned};
pub use services::{Services, save_web_numbers};

use crate::lists::{Channel, Place, nearby};
use crate::{ChannelId, Lists, Options, Result};
use std::collections::HashSet;
use std::path::Path;
use xml::{Element, Item};

/// The name of the favourites bouquet in the file; shown is one in the language of the viewer.
pub(crate) const FAVOURITES: &str = "Favorites";

const PROVIDERS: &str = "bouquets.xml";
const USERS: &str = "ubouquets.xml";

/// What a bouquet is about, apart from its channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info<'a> {
    pub name: &'a str,
    /// Made or changed by the user.
    pub user: bool,
    pub favourites: bool,
    pub hidden: bool,
    pub locked: bool,
    /// The guide scan looks at its channels.
    pub scanned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Name,
    Number,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Bouquet {
    user: bool,
    element: Element,
}

/// The bouquets of bouquets.xml and ubouquets.xml in the order they are shown, those of the user first. Hidden
/// and empty ones are there as well. Bouquets and channels are named by their place in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bouquets {
    list: Vec<Bouquet>,
    /// The roots of both files, with everything but the bouquets.
    providers: Element,
    users: Element,
    write_names: u32,
}

impl Bouquets {
    /// Fails if one of the files is broken: it is not written over then.
    pub fn load(dir: &Path) -> Result<Self> {
        let file = |name| xml::load(&dir.join(name)).map(|root| root.unwrap_or_else(xml::zapit));
        let (mut users, mut providers) = (file(USERS)?, file(PROVIDERS)?);
        let mut list = take_bouquets(&mut users, true);
        let mut provided = take_bouquets(&mut providers, false);
        provided.sort_by_cached_key(|bouquet| key(bouquet.info().name));
        list.append(&mut provided);
        Ok(Self { list, providers, users, write_names: Options::load(dir)?.write_names })
    }

    pub fn iter(&self) -> impl Iterator<Item = Info<'_>> {
        self.list.iter().map(Bouquet::info)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The channels of one kind, as they are numbered in the calls below. One that is not in the lists is
    /// left out, but stays in the file.
    pub fn channels(&self, bouquet: usize, lists: &Lists, radio: bool) -> Vec<ChannelId> {
        self.list
            .get(bouquet)
            .map(|b| b.places(lists, radio).into_iter().map(|(_, id)| id).collect())
            .unwrap_or_default()
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.iter().position(|bouquet| bouquet.name == name)
    }

    /// Behind the others of the user; its place.
    pub fn create(&mut self, name: &str) -> usize {
        let at = self.list.iter().position(|bouquet| !bouquet.user).unwrap_or(self.list.len());
        let mut element = Element::new("Bouquet");
        element.set("name", Some(name));
        self.list.insert(at, Bouquet { user: true, element });
        at
    }

    /// A bouquet of the provider becomes one of the user by that, or the next scan would bring the old name back.
    /// False for the favourites, which are known by their name.
    pub fn rename(&mut self, bouquet: usize, name: &str) -> bool {
        self.change(bouquet, |bouquet| {
            let free = !bouquet.info().favourites && !name.is_empty();
            if free {
                bouquet.element.set("name", Some(name));
                bouquet.user = true;
            }
            free
        })
    }

    pub fn remove(&mut self, bouquet: usize) -> bool {
        bouquet < self.list.len() && {
            self.list.remove(bouquet);
            true
        }
    }

    /// To the place `to` has now. Lasts only among the bouquets of the user: the others are shown by name.
    pub fn shift(&mut self, from: usize, to: usize) -> bool {
        from.max(to) < self.list.len() && {
            let bouquet = self.list.remove(from);
            self.list.insert(to, bouquet);
            true
        }
    }

    /// Takes it out of the lists, but not out of the file.
    pub fn hide(&mut self, bouquet: usize, hidden: bool) -> bool {
        self.flag(bouquet, "hidden", hidden)
    }

    /// Marks it for the guide scan; that for channels is nn-scan.
    pub fn scan(&mut self, bouquet: usize, scanned: bool) -> bool {
        self.flag(bouquet, "epg", scanned)
    }

    fn flag(&mut self, bouquet: usize, name: &str, on: bool) -> bool {
        self.change(bouquet, |bouquet| {
            bouquet.element.set_flag(name, on);
            true
        })
    }

    fn change(&mut self, bouquet: usize, change: impl FnOnce(&mut Bouquet) -> bool) -> bool {
        self.list.get_mut(bouquet).is_some_and(change)
    }

    /// At the end. False if it is in there already, or in no list.
    pub fn add_channel(&mut self, bouquet: usize, id: ChannelId, lists: &Lists) -> bool {
        let Some(channel) = lists.channel(id) else { return false };
        // both belong to the channel, not to the bouquet, so the other entries of it have them as well
        let known = |name: &str| {
            let mut same = self.list.iter().flat_map(|bouquet| bouquet.entries(id, lists));
            same.find_map(|entry| entry.get(name)).map(str::to_owned)
        };
        let (locked, user_name) = (known("l"), channel.user_name.clone());
        self.change(bouquet, |bouquet| {
            // only the file of the user can hold what no tuner brings
            if bouquet.entries(id, lists).next().is_some() || !bouquet.user && channel.transponder.is_none() {
                return false;
            }
            let mut entry = Element::new("S");
            describe(&mut entry, channel);
            entry.set("un", user_name.as_deref().filter(|_| bouquet.user));
            entry.set("l", locked.as_deref());
            bouquet.element.children.push(Item::Element(entry));
            true
        })
    }

    /// To the favourites, which are made if there are none.
    pub fn add_favourite(&mut self, id: ChannelId, lists: &Lists) -> bool {
        let found = self.iter().position(|bouquet| bouquet.user && bouquet.favourites);
        let bouquet = found.unwrap_or_else(|| self.create(FAVOURITES));
        self.add_channel(bouquet, id, lists)
    }

    pub fn remove_channel(&mut self, bouquet: usize, id: ChannelId, lists: &Lists) -> bool {
        self.change(bouquet, |bouquet| {
            let user = bouquet.user;
            let items = &mut bouquet.element.children;
            let before = items.len();
            items.retain(|item| !matches!(item, Item::Element(entry) if resolve(entry, user, lists) == Some(id)));
            items.len() < before
        })
    }

    /// Whether any bouquet has the channel. The old web interface deletes one that is in none; that is up to
    /// the caller, see [`Services::remove`].
    pub fn holds(&self, id: ChannelId, lists: &Lists) -> bool {
        self.list.iter().any(|bouquet| bouquet.entries(id, lists).next().is_some())
    }

    /// Places as in [`Self::channels`].
    pub fn shift_channel(&mut self, bouquet: usize, from: usize, to: usize, lists: &Lists, radio: bool) -> bool {
        self.change(bouquet, |bouquet| {
            let mut places = bouquet.places(lists, radio);
            from.max(to) < places.len() && {
                let moved = places.remove(from);
                places.insert(to, moved);
                bouquet.arrange(&places);
                true
            }
        })
    }

    /// Television and radio, each for itself. Provider bouquets are shown by name in any case.
    pub fn sort(&mut self, bouquet: usize, order: Order, lists: &Lists) -> bool {
        self.change(bouquet, |bouquet| {
            for radio in [false, true] {
                let mut places = bouquet.places(lists, radio);
                match order {
                    Order::Name => places.sort_by_cached_key(|(_, id)| key(lists.channels[id].display_name())),
                    Order::Number => places.sort_by_key(|(_, id)| lists.channels[id].number),
                }
                bouquet.arrange(&places);
            }
            true
        })
    }

    /// The name the user gives a channel, in all bouquets of the user; None goes back to that of the sender.
    /// False if none of them has the channel.
    pub fn rename_channel(&mut self, id: ChannelId, name: Option<&str>, lists: &Lists) -> bool {
        let mut found = false;
        for bouquet in self.list.iter_mut().filter(|bouquet| bouquet.user) {
            for entry in bouquet.element.elements_mut().filter(|entry| resolve(entry, true, lists) == Some(id)) {
                entry.set("un", name.filter(|name| !name.is_empty()));
                found = true;
            }
        }
        found
    }

    /// Writes both files. Entries follow a channel whose transponder has moved.
    pub fn save(&self, dir: &Path, lists: &Lists) -> Result<()> {
        // that of the user first: after a rename a bouquet may be in both for a moment, but never in none
        for (name, root, user, with_names) in [
            (USERS, &self.users, true, self.write_names & 1),
            (PROVIDERS, &self.providers, false, self.write_names & 2),
        ] {
            let mut root = root.clone();
            for bouquet in self.list.iter().filter(|bouquet| bouquet.user == user) {
                let mut element = bouquet.element.clone();
                for entry in element.elements_mut().filter(|entry| entry.name == "S") {
                    let Some(channel) = resolve(entry, user, lists).and_then(|id| lists.channel(id)) else { continue };
                    if channel.transponder.is_some() || channel.url.is_some() {
                        describe(entry, channel);
                    }
                    // nothing else has the name of a web or missing channel
                    if with_names == 0 && channel.transponder.is_some() {
                        entry.set("n", None);
                    }
                }
                root.children.push(Item::Element(element));
            }
            let path = dir.join(name);
            // no file without need
            if root != xml::zapit() || path.exists() {
                xml::save(&path, &root)?;
            }
        }
        Ok(())
    }
}

/// All channels and bouquets, also what the user added by hand.
pub fn delete_all(dir: &Path) -> Result<()> {
    let error = |path: &Path, e| crate::Error::Io { path: path.to_owned(), source: e };
    for entry in std::fs::read_dir(dir).map_err(|e| error(dir, e))? {
        let path = entry.map_err(|e| error(dir, e))?.path();
        if path.extension().is_some_and(|extension| extension == "xml") {
            std::fs::remove_file(&path).map_err(|e| error(&path, e))?;
        }
    }
    Ok(())
}

fn take_bouquets(root: &mut Element, user: bool) -> Vec<Bouquet> {
    let is_bouquet = |item: &mut Item| matches!(item, Item::Element(element) if element.name == "Bouquet");
    let taken = root.children.extract_if(.., is_bouquet);
    let bouquet = |item| if let Item::Element(element) = item { Some(Bouquet { user, element }) } else { None };
    taken.filter_map(bouquet).collect()
}

impl Bouquet {
    fn info(&self) -> Info<'_> {
        let is_on = |name| self.element.get(name) == Some("1");
        let name = self.element.get("name").unwrap_or("Unknown");
        Info {
            name,
            user: self.user,
            favourites: name.eq_ignore_ascii_case(FAVOURITES),
            hidden: is_on("hidden"),
            locked: is_on("locked"),
            scanned: is_on("epg"),
        }
    }

    fn entries(&self, id: ChannelId, lists: &Lists) -> impl Iterator<Item = &Element> {
        self.element.elements().filter(move |entry| resolve(entry, self.user, lists) == Some(id))
    }

    /// Where the channels stand among the children, each once.
    fn places(&self, lists: &Lists, radio: bool) -> Vec<(usize, ChannelId)> {
        let mut seen = HashSet::new();
        let channel = |(at, item): (usize, &Item)| {
            let Item::Element(entry) = item else { return None };
            let id = resolve(entry, self.user, lists)
                .filter(|&id| lists.channels[&id].is_radio() == radio && seen.insert(id))?;
            Some((at, id))
        };
        self.element.children.iter().enumerate().filter_map(channel).collect()
    }

    /// Puts entries in another order, on the places they have together.
    fn arrange(&mut self, order: &[(usize, ChannelId)]) {
        let entries: Vec<Item> = order.iter().map(|&(at, _)| self.element.children[at].clone()).collect();
        let mut places: Vec<usize> = order.iter().map(|&(at, _)| at).collect();
        places.sort_unstable();
        for (at, entry) in places.into_iter().zip(entries) {
            self.element.children[at] = entry;
        }
    }
}

/// The channel an entry means, by the rules the lists are loaded with.
fn resolve(entry: &Element, user: bool, lists: &Lists) -> Option<ChannelId> {
    if entry.name != "S" {
        return None;
    }
    let place = Place::of(|name| entry.get(name));
    let received = |id| lists.channel(id).is_some_and(|channel| channel.transponder.is_some());
    if received(place.id) || user && lists.channels.contains_key(&place.id) {
        return Some(place.id);
    }
    if !user && !lists.cable_only() {
        return None;
    }
    let same = lists.channels.keys().filter(|id| !place.id.is_web() && id.without_place() == place.id.without_place());
    nearby(lists, same.copied(), place)
}

/// Writes down where a channel is and what it is called.
fn describe(entry: &mut Element, channel: &Channel) {
    if let Some(url) = &channel.url {
        entry.set("u", Some(url));
        entry.set("r", channel.is_radio().then_some("1"));
    } else if let Some(transponder) = channel.transponder {
        let hex = |value: u16| format!("{value:x}");
        entry.set("i", Some(&hex(channel.id.service_id())));
        entry.set("t", Some(&hex(channel.id.stream_id())));
        entry.set("on", Some(&hex(channel.id.network_id())));
        entry.set("s", Some(&channel.position.to_string()));
        entry.set("frq", Some(&(transponder.freq_id() as i16).to_string()));
    }
    entry.set("n", Some(&channel.name));
}

/// How the old program sorts names.
fn key(name: &str) -> Vec<u8> {
    name.to_ascii_lowercase().into_bytes()
}

#[cfg(test)]
mod tests;
