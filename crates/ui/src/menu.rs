//! A menu in the looks of the old ones: a window as high as its items, a hint for the selected one below.

use crate::canvas::Paint;
use crate::window::{LINK, Metrics, Scale, Window, colour_icon, draw_framed, draw_link, draw_scrollbar};
use crate::{Action, Canvas, Colour, Corners, Face, Image, Profile, Rect, Reply, Screen, Skin, Text};
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuItemKind {
    /// Leaves the menu; for the caller it is an item like others.
    Back,
    /// A line, with the name in it if there is one.
    Separator,
    #[default]
    Entry,
}

/// A key that chooses an item, on devices that have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Colour(Colour),
    Digit(u8),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub kind: MenuItemKind,
    pub name: String,
    /// Shown on the right.
    pub value: String,
    /// The longest value it may get, so that the menu is wide enough for it.
    pub longest: String,
    /// Drawn as a switch instead of the value.
    pub switch: Option<bool>,
    /// Shown below the menu while the item is selected.
    pub hint: String,
    /// The icon beside the hint, by name or path.
    pub picture: String,
    pub key: Option<Shortcut>,
    pub disabled: bool,
}

impl MenuItem {
    pub fn back() -> Self {
        Self { kind: MenuItemKind::Back, name: "Back".into(), ..Self::default() }
    }

    pub fn separator() -> Self {
        Self { kind: MenuItemKind::Separator, ..Self::default() }
    }

    pub fn entry(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    fn selectable(&self) -> bool {
        !self.disabled && self.kind != MenuItemKind::Separator
    }
}

/// What has to be drawn again.
enum Stale {
    All,
    Page,
    Items(Vec<usize>),
}

struct Faces {
    item: Rc<Face>,
    hint: Rc<Face>,
    foot: Rc<Face>,
}

/// What a menu shows.
#[derive(Clone, Debug, Default)]
pub struct MenuData {
    pub title: String,
    pub icon: String,
    pub items: Vec<MenuItem>,
    /// Without a selectable item there the next one is taken.
    pub selected: usize,
    /// What coloured keys do besides choosing items, where there are any.
    pub foot: Vec<(Colour, String)>,
}

pub struct MenuScreen {
    skin: Rc<Skin>,
    profile: Rc<Profile>,
    faces: Faces,
    window: Window,
    /// The first item of each page, and the number of items.
    pages: Vec<usize>,
    /// The first item drawn with the last page, which is filled up from the page before.
    last_from: usize,
    /// The width of the items and of the column of icons in them.
    item_width: i32,
    icon_width: i32,
    switch_height: i32,
    /// The height of the highest page.
    content_h: i32,
    foot: Vec<(Colour, String)>,
    hint_box: Option<Rect>,
    items: Vec<MenuItem>,
    selected: Option<usize>,
    stale: Stale,
}

impl MenuScreen {
    /// A menu in the middle of a picture of this size.
    pub fn new(skin: Rc<Skin>, profile: Rc<Profile>, (width, height): (i32, i32), data: MenuData) -> Self {
        let MenuData { title, icon, mut items, selected, mut foot } = data;
        foot.retain(|_| profile.has_colours);
        let style = skin.style.get();
        if !style.hints {
            items.iter_mut().for_each(|item| item.hint.clear());
        }
        if style.numbers {
            number(&mut items, &profile);
        }
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let faces = Faces {
            item: skin.face(height, Text::Menu, true),
            hint: skin.face(height, Text::MenuHint, false),
            foot: skin.face(height, Text::MenuFoot, false),
        };
        let foot_h = if foot.is_empty() { 0 } else { (faces.foot.height() + s.px(6)).max(m.icon + s.px(4)) };
        let line = s.px(LINK);
        let hint_h = (2 * faces.hint.height() + 2 * m.small_gap).max(s.px(32) + 2 * m.small_gap);
        let hinted = items.iter().any(|i| !i.hint.is_empty());

        let highest =
            (height - if hinted { hint_h } else { 0 }) * 9 / 10 - Window::head_height(&skin, s) - m.gap - foot_h;
        let heights: Vec<_> = items.iter().map(|i| item_height(i, &faces.item, &m)).collect();
        let (pages, content_h) = pages(&heights, highest);
        let last_from = fill_up(&heights, content_h);
        let scrollbar = if pages.len() > 2 { m.scrollbar } else { 0 };

        let icon_width = m.icon + m.gap;
        let switch_height = s.px(21).min(faces.item.height());
        let text = |i: &MenuItem| {
            let switch = switch(&skin, i, switch_height).map_or(0, |image| image.width());
            let value = faces.item.width(&i.value).max(faces.item.width(&i.longest)).max(switch);
            faces.item.width(&i.name) + if value == 0 { 0 } else { value + m.gap }
        };
        let widest = items.iter().map(text).max().unwrap_or(0) + 2 * m.gap;
        let labels = foot.iter().map(|(_, label)| m.icon + m.small_gap + 2 * m.gap + faces.foot.width(label)).max();
        let labels = labels.unwrap_or(0) * foot.len() as i32;
        let widest = (widest.max(width * 3 / 10) + icon_width + scrollbar).max(labels);
        let room = width - 2 * line - 2 * m.gap - m.shadow;

        // the gap keeps the last item off the round corners
        let body = (widest.min(room), content_h + m.gap.max(m.radius).max(foot_h + m.small_gap));
        let window = Window::new(&skin, s, title, &icon, body, room);
        let outer = window.outer();
        let below = if hinted { m.small_gap + hint_h + m.shadow } else { 0 };
        let edge = (line + 2 * m.gap, s.px(12));
        let (x, y) = style.menus.of((outer.w, outer.h + below), (width, height), edge);
        let window = window.at(x, y);
        let hint_box =
            hinted.then(|| Rect::new(window.body.x, window.outer().bottom() + m.small_gap, window.body.w, hint_h));

        let item_width = window.body.w - scrollbar;
        let next = (selected..items.len()).chain((0..selected.min(items.len())).rev());
        let selected = next.into_iter().find(|i| items[*i].selectable());
        Self {
            skin,
            profile,
            faces,
            window,
            pages,
            last_from,
            item_width,
            icon_width,
            switch_height,
            content_h,
            foot,
            hint_box,
            items,
            selected,
            stale: Stale::All,
        }
    }

