//! Walks through the menus by the names of the entries, for clients (docs/contracts/mcp.md, 5).

use super::menus::HEAD;
use super::pages::{Entry, Value};
use super::quick::Order;
use super::remote::{STANDBY, VIEWER_ONLY, find};
use super::setup::{Does, menu_of, menu_of_mut};
use super::sources::SourceOrder;
use super::{Content, Effect, State};
use nn_config::{Kind, table};
use nn_ui::MenuItemKind;

const LONGEST: usize = 64;

pub struct Walk {
    pub path: Vec<String>,
    /// What the last entry of the path is to be.
    pub set: Option<String>,
    /// Closes the menus at the end.
    pub leave: bool,
    /// From the menu that is open instead of the main menu.
    pub here: bool,
    /// Without it the viewer sees nothing.
    pub visible: bool,
}

impl State {
    /// Goes through at once: nothing is drawn and no key counts before it is over. The answer says what was done.
    pub fn walk(&mut self, walk: &Walk) -> (Result<String, String>, Vec<Effect>) {
        if let Err(why) = self.may_walk(walk) {
            return (Err(why), Vec::new());
        }
        let mut effects = Vec::new();
        if !walk.here {
            if walk.visible {
                effects.extend(self.end_plugins());
                while !self.layers.is_empty() {
                    effects.extend(self.pop());
                }
            }
            effects.extend(self.show_main());
        }
        let said = self.follow_path(walk, &mut effects);
        if walk.leave || !walk.visible {
            effects.extend(self.close_menus());
        } else {
            self.stay();
        }
        (said, effects)
    }

    fn may_walk(&self, walk: &Walk) -> Result<(), String> {
        let why = if self.is_in_standby() {
            STANDBY
        } else if self.is_for_viewer() {
            VIEWER_ONLY
        } else if walk.path.len() > LONGEST {
            "the path is too long"
        } else if walk.path.is_empty() && (!walk.here || walk.set.is_some()) {
            "path is empty"
        } else if self.over.last().is_some_and(|over| over.has_answer) {
            "a dialog is open; answer it with tv_select"
        } else if walk.here && !self.has_menu() {
            "no menu is open"
        } else if walk.here && !walk.visible {
            "a walk from the open menu cannot be hidden"
        } else if !walk.here && self.film.is_some() {
            "a video plays; stop it first"
        } else if !walk.visible && !(self.is_bare() || self.info_shown()) {
            "a menu or dialog is open; close it first, or walk with visible or here"
        } else {
            return Ok(());
        };
        Err(why.into())
    }

    fn has_menu(&self) -> bool {
        matches!(
            self.layers.last().map(|layer| &layer.content),
            Some(Content::Page { .. } | Content::Form { .. } | Content::Choice { .. } | Content::Menu { .. })
        )
    }

    fn follow_path(&mut self, walk: &Walk, effects: &mut Vec<Effect>) -> Result<String, String> {
        for (at, name) in walk.path.iter().enumerate() {
            let is_last = at + 1 == walk.path.len();
            if !self.has_menu() {
                return Err(format!("stopped before \"{name}\"; answer what is open with tv_select or tv_input"));
            }
            let entry = self.point_at(name)?;
            if let Some((place, takes)) = self.pointed_value() {
                match &walk.set {
                    _ if !is_last => return Err(format!("\"{name}\" is a setting; it is changed with set")),
                    None => break,
                    Some(value) => {
                        let number = takes.find(value.trim())?;
                        effects.extend(self.put(place, number));
                        return Ok(format!("{name} = {}", takes.text(number)));
                    }
                }
            }
            if let (Some(value), true, Some(Does::Write(words))) = (&walk.set, is_last, self.pointed_line()) {
                effects.extend(self.write(words.clone()));
                effects.extend(self.input(value)?);
                return Ok(format!("done: {name}"));
            }
            match (&walk.set, entry) {
                (Some(value), Some(entry)) if is_last => {
                    let (now, done) = self.set_by_name(entry, value)?;
                    effects.extend(done);
                    return Ok(format!("{name} = {now}"));
                }
                (Some(_), _) if is_last => return Err(format!("\"{name}\" is no setting")),
                (_, Some(Entry::Value(_) | Entry::Language | Entry::Dear(..))) => {
                    if is_last {
                        break;
                    }
                    return Err(format!("\"{name}\" is a setting; it is changed with set"));
                }
                // unseen, nothing but pages may open
                (_, entry) if !walk.visible && !self.opens_page(entry) => {
                    return Err(format!("\"{name}\" is no menu of settings"));
                }
                _ => effects.extend(self.select(name)?),
            }
        }
        Ok(format!("done{}", self.what_it_takes()))
    }

