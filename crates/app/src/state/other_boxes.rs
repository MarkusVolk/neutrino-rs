//! The other boxes at home: which ones there are, and their timers among those of this box.

use super::quick::Order;
use super::setup::{Does, Form, Line, Place, Takes, Words};
use super::timer_page::Page;
use super::*;
use crate::network::Hidden;
use crate::others::{Job, Login, News, Other, Why};
use nn_config::lists::RemoteBox;
use nn_timer::{Action as Task, NewTimer, Target};
use nn_ui::{Colour, MenuItem, Shortcut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Text {
    Address,
    Name,
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Number {
    Port,
    Enabled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OtherOrder {
    /// The page of the boxes.
    Boxes,
    /// The page of one of them, or of a new one.
    Box(Option<usize>),
    /// True once the viewer was asked.
    Forget(bool),
    /// A timer of another box, by the box and its number there.
    Timer(usize, u32),
    Fetch(usize, u32),
    Remove(usize, u32),
    /// A timer of this box: to which one, and then there.
    Send(u32),
    SendTo(u32, usize),
}

#[derive(Default)]
pub(super) struct Others {
    timers: Vec<Other>,
    /// Those that answered last time, and those that did not.
    there: HashSet<usize>,
    away: HashSet<usize>,
    /// The one on its page.
    slot: usize,
}

impl State {
    fn other_boxes(&self) -> Vec<(usize, RemoteBox)> {
        self.settings.remote_boxes().into_iter().filter(|(_, of)| of.enabled).collect()
    }

    fn login(&self, slot: usize) -> Option<Login> {
        let (_, of) = self.other_boxes().into_iter().find(|(at, _)| *at == slot)?;
        Some(Login { slot, of, password: Hidden(RemoteBox::password_key(slot)) })
    }

    /// Asks them for their timers.
    pub(super) fn ask_other_boxes(&self) -> Option<Effect> {
        let logins: Vec<_> = self.other_boxes().iter().filter_map(|(slot, _)| self.login(*slot)).collect();
        (!logins.is_empty()).then_some(Effect::Others(Job::Look(logins)))
    }

    pub fn others_news(&mut self, news: News) -> Vec<Effect> {
        match news {
            News::Has(slot, timers) => {
                self.others.there.remove(&slot);
                self.others.away.remove(&slot);
                self.others.timers.retain(|timer| timer.slot != slot);
                if let Some(timers) = timers {
                    self.others.there.insert(slot);
                    self.others.timers.extend(timers);
                } else {
                    self.others.away.insert(slot);
                }
                self.timers_changed();
                self.redraw()
            }
            News::Sent(id, Ok(())) => {
                let mut effects = self.delete_timer(id, true);
                effects.extend(self.ask_other_boxes());
                effects
            }
            News::Sent(_, Err(Why::NoChannel)) => self.tell_of("remotebox_channel_na"),
            News::Sent(_, Err(Why::NoAnswer)) | News::Removed(false) => self.tell_of("boxes.no_answer"),
            News::Removed(true) => self.ask_other_boxes().into_iter().collect(),
        }
    }

    fn name_of_box(&self, slot: usize) -> String {
        let boxes = self.settings.remote_boxes();
        boxes.into_iter().find(|(at, _)| *at == slot).map_or(String::new(), |(_, of)| of.name)
    }

    /// The timers of the others with their times, as they are in the list.
    pub(super) fn other_timer_lines(&self) -> Vec<(i64, Line)> {
        let is_known = |timer: &&Other| self.other_boxes().iter().any(|(slot, _)| *slot == timer.slot);
        let line = |timer: &Other| {
            let kind = self.text("timerlist.type.record");
            let what: Vec<_> =
                [&timer.channel_name, &timer.title].into_iter().filter(|t| !t.is_empty()).map(String::as_str).collect();
            let item = MenuItem {
                value: format!("{}: {kind}: {}", self.name_of_box(timer.slot), what.join(", ")),
                ..MenuItem::entry(self.timer_time(timer.alarm, timer.stop))
            };
            (timer.alarm, (item, Does::Do(Order::Other(OtherOrder::Timer(timer.slot, timer.id)))))
        };
        self.others.timers.iter().filter(is_known).map(line).collect()
    }

    pub(super) fn has_other_boxes(&self) -> bool {
        !self.other_boxes().is_empty()
    }

    pub(super) fn other_order(&mut self, order: OtherOrder) -> Vec<Effect> {
        match order {
            OtherOrder::Boxes => {
                let mut effects = self.show_form(Form::Timer(Page::Boxes));
                effects.extend(self.ask_other_boxes());
                effects
            }
            OtherOrder::Box(slot) => {
                self.others.slot = slot.unwrap_or_else(|| {
                    let used: Vec<usize> = self.settings.remote_boxes().into_iter().map(|(slot, _)| slot).collect();
                    (0..).find(|slot| !used.contains(slot)).unwrap_or(0)
                });
                self.show_form(Form::Timer(Page::Box))
            }
            OtherOrder::Forget(false) => {
                let text = format!("{}?\n{}", self.text("remotebox_del"), self.name_of_box(self.others.slot));
                self.ask(&text, false, Order::Other(OtherOrder::Forget(true)))
            }
            OtherOrder::Forget(true) => {
                let slot = self.others.slot;
                self.settings.remove_remote_box(slot);
                self.others.timers.retain(|timer| timer.slot != slot);
                // the page of the box goes, too
                let mut effects = self.pop();
                self.renew_forms(true);
                effects.push(Effect::Secret(RemoteBox::password_key(slot), Hidden(String::new())));
                effects.push(Effect::SaveSettings);
                effects
            }
            OtherOrder::Timer(slot, id) => self.show_other_timer(slot, id),
            OtherOrder::Fetch(slot, id) => self.fetch_timer(slot, id),
            OtherOrder::Remove(slot, id) => {
                let mut effects = self.pop();
                effects.extend(self.login(slot).map(|login| Effect::Others(Job::Remove(login, id))));
                effects
            }
            OtherOrder::Send(id) => self.choose_box(id),
            OtherOrder::SendTo(id, slot) => {
                let mut effects = self.close_choices();
                let timer = self.schedule.as_ref().and_then(|schedule| schedule.timer(id)).cloned();
                if let (Some(login), Some(timer)) = (self.login(slot), timer) {
                    effects.push(Effect::Others(Job::Send(login, Box::new(timer), self.margins())));
                }
                effects
            }
        }
    }

    /// The questions above the list go.
    fn close_choices(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        while matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Choice { .. })) {
            effects = self.pop();
        }
        effects
    }

    fn choose_box(&mut self, id: u32) -> Vec<Effect> {
        let entry = |(slot, of): (usize, RemoteBox)| {
            let is_there = self.others.there.contains(&slot);
            let order = is_there.then_some(Order::Other(OtherOrder::SendTo(id, slot)));
            (MenuItem { disabled: !is_there, ..MenuItem::entry(of.name) }, order)
        };
        let entries = self.other_boxes().into_iter().map(entry).collect();
        self.show_list("remotebox_head", entries, "boxes.none", 0)
    }

    fn other_timer(&self, slot: usize, id: u32) -> Option<&Other> {
        self.others.timers.iter().find(|timer| (timer.slot, timer.id) == (slot, id))
    }

    fn show_other_timer(&mut self, slot: usize, id: u32) -> Vec<Effect> {
        let Some(timer) = self.other_timer(slot, id) else { return Vec::new() };
        let title = format!("{}: {}", self.name_of_box(slot), timer.title);
        let is_known = self.lists.channel(timer.channel).is_some();
        let hint = if is_known { String::new() } else { self.text("remotebox_channel_na").to_owned() };
        let fetch = MenuItem { disabled: !is_known, hint, ..MenuItem::entry(self.text("boxes.fetch")) };
        let red = Some(Shortcut::Colour(Colour::Red));
        let entries = vec![
            (fetch, is_known.then_some(Order::Other(OtherOrder::Fetch(slot, id)))),
            (
                MenuItem { key: red, ..MenuItem::entry(self.text("timerlist.delete")) },
                Some(Order::Other(OtherOrder::Remove(slot, id))),
            ),
        ];
        self.show_choice(&title, entries, 0)
    }

    /// Records it here instead of there.
    fn fetch_timer(&mut self, slot: usize, id: u32) -> Vec<Effect> {
        let mut effects = self.close_choices();
        let Some(timer) = self.other_timer(slot, id).cloned() else { return effects };
        let (lead, lag) = timer.margins;
        let (alarm, stop) = (timer.alarm + lead, timer.stop - lag);
        let target = Target {
            channel: timer.channel,
            epg_start: timer.start,
            title: timer.title,
            margins: true,
            adjust: true,
            ..Target::default()
        };
        let action = Task::Record(target);
        let new = NewTimer { announce: alarm - 180, alarm, stop, repeat: timer.repeat, count: timer.count, action };
        let count = self.all_timers().count();
        effects.extend(self.add_unless_conflict(new));
        // after a question it stays there; better twice than not at all
        if self.all_timers().count() > count {
            effects.extend(self.login(slot).map(|login| Effect::Others(Job::Remove(login, id))));
        }
        effects
    }

    // --- the pages ---

    pub(super) fn boxes_lines(&self) -> Vec<Line> {
        let line = |(slot, of): (usize, RemoteBox)| {
            let value = match () {
                () if !of.enabled => "options.off",
                () if self.others.there.contains(&slot) => "boxes.there",
                () if self.others.away.contains(&slot) => "boxes.away",
                () => "plugins.wait",
            };
            let hint = format!("{}:{}", of.address, of.port);
            let item = MenuItem { value: self.text(value).to_owned(), hint, ..MenuItem::entry(of.name) };
            (item, Does::Do(Order::Other(OtherOrder::Box(Some(slot)))))
        };
        let mut lines: Vec<Line> = self.settings.remote_boxes().into_iter().map(line).collect();
        if lines.is_empty() {
            lines.push((MenuItem { disabled: true, ..MenuItem::entry(self.text("boxes.none")) }, Does::Nothing));
        }
        lines.push((MenuItem::separator(), Does::Nothing));
        let key = Some(Shortcut::Colour(Colour::Green));
        let add = MenuItem { key, ..MenuItem::entry(self.text("remotebox_add")) };
        lines.push((add, Does::Do(Order::Other(OtherOrder::Box(None)))));
        lines
    }

    fn edited_box(&self) -> RemoteBox {
        let slot = self.others.slot;
        let known = self.settings.remote_boxes().into_iter().find(|(at, _)| *at == slot);
        known.map_or(
            RemoteBox { address: String::new(), name: String::new(), port: 80, user: String::new(), enabled: true },
            |(_, of)| of,
        )
    }

    pub(super) fn box_lines(&self) -> Vec<Line> {
        let of = self.edited_box();
        // the settings know a box by its address
        let is_new = of.address.is_empty();
        let named = |name: &str| MenuItem { disabled: is_new, ..MenuItem::entry(self.text(name)) };
        let text = |name: &str, text| (MenuItem { value: self.box_text(text), ..named(name) }, text);
        let write = |(item, text)| (item, Does::Write(Words::Box(text)));
        let mut address = write(text("remotebox_rbaddr", Text::Address));
        address.0.disabled = false;
        let password = Words::Secret(RemoteBox::password_key(self.others.slot), "remotebox_pass");
        let key = Some(Shortcut::Colour(Colour::Red));
        vec![
            address,
            write(text("remotebox_rbname", Text::Name)),
            self.value_line(named("remotebox_port"), Place::Box(Number::Port), Takes::Number(1, 65535)),
            write(text("remotebox_user", Text::User)),
            (named("remotebox_pass"), Does::Write(password)),
            self.value_line(named("remotebox_onoff"), Place::Box(Number::Enabled), self.on_off()),
            (MenuItem::separator(), Does::Nothing),
            (MenuItem { key, ..named("remotebox_del") }, Does::Do(Order::Other(OtherOrder::Forget(false)))),
        ]
    }

    pub(super) fn box_title(&self) -> String {
        Some(self.edited_box().name).filter(|name| !name.is_empty()).unwrap_or(self.text("remotebox_add").to_owned())
    }

    pub(super) fn box_text(&self, text: Text) -> String {
        let of = self.edited_box();
        match text {
            Text::Address => of.address,
            Text::Name => of.name,
            Text::User => of.user,
        }
    }

    pub(super) fn box_number(&self, number: Number) -> i64 {
        let of = self.edited_box();
        match number {
            Number::Port => of.port.into(),
            Number::Enabled => of.enabled.into(),
        }
    }

    pub(super) fn set_box_number(&mut self, number: Number, value: i64) -> Vec<Effect> {
        self.change_box(|of| match number {
            Number::Port => of.port = u16::try_from(value).unwrap_or(80),
            Number::Enabled => of.enabled = value != 0,
        })
    }

    pub(super) fn set_box_text(&mut self, text: Text, words: &str) -> Vec<Effect> {
        let words = words.trim();
        // it becomes a part of an address
        let is_host = !words.is_empty() && !words.contains(|c: char| c.is_whitespace() || "/@?#:".contains(c));
        if text == Text::Address && !is_host {
            return self.tell_of("boxes.no_address");
        }
        self.change_box(|of| {
            let old = match text {
                Text::Address => {
                    if of.name.is_empty() || of.name == of.address {
                        words.clone_into(&mut of.name);
                    }
                    &mut of.address
                }
                Text::Name => &mut of.name,
                Text::User => &mut of.user,
            };
            words.clone_into(old);
        })
    }

    fn change_box(&mut self, change: impl FnOnce(&mut RemoteBox)) -> Vec<Effect> {
        let mut of = self.edited_box();
        change(&mut of);
        self.settings.set_remote_box(self.others.slot, &of);
        self.renew_forms(true);
        let mut effects = vec![Effect::SaveSettings, Effect::Draw];
        effects.extend(self.ask_other_boxes());
        effects
    }

    /// The recordings that have not begun.
    pub fn timers_to_send(&self) -> Vec<nn_timer::Timer> {
        let is_to_come =
            |timer: &&nn_timer::Timer| timer.recording().is_some() && timer.state != nn_timer::State::Running;
        self.all_timers().filter(is_to_come).cloned().collect()
    }

    /// A box by its name or its address, for the web.
    pub fn box_named(&self, name: &str, by_name: bool) -> Option<Login> {
        let is_it = |of: &RemoteBox| if by_name { of.name == name } else { of.address == name };
        let (slot, _) = self.settings.remote_boxes().into_iter().find(|(_, of)| is_it(of))?;
        self.login(slot)
    }
}