    /// The same items with other values.
    pub fn update(&mut self, mut items: Vec<MenuItem>) {
        debug_assert_eq!(items.len(), self.items.len());
        let style = self.skin.style.get();
        if !style.hints {
            items.iter_mut().for_each(|item| item.hint.clear());
        }
        if style.numbers {
            number(&mut items, &self.profile);
        }
        self.items = items;
        if !matches!(self.stale, Stale::All) {
            self.stale = Stale::Page;
        }
    }

    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn title(&self) -> &str {
        self.window.title()
    }

    /// As if the viewer had gone to an item and pressed OK. False if it cannot be chosen.
    pub fn choose(&mut self, item: usize) -> bool {
        let is_there = self.items.get(item).is_some_and(MenuItem::selectable);
        if is_there {
            self.select(item);
        }
        is_there
    }

    /// The page an item is on.
    fn page_of(&self, item: usize) -> usize {
        self.pages.partition_point(|first| *first <= item).saturating_sub(1).min(self.pages.len() - 2)
    }

    fn page(&self) -> usize {
        self.selected.map_or(0, |s| self.page_of(s))
    }

    fn on_page(&self) -> Range<usize> {
        let page = self.page();
        self.pages[page]..self.pages[page + 1]
    }

    fn shown(&self) -> Range<usize> {
        let page = self.on_page();
        if page.end == self.items.len() { self.last_from..page.end } else { page }
    }

    fn select(&mut self, item: usize) {
        let Some(old) = self.selected.filter(|old| *old != item) else { return };
        if self.page_of(old) != self.page_of(item) {
            self.stale = Stale::Page;
        } else if let Stale::Items(items) = &mut self.stale {
            items.extend([old, item]);
        }
        self.selected = Some(item);
    }