    /// Goes to the entry, without choosing it. Some if it is one of our own pages.
    fn point_at(&mut self, name: &str) -> Result<Option<&'static Entry>, String> {
        let Some(screen) = self.layers.last_mut().and_then(|layer| menu_of_mut(&mut layer.content)) else {
            return Err("no menu is open".into());
        };
        let shown = |item: &nn_ui::MenuItem| item.kind != MenuItemKind::Separator;
        let names: Vec<_> = screen.items().iter().map(|item| shown(item).then(|| item.name.clone())).collect();
        let at = find(names.iter().map(Option::as_deref), name.trim(), "entry")?;
        if !screen.choose(at) {
            return Err(format!("the entry \"{name}\" cannot be chosen"));
        }
        Ok(at.checked_sub(HEAD).and_then(|_| self.page_entry(at)))
    }

    /// The entry gone to leads to more settings.
    fn opens_page(&self, entry: Option<&Entry>) -> bool {
        let selected = || menu_of(&self.layers.last()?.content)?.selected();
        match entry {
            Some(entry) => matches!(
                entry,
                Entry::Page(..)
                    | Entry::Order(
                        _,
                        _,
                        _,
                        Order::Scan
                            | Order::Tuners
                            | Order::Open(_)
                            | Order::Show(_)
                            | Order::Source(_, SourceOrder::Open)
                    )
            ),
            None => selected().and_then(|at| self.form_line(at)).is_some_and(|(_, does)| matches!(does, Does::Open(_))),
        }
    }

    fn pointed_line(&self) -> Option<Does> {
        let at = menu_of(&self.layers.last()?.content)?.selected()?;
        Some(self.form_line(at)?.1.clone())
    }

    /// The entry gone to is a value of a page whose settings are kept elsewhere.
    fn pointed_value(&self) -> Option<(super::setup::Place, super::setup::Takes)> {
        match self.pointed_line()? {
            Does::Value(place, takes) => Some((place, takes)),
            _ => None,
        }
    }

    /// The new value as it is shown.
    fn set_by_name(&mut self, entry: &'static Entry, wanted: &str) -> Result<(String, Vec<Effect>), String> {
        let wanted = wanted.trim();
        let effects = match entry {
            Entry::Value(value) => match value.setting.kind {
                Kind::Text { .. } => self.set_text(value.setting.key, wanted),
                _ => {
                    let number = self.number_by_name(value, wanted)?;
                    self.set_number(value.setting, number)
                }
            },
            Entry::Language => {
                let at = find(self.languages.iter().map(|name| Some(name.as_str())), wanted, "language")?;
                let name = self.languages[at].clone();
                self.set_text(table::LANGUAGE.info().key, &name)
            }
            Entry::Dear(kind, _, at) => {
                let texts = self.dear_languages();
                let names = texts.iter().map(|(name, _)| Some(name.as_str()));
                let name = texts[find(names, wanted, "language")?].1.clone();
                self.set_text(&format!("{kind}_{at}"), &name)
            }
            _ => return Err("the last entry of path is no setting".into()),
        };
        Ok((self.page_item(entry).value, effects))
    }

    fn number_by_name(&self, value: &Value, wanted: &str) -> Result<i64, String> {
        let names = self.names_of(value);
        if let Some((number, _)) = names.iter().find(|(_, name)| name.to_lowercase() == wanted.to_lowercase()) {
            return Ok(*number);
        }
        if let Kind::Int { min, max, .. } = value.setting.kind {
            let number = wanted.strip_suffix(self.text(value.unit)).unwrap_or(wanted).trim().parse::<i64>();
            if let Some(number) = number.ok().filter(|number| (min..=max).contains(number)) {
                return Ok(number);
            }
        }
        Err(format!("no value \"{wanted}\"; it takes {}", self.takes(value)))
    }

    /// The values with a text.
    fn names_of(&self, value: &Value) -> Vec<(i64, String)> {
        let numbers: Vec<_> = match value.setting.kind {
            Kind::Bool { .. } => vec![0, 1],
            Kind::Choice { values, .. } => values.iter().map(|(number, _)| *number).collect(),
            _ => value.names.iter().map(|(number, _)| *number).collect(),
        };
        numbers.into_iter().map(|number| (number, self.number_text(value, number))).collect()
    }

    fn takes(&self, value: &Value) -> String {
        let mut takes: Vec<_> = self.names_of(value).into_iter().map(|(_, name)| name).collect();
        match value.setting.kind {
            Kind::Int { min, max, .. } => takes.push(format!("{min} to {max}")),
            Kind::Text { .. } => takes.push("a text".into()),
            _ => {}
        }
        takes.join(", ")
    }

    /// What the settings of the open page can be.
    fn what_it_takes(&self) -> String {
        let page = match self.layers.last().map(|layer| &layer.content) {
            Some(Content::Page { page, .. }) => page,
            Some(Content::Form { screen, does, .. }) => {
                let line = |(item, does): (&nn_ui::MenuItem, &Does)| match does {
                    Does::Value(_, takes) if !item.disabled => Some(format!("\n{}: {}", item.name, takes.words())),
                    _ => None,
                };
                let lines: String = screen.items().iter().zip(does).filter_map(line).collect();
                return if lines.is_empty() { lines } else { format!("\nValues:{lines}") };
            }
            _ => return String::new(),
        };
        let line = |entry: &Entry| match entry {
            Entry::Value(value) => Some(format!("\n{}: {}", self.page_item(entry).name, self.takes(value))),
            Entry::Language => Some(format!("\n{}: {}", self.page_item(entry).name, self.languages.join(", "))),
            _ => None,
        };
        let lines: String = page.entries.iter().filter_map(line).collect();
        if lines.is_empty() { lines } else { format!("\nValues:{lines}") }
    }
}