    fn step(&mut self, forward: bool) {
        let (Some(at), n) = (self.selected, self.items.len()) else { return };
        let mut others = (1..n).map(|i| (at + if forward { i } else { n - i }) % n);
        if let Some(i) = others.find(|i| self.items[*i].selectable()) {
            self.select(i);
        }
    }

    /// To the first item of the next page or the last one of the page before.
    fn turn(&mut self, forward: bool) {
        let shown = self.on_page();
        let to = if forward {
            (shown.end..self.items.len()).find(|i| self.items[*i].selectable())
        } else {
            (0..shown.start).rev().find(|i| self.items[*i].selectable())
        };
        // on the last page to its end
        let to = to.or_else(|| {
            let mut ends = shown.filter(|i| self.items[*i].selectable());
            if forward { ends.next_back() } else { ends.next() }
        });
        if let Some(i) = to {
            self.select(i);
        }
    }

    fn press(&mut self, key: Shortcut) -> Reply {
        let mut owners = (0..self.items.len()).filter(|i| self.items[*i].key == Some(key)).peekable();
        if owners.peek().is_none() {
            return Reply::Ignored;
        }
        match owners.find(|i| self.items[*i].selectable()) {
            Some(i) => {
                self.select(i);
                Reply::Chosen(i)
            }
            None => Reply::Handled,
        }
    }

    fn item_rect(&self, index: usize) -> Rect {
        let height = |i| item_height(&self.items[i], &self.faces.item, &self.window.m);
        let y: i32 = (self.shown().start..index).map(height).sum();
        let b = self.window.body;
        Rect::new(b.x, b.y + y, self.item_width, height(index))
    }

    fn draw_item(&self, canvas: &mut Canvas, index: usize) {
        let (t, m, f) = (&self.skin.theme, &self.window.m, &self.faces.item);
        let item = &self.items[index];
        let r = self.item_rect(index);
        canvas.fill(r, t.content[0]);
        if item.kind == MenuItemKind::Separator {
            canvas.fill(Rect::new(r.x + m.gap, r.y + r.h / 2, r.w - 2 * m.gap, 1), t.content[1]);
            if !item.name.is_empty() {
                let w = f.width(&item.name).min(r.w - 2 * m.gap);
                let x = r.x + (r.w - w) / 2;
                canvas.fill(Rect::new(x - m.small_gap, r.y, w + 2 * m.small_gap, r.h), t.content[0]);
                f.draw(canvas, x, f.baseline(r.y, r.h), w, &item.name, t.inactive_text);
            }
            return;
        }
        let selected = self.selected == Some(index);
        let (ground, text) = match (item.disabled, selected) {
            (true, _) => (t.inactive[0], t.inactive_text),
            (_, true) => (t.selected[0], t.selected_text),
            _ => (t.content[0], t.content_text),
        };
        canvas.fill_round(r, m.radius, Corners::ALL, ground);
        if let Some(i) = self.icon(item, selected) {
            let column = Rect::new(r.x + m.gap, r.y, self.icon_width - m.gap, r.h);
            canvas.blit(&i, column.x + (column.w - i.width()) / 2, r.y + (r.h - i.height()) / 2);
        }
        let base = f.baseline(r.y, r.h);
        let (x, end) = (r.x + self.icon_width + m.gap, r.right() - m.gap);
        let switch = switch(&self.skin, item, self.switch_height);
        let room = end - x - switch.as_ref().map_or(0, |image| image.width() + m.gap);
        let used = f.draw(canvas, x, base, room, &item.name, text);
        if let Some(image) = switch {
            canvas.blit(&image, end - image.width(), r.y + (r.h - image.height()) / 2);
            return;
        }
        // a long value starts right behind the name
        let value_x = (end - f.width(&item.value)).max(x + used + m.gap);
        f.draw(canvas, value_x, base, end - value_x, &item.value, text);
    }

    /// The key of the item as far as the device has it, else OK on the selected one.
    fn icon(&self, item: &MenuItem, selected: bool) -> Option<Rc<Image>> {
        let name = match item.key {
            _ if item.kind == MenuItemKind::Back => "left".to_owned(),
            Some(Shortcut::Colour(c)) if self.profile.has_colours => colour_icon(c).to_owned(),
            Some(Shortcut::Digit(d)) if self.profile.has_digits => d.to_string(),
            _ if selected => "ok".to_owned(),
            _ => return None,
        };
        let name = if item.disabled { name + "_inactive" } else { name };
        self.skin.icons.get(&name, self.window.m.icon)
    }

    fn draw_page(&self, canvas: &mut Canvas) {
        let (b, m) = (self.window.body, &self.window.m);
        let content = Rect::new(b.x, b.y, b.w, self.content_h);
        canvas.fill(content, self.skin.theme.content[0]);
        for i in self.shown() {
            self.draw_item(canvas, i);
        }
        if self.pages.len() > 2 {
            let bar = Rect::new(b.x + self.item_width, b.y, m.scrollbar, content.h);
            draw_scrollbar(canvas, &self.skin, m, bar, self.pages.len() - 1, self.page());
        }
    }

    /// Below the items, in the round end of the window.
    fn draw_foot(&self, canvas: &mut Canvas) {
        if self.foot.is_empty() {
            return;
        }
        let (t, m, f, b) = (&self.skin.theme, &self.window.m, &self.faces.foot, self.window.body);
        let top = b.y + self.content_h + m.small_gap;
        let r = Rect::new(b.x, top, b.w, b.bottom() - top);
        let lines = t.foot_gradient.lines(t.foot[0], t.content[0], r.h);
        canvas.fill_round(r, m.radius, Corners::BOTTOM, Paint::Lines(&lines));
        // evenly spread
        let part = r.w / self.foot.len() as i32;
        for ((colour, label), left) in self.foot.iter().zip((r.x..).step_by(part.max(1) as usize)) {
            let mut x = left + m.gap;
            if let Some(icon) = self.skin.icons.get(colour_icon(*colour), m.icon) {
                canvas.blit(&icon, x, r.y + (r.h - icon.height()) / 2);
                x += icon.width() + m.small_gap;
            }
            f.draw(canvas, x, f.baseline(r.y, r.h), left + part - x, label, t.foot_text);
        }
    }

    /// The hint and the line that leads to it from the item, or nothing in their place.
    fn draw_hint(&self, canvas: &mut Canvas) {
        let Some(r) = self.hint_box else { return };
        let (t, m) = (&self.skin.theme, &self.window.m);
        let s = Scale(canvas.height() as i32);
        let line_w = s.px(LINK);
        let b = self.window.body;
        canvas.fill(Rect::new(r.x, r.y, r.w + m.shadow, r.h + m.shadow), 0);
        canvas.fill(Rect::new(r.x - line_w, b.y, line_w, r.bottom() - b.y), 0);
        let Some((index, item)) = self.selected.map(|i| (i, &self.items[i])).filter(|(_, i)| !i.hint.is_empty()) else {
            return;
        };

        canvas.fill_round(r.moved(m.shadow, m.shadow), m.radius, Corners::ALL, t.shadow[0]);
        draw_framed(canvas, r, m.radius, t.content[6], t.content_dark[0]);
        let mut x = r.x + m.gap;
        let icon = |name: &str| self.skin.icons.get(name, s.px(32));
        let own = Some(item.picture.as_str()).filter(|name| !name.is_empty()).and_then(icon);
        if let Some(i) = own.or_else(|| icon("hint_default")) {
            canvas.blit(&i, x, r.y + (r.h - i.height()) / 2);
            x += i.width() + m.gap;
        }
        let f = &self.faces.hint;
        let room = r.right() - m.gap - x;
        let mut lines = f.wrap(&item.hint, room);
        if lines.len() > 2 {
            // the rest goes into the second line, which then ends in an ellipsis
            let rest = lines.split_off(1).join(" ");
            lines.push(rest);
        }
        let mut y = r.y + (r.h - lines.len() as i32 * f.height()) / 2;
        for line in &lines {
            f.draw(canvas, x, f.baseline(y, f.height()), room, line, t.content_text);
            y += f.height();
        }

        let item = self.item_rect(index);
        let from = (item.y + item.h / 2, item.h / 2);
        draw_link(canvas, r.x, from, (r.y + r.h / 2, r.h - 2 * m.radius), t.content[6]);
    }
}

/// Items without a key get the next digit, also disabled ones, so that the numbers
/// do not move. A menu with digits of its own means them.
fn number(items: &mut [MenuItem], profile: &Profile) {
    let own = items.iter().any(|i| matches!(i.key, Some(Shortcut::Digit(_))));
    if own || !profile.has_digits {
        return;
    }
    let free = items.iter_mut().filter(|i| i.kind == MenuItemKind::Entry && i.key.is_none());
    for (item, digit) in free.zip((1..=9).chain([0])) {
        item.key = Some(Shortcut::Digit(digit));
    }
}

fn item_height(item: &MenuItem, face: &Face, m: &Metrics) -> i32 {
    if item.kind == MenuItemKind::Separator && item.name.is_empty() { m.gap } else { face.height() }
}

/// Where the pages begin, the end behind them, and the height of the highest.
fn pages(heights: &[i32], room: i32) -> (Vec<usize>, i32) {
    let (mut starts, mut highest, mut used) = (vec![0], 0, 0);
    for (i, h) in heights.iter().enumerate() {
        if used > 0 && used + h > room {
            starts.push(i);
            used = 0;
        }
        used += h;
        highest = highest.max(used);
    }
    starts.push(heights.len());
    (starts, highest)
}

/// The first of the items that fill the room from the end.
fn fill_up(heights: &[i32], room: i32) -> usize {
    let mut used = 0;
    let kept = heights.iter().rev().take_while(|h| {
        used += **h;
        used <= room
    });
    heights.len() - kept.count()
}

impl Screen for MenuScreen {
    fn on_action(&mut self, action: Action) -> Reply {
        match action {
            Action::Up => self.step(false),
            Action::Down => self.step(true),
            Action::PageUp | Action::ChannelUp => self.turn(false),
            Action::PageDown | Action::ChannelDown => self.turn(true),
            Action::Confirm => return self.selected.map_or(Reply::Handled, Reply::Chosen),
            Action::Back => return Reply::Close,
            Action::Digit(d) => return self.press(Shortcut::Digit(d)),
            Action::Command(name) => {
                let colours = [Colour::Red, Colour::Green, Colour::Yellow, Colour::Blue];
                let colour = colours.into_iter().find(|c| c.name() == name);
                return colour.map_or(Reply::Ignored, |c| self.press(Shortcut::Colour(c)));
            }
            _ => return Reply::Ignored,
        }
        Reply::Handled
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        match std::mem::replace(&mut self.stale, Stale::Items(Vec::new())) {
            Stale::All => {
                self.window.draw(canvas, &self.skin.theme);
                self.draw_page(canvas);
                self.draw_foot(canvas);
            }
            Stale::Page => self.draw_page(canvas),
            Stale::Items(items) if items.is_empty() => return,
            Stale::Items(mut items) => {
                items.sort_unstable();
                items.dedup();
                // more than one move between two drawings may have turned the page and back
                for i in items.into_iter().filter(|i| self.shown().contains(i)) {
                    self.draw_item(canvas, i);
                }
            }
        }
        self.draw_hint(canvas);
    }

    fn invalidate(&mut self) {
        self.stale = Stale::All;
    }

    fn covers(&self) -> bool {
        true
    }
}

/// None: the item has no switch, or the look has no picture of it.
fn switch(skin: &Skin, item: &MenuItem, height: i32) -> Option<Rc<Image>> {
    let (is_on, of) = (item.switch?, if item.disabled { "inactive" } else { "active" });
    skin.icons.get(&format!("btn_option_{}_{of}", if is_on { "on" } else { "off" }), height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    fn items(n: usize) -> Vec<MenuItem> {
        let mut items = vec![MenuItem::back(), MenuItem::separator()];
        items.extend((0..n).map(|i| MenuItem {
            value: if i % 3 == 0 { format!("value {i}") } else { String::new() },
            hint: if i % 2 == 0 { "What it does. ".repeat(i) } else { String::new() },
            key: (i == 1).then_some(Shortcut::Colour(Colour::Red)),
            disabled: i % 5 == 4,
            ..MenuItem::entry(format!("Item {i}"))
        }));
        items.push(MenuItem { name: "More".into(), ..MenuItem::separator() });
        items
    }

    fn menu(skin: &Rc<Skin>, profile: &str, items: Vec<MenuItem>, selected: usize) -> MenuScreen {
        let profile = Rc::new(Profile::parse(profile).unwrap());
        let foot = vec![(Colour::Green, "Does something".into())];
        let data = MenuData { title: "Menu".into(), icon: "games".into(), items, selected, foot };
        MenuScreen::new(skin.clone(), profile, (1280, 720), data)
    }

    #[test]
    fn changes_equal_a_full_drawing() {
        for skin in skins() {
            for n in [3, 60] {
                let mut m = menu(&skin, Profile::INFRARED, items(n), 0);
                let mut stage = Stage::new();
                stage.draw(&mut m);
                use Action::*;
                for a in [Down, Down, Down, Up, PageDown, PageDown, Up, PageUp, Digit(2), Up, Up, Up, Up, Up] {
                    m.on_action(a);
                    stage.draw(&mut m);
                    stage.assert_fresh(&mut m);
                }
                // several moves before the next drawing
                for a in [PageDown, PageUp, Down, Down] {
                    m.on_action(a);
                }
                stage.draw(&mut m);
                stage.assert_fresh(&mut m);
            }
        }
    }

    #[test]
    fn new_values_are_drawn_where_the_old_ones_were() {
        let Some(skin) = skins().next() else { return };
        let mut m = menu(&skin, Profile::INFRARED, items(4), 2);
        let mut stage = Stage::new();
        stage.draw(&mut m);
        let mut changed = items(4);
        changed[2].value = "x".into();
        changed[3].disabled = true;
        m.update(changed);
        stage.draw(&mut m);
        stage.assert_fresh(&mut m);
        assert_eq!(m.selected(), Some(2));
    }

    #[test]
    fn a_move_spares_the_head() {
        let Some(skin) = skins().next() else { return };
        let mut m = menu(&skin, Profile::INFRARED, items(4), 0);
        let mut stage = Stage::new();
        assert!(stage.draw(&mut m).is_some());
        assert_eq!(stage.draw(&mut m), None);
        m.on_action(Action::Down);
        assert_eq!(stage.draw(&mut m).unwrap().y, m.window.body.y);
    }

    #[test]
    fn moving_skips_what_cannot_be_chosen() {
        let Some(skin) = skins().next() else { return };
        let mut m = menu(&skin, Profile::INFRARED, items(6), 0);
        assert_eq!(m.selected(), Some(0));
        let mut seen = Vec::new();
        for _ in 0..7 {
            m.on_action(Action::Down);
            seen.extend(m.selected());
        }
        assert_eq!(seen, [2, 3, 4, 5, 7, 0, 2]);
        m.on_action(Action::Up);
        m.on_action(Action::Up);
        assert_eq!(m.selected(), Some(7));
        // the first choice, or what comes next
        assert_eq!(menu(&skin, "", items(6), 1).selected(), Some(2));
        assert_eq!(menu(&skin, "", items(6), 8).selected(), Some(7));
        assert_eq!(menu(&skin, "", items(6), 99).selected(), Some(7));
    }

    #[test]
    fn pages_turn_to_their_ends() {
        let Some(skin) = skins().next() else { return };
        let mut m = menu(&skin, "", items(60), 0);
        assert!(m.pages.len() > 3, "{:?}", m.pages);
        m.on_action(Action::PageUp);
        assert_eq!(m.selected(), Some(0));
        m.on_action(Action::PageDown);
        assert_eq!(m.page(), 1);
        m.on_action(Action::PageUp);
        assert_eq!(m.page(), 0);
        for _ in 0..9 {
            m.on_action(Action::PageDown);
        }
        assert_eq!(m.selected(), Some(60));
        // the last page is as full as the others
        let mut m = menu(&skin, "", items(45), 46);
        let used: i32 = m.shown().map(|i| item_height(&m.items[i], &m.faces.item, &m.window.m)).sum();
        assert!(m.shown().start < m.on_page().start && used <= m.content_h, "{:?}", m.shown());
        let before = m.on_page().start - 1;
        assert!(m.shown().contains(&before));
        m.on_action(Action::PageUp);
        assert_eq!(m.selected(), Some(before));
    }

    #[test]
    fn replies_and_shortcuts() {
        let Some(skin) = skins().next() else { return };
        let mut m = menu(&skin, Profile::INFRARED, items(6), 0);
        let red = Action::Command("red".into());
        assert_eq!(m.on_action(red.clone()), Reply::Chosen(3));
        assert_eq!(m.selected(), Some(3));
        // the red one has no number, the disabled one keeps its
        assert_eq!(m.on_action(Action::Digit(2)), Reply::Chosen(4));
        assert_eq!(m.on_action(Action::Digit(4)), Reply::Handled);
        assert_eq!(m.on_action(Action::Digit(5)), Reply::Chosen(7));
        assert_eq!(m.on_action(Action::Digit(9)), Reply::Ignored);
        assert_eq!(m.on_action(Action::Command("blue".into())), Reply::Ignored);
        assert_eq!(m.on_action(Action::Confirm), Reply::Chosen(7));
        assert_eq!(m.on_action(Action::Back), Reply::Close);
        assert_eq!(m.on_action(Action::VolumeUp), Reply::Ignored);

        let mut own = items(6);
        own[4].key = Some(Shortcut::Digit(7));
        let mut m = menu(&skin, Profile::INFRARED, own, 0);
        assert_eq!(m.on_action(Action::Digit(1)), Reply::Ignored);
        assert_eq!(m.on_action(Action::Digit(7)), Reply::Chosen(4));
    }

    #[test]
    fn icons_follow_the_device() {
        let Some(skin) = skins().next() else { return };
        let has = |profile: &str, i: usize, selected| {
            let m = menu(&skin, profile, items(6), 0);
            m.icon(&m.items[i], selected).is_some()
        };
        assert!(has(Profile::INFRARED, 3, false) && has(Profile::INFRARED, 2, false));
        assert!(!has(Profile::DPAD, 3, false) && !has(Profile::DPAD, 2, false));
        assert!(has(Profile::DPAD, 2, true));
    }

    #[test]
    fn nothing_to_choose() {
        let Some(skin) = skins().next() else { return };
        for items in [vec![], vec![MenuItem::separator()], vec![MenuItem { disabled: true, ..MenuItem::entry("a") }]] {
            let mut m = menu(&skin, Profile::DPAD, items, 0);
            Stage::new().draw(&mut m);
            for a in [Action::Up, Action::Down, Action::PageUp, Action::PageDown, Action::Confirm] {
                assert_eq!(m.on_action(a), Reply::Handled);
            }
            assert_eq!(m.on_action(Action::Back), Reply::Close);
        }
    }

    #[test]
    fn other_sizes() {
        let Some(skin) = skins().next() else { return };
        for (w, h) in [(1920, 1080), (720, 576), (100, 50), (1, 1)] {
            let profile = Rc::new(Profile::default());
            let mut m = MenuScreen::new(
                skin.clone(),
                profile,
                (w, h),
                MenuData { title: "Title".into(), items: items(30), selected: 2, ..MenuData::default() },
            );
            let mut px = vec![0; (w * h) as usize];
            m.draw(&mut Canvas::new(&mut px, w as usize, h as usize, w as usize));
        }
    }
}
