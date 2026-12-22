//! What a viewer does with the pages. Everything can be reached with the arrows, OK, back and the menu; digits and
//! coloured keys are only faster.

use super::render::{Rect, Split};
use super::screen::{self, Cell, Glyph, NOTICE, Options, Screen, TRANSPARENT};
use super::store::{COLUMNS, Received, Store};
use super::{Charset, Favourites, PageId, PageNumber, Settings};
use std::collections::VecDeque;

const HISTORY_MAX: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// With a page number on the page chosen these go from one to the next; otherwise up and down change the page,
    /// left and right the subpage.
    Up,
    Down,
    Left,
    Right,
    /// Chooses the first page number on the page, then opens it.
    Ok,
    /// Ends a choice or the entry of digits; otherwise it leaves the teletext.
    Back,
    /// 100 to 899. In the first place 0 is the page before and 9 the next favourite.
    Digit(u8),
    /// Red, green, yellow, blue: 0 to 3.
    Color(u8),
    Open(PageNumber),
    NextPage,
    PreviousPage,
    NextSubpage,
    PreviousSubpage,
    /// Subpages do not change by themselves any more, or do again.
    Hold,
    PageBefore,
    NextFavourite,
    /// Puts the page on the list or takes it off.
    Favourite,
    /// All, the upper half, the lower half.
    Zoom,
    /// Beside the picture of the TV: with an overview, or half and half.
    Split,
    /// Over the picture of the TV, then only that until something new comes, then normal again.
    Transparency,
    /// The text key: over the picture, and with the next press away.
    Text,
    Reveal,
    Search(String),
    SearchOn,
    Brightness(i8),
    Transparent(i8),
    /// The next letters; the first of them goes by the channel.
    Charset,
    Wide,
    Swap,
    Level,
    FirstColumn,
    Links,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Outcome {
    Nothing,
    Draw,
    /// Nothing was found; to be said to the viewer.
    NotFound,
    Leave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Zoom {
    #[default]
    Whole,
    Upper,
    Lower,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Look {
    #[default]
    Normal,
    /// The ground lets the picture through.
    Transparent,
    /// Only the picture.
    Hidden,
}

/// An entry of the context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub action: Action,
    /// The key of its text.
    pub label: &'static str,
    /// What is behind it or how it is set now.
    pub value: Value,
    pub enabled: bool,
    pub shortcut: Option<Shortcut>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    None,
    Text(String),
    /// The key of a text.
    Key(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Red, green, yellow, blue.
    Color(u8),
    Digit(u8),
}

/// A field of the last line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub page: PageNumber,
    /// The number if the page has no name.
    pub title: String,
}

/// A line of the overview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverviewLine {
    pub page: PageNumber,
    pub title: String,
    pub indent: u8,
    /// In the palette of the screen.
    pub color: u8,
    /// The coloured key that goes there.
    pub key: Option<u8>,
}

/// All that is to be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub screen: Screen,
    /// In place of line 25.
    pub links: Option<[Option<Link>; 4]>,
    pub overview: Vec<OverviewLine>,
    pub split: Split,
    pub zoom: Zoom,
    pub look: Look,
    pub wide: bool,
    pub hide_first: bool,
    pub brightness: u8,
    pub transparency: u8,
}

impl Frame {
    /// Subtitles, over the whole picture.
    pub fn subtitles(screen: Screen, settings: &Settings) -> Self {
        Self::new(screen, settings)
    }

    fn new(screen: Screen, settings: &Settings) -> Self {
        Self {
            screen,
            links: None,
            overview: Vec::new(),
            split: Split::None,
            zoom: Zoom::Whole,
            look: Look::Normal,
            wide: settings.wide,
            hide_first: settings.hide_first,
            brightness: settings.brightness,
            transparency: settings.transparency,
        }
    }
}

/// An open teletext.
#[derive(Debug)]
pub struct View {
    pub settings: Settings,
    pub favourites: Favourites,
    /// By the channel.
    language: Option<Charset>,
    page: PageNumber,
    /// None until one is there.
    sub: Option<u8>,
    hold: bool,
    history: VecDeque<PageNumber>,
    digits: Vec<u8>,
    /// Among the numbers on the page.
    chosen: Option<usize>,
    zoom: Zoom,
    look: Look,
    reveal: bool,
    /// The sender announced something while nothing was shown.
    news: bool,
    search: String,
    /// Stays while the next page is awaited.
    screen: Screen,
    showing: Option<PageId>,
}

impl View {
    /// `language` is the one of the teletext in the PMT.
    pub fn new(settings: Settings, favourites: Favourites, language: &str, page: PageNumber, store: &Store) -> Self {
        let mut view = Self {
            settings,
            favourites,
            language: Charset::of_language(language),
            page,
            sub: None,
            hold: false,
            history: VecDeque::new(),
            digits: Vec::new(),
            chosen: None,
            zoom: Zoom::Whole,
            look: Look::Normal,
            reveal: false,
            news: false,
            search: String::new(),
            screen: Screen::empty(),
            showing: None,
        };
        view.refresh(store);
        view
    }

    pub fn page(&self) -> PageNumber {
        self.page
    }

    pub fn look(&self) -> Look {
        self.look
    }

    /// The text of the page, to be spoken; None while it is awaited.
    pub fn text(&self) -> Option<String> {
        self.is_there().then(|| self.screen.text())
    }

    fn is_there(&self) -> bool {
        self.showing.is_some_and(|id| id.page == self.page)
    }

    fn charset(&self) -> Option<Charset> {
        let configured = Some(self.settings.charset);
        match self.language {
            Some(language) if self.settings.auto_charset => Some(language),
            // nothing is known: then the header of the page says a little
            _ if self.settings.auto_charset => configured.filter(|charset| *charset != Charset::Latin),
            _ => configured,
        }
    }

    fn refresh(&mut self, store: &Store) {
        if self.sub.is_none_or(|sub| store.page(PageId { page: self.page, sub }).is_none()) {
            self.sub = store.latest(self.page).map(|id| id.sub);
        }
        let Some(sub) = self.sub else { return };
        let id = PageId { page: self.page, sub };
        let options = Options { charset: self.charset(), level_2_5: self.settings.level_2_5, reveal: self.reveal };
        if let Some(screen) = screen::decode(store, id, &options) {
            self.screen = screen;
            self.showing = Some(id);
            let count = self.screen.numbers().len();
            self.chosen = self.chosen.filter(|chosen| *chosen < count);
        }
    }

    /// What came in with `Store::push`; whether something is to be drawn. The clock runs with every header.
    pub fn received(&mut self, store: &Store, received: &[Received]) -> bool {
        let mut news = false;
        for received in received.iter().filter(|received| received.id.page == self.page) {
            news |= received.announced;
            if !self.hold || self.sub.is_none() {
                self.sub = Some(received.id.sub);
            }
        }
        if received.iter().any(|received| received.id.page == self.page) {
            self.refresh(store);
        }
        if self.look == Look::Hidden {
            return news && !std::mem::replace(&mut self.news, true);
        }
        true
    }

    fn open(&mut self, store: &Store, page: PageNumber) -> Outcome {
        if page != self.page {
            if self.history.len() == HISTORY_MAX {
                self.history.pop_front();
            }
            self.history.push_back(self.page);
        }
        self.go(store, page, None)
    }

    fn go(&mut self, store: &Store, page: PageNumber, sub: Option<u8>) -> Outcome {
        (self.page, self.sub, self.hold) = (page, sub, sub.is_some());
        (self.reveal, self.chosen) = (false, None);
        self.digits.clear();
        if self.zoom == Zoom::Lower {
            self.zoom = Zoom::Upper;
        }
        self.refresh(store);
        Outcome::Draw
    }

    pub fn act(&mut self, store: &Store, action: Action) -> Outcome {
        if self.look == Look::Hidden {
            self.news = false;
            self.look = Look::Normal;
            // the first press only brings the page back
            if matches!(action, Action::Transparency | Action::Text | Action::Back | Action::Ok) {
                return Outcome::Draw;
            }
        }
        if !matches!(action, Action::Digit(_)) && !std::mem::take(&mut self.digits).is_empty() && action == Action::Back
        {
            return Outcome::Draw;
        }
        if let Some(chosen) = self.chosen.take() {
            let numbers = self.screen.numbers();
            let step = |found: Option<usize>, other: usize| Some(found.unwrap_or(other));
            let (line, last) = (numbers[chosen].0, numbers.len() - 1);
            self.chosen = match action {
                Action::Right => step(Some(chosen + 1).filter(|next| *next <= last), 0),
                Action::Left => step(chosen.checked_sub(1), last),
                Action::Down => step(numbers.iter().position(|number| number.0 > line), 0),
                Action::Up => step(numbers.iter().rposition(|number| number.0 < line), last),
                Action::Ok => return self.open(store, numbers[chosen].2),
                Action::Back => return Outcome::Draw,
                _ => None,
            };
            if let Some(chosen) = self.chosen {
                self.follow(numbers[chosen].0);
                return Outcome::Draw;
            }
        }
        self.act_normally(store, action)
    }

    /// The half of the page that is shown has to be the one with the chosen number.
    fn follow(&mut self, line: usize) {
        if self.zoom != Zoom::Whole {
            self.zoom = if line < 12 { Zoom::Upper } else { Zoom::Lower };
        }
    }

    fn act_normally(&mut self, store: &Store, action: Action) -> Outcome {
        let level = |now: u8, by: i8| now.saturating_add_signed(by).clamp(1, 24);
        match action {
            Action::Up if self.settings.swap => return self.neighbor(store, false),
            Action::Up | Action::NextPage => return self.neighbor(store, true),
            Action::Down if self.settings.swap => return self.neighbor(store, true),
            Action::Down | Action::PreviousPage => return self.neighbor(store, false),
            Action::Right | Action::NextSubpage => return self.subpage(store, true),
            Action::Left | Action::PreviousSubpage => return self.subpage(store, false),
            Action::Ok => {
                let numbers = if self.is_there() { self.screen.numbers() } else { Vec::new() };
                let Some(first) = numbers.first() else { return Outcome::NotFound };
                self.chosen = Some(0);
                self.follow(first.0);
            }
            Action::Back => return Outcome::Leave,
            Action::Digit(0) if self.digits.is_empty() => return self.before(store),
            Action::Digit(9) if self.digits.is_empty() => return self.open(store, self.favourites.after(self.page)),
            Action::Digit(digit) => {
                self.digits.push(digit.min(9));
                if let Ok(digits) = <[u8; 3]>::try_from(&self.digits[..]) {
                    return PageNumber::from_digits(digits).map_or(Outcome::Draw, |page| self.open(store, page));
                }
            }
            Action::Color(key) => {
                let link = self.links(store).into_iter().nth(key.into()).flatten();
                return link.map_or(Outcome::Nothing, |link| self.open(store, link.page));
            }
            Action::Open(page) if page.is_decimal() => return self.open(store, page),
            Action::Open(_) => return Outcome::NotFound,
            Action::Hold => {
                self.hold = !self.hold;
                if !self.hold {
                    self.sub = None;
                    self.refresh(store);
                }
            }
            Action::PageBefore => return self.before(store),
            Action::NextFavourite => return self.open(store, self.favourites.after(self.page)),
            Action::Favourite => {
                self.favourites.toggle(self.page);
                return Outcome::Nothing;
            }
            Action::Zoom => {
                self.zoom = match self.zoom {
                    Zoom::Whole => Zoom::Upper,
                    Zoom::Upper => Zoom::Lower,
                    Zoom::Lower => Zoom::Whole,
                }
            }
            Action::Split => {
                self.look = Look::Normal;
                self.settings.split = match self.settings.split {
                    Split::None => Split::Overview,
                    Split::Overview => Split::Half,
                    Split::Half => Split::None,
                };
            }
            Action::Transparency => {
                self.look = match self.look {
                    Look::Normal => Look::Transparent,
                    Look::Transparent => Look::Hidden,
                    Look::Hidden => Look::Normal,
                };
            }
            Action::Text if self.look == Look::Transparent => return Outcome::Leave,
            Action::Text => self.look = Look::Transparent,
            Action::Reveal => {
                self.reveal = !self.reveal;
                self.refresh(store);
            }
            Action::Search(text) => {
                self.search = text.to_lowercase();
                return self.search(store);
            }
            Action::SearchOn => return self.search(store),
            Action::Brightness(by) => self.settings.brightness = level(self.settings.brightness, by),
            Action::Transparent(by) => self.settings.transparency = level(self.settings.transparency, by),
            Action::Charset => {
                // by the channel, then one after the other
                let all = Charset::ALL;
                let next = if self.settings.auto_charset { 0 } else { self.settings.charset as usize + 1 };
                self.settings.auto_charset = next == all.len();
                self.settings.charset = all[next % all.len()];
                self.refresh(store);
            }
            Action::Wide => self.settings.wide = !self.settings.wide,
            Action::Swap => {
                self.settings.swap = !self.settings.swap;
                return Outcome::Nothing;
            }
            Action::Level => {
                self.settings.level_2_5 = !self.settings.level_2_5;
                self.refresh(store);
            }
            Action::FirstColumn => self.settings.hide_first = !self.settings.hide_first,
            Action::Links => self.settings.links = !self.settings.links,
        }
        Outcome::Draw
    }

    fn neighbor(&mut self, store: &Store, forward: bool) -> Outcome {
        match store.neighbor(self.page, forward) {
            page if page == self.page => Outcome::NotFound,
            page => self.open(store, page),
        }
    }

    fn before(&mut self, store: &Store) -> Outcome {
        // like the channel key 0: there and back again
        match self.history.pop_back() {
            Some(page) => {
                self.history.push_back(self.page);
                self.go(store, page, None)
            }
            None => Outcome::Nothing,
        }
    }

    fn subpage(&mut self, store: &Store, forward: bool) -> Outcome {
        let Some(now) = self.sub else { return Outcome::NotFound };
        let next = if forward {
            store.subpages(self.page).find(|sub| *sub > now).or(store.subpages(self.page).next())
        } else {
            store.subpages(self.page).rfind(|sub| *sub < now).or(store.subpages(self.page).next_back())
        };
        match next.filter(|next| *next != now) {
            Some(sub) => self.go(store, self.page, Some(sub)),
            None => Outcome::NotFound,
        }
    }

    fn search(&mut self, store: &Store) -> Outcome {
        if self.search.trim().is_empty() {
            return Outcome::NotFound;
        }
        let options = Options { charset: self.charset(), level_2_5: self.settings.level_2_5, reveal: false };
        let wanted = self.search.split_whitespace().collect::<Vec<_>>().join(" ");
        // over the ends of lines as well; the header is on every page
        let fits = |id: &PageId| {
            screen::decode(store, *id, &options).is_some_and(|mut screen| {
                screen.cells[..COLUMNS].fill(Cell::new(Glyph::Blank, 0, 0));
                screen.text().replace('\n', " ").to_lowercase().contains(&wanted)
            })
        };
        let here = PageId { page: self.page, sub: self.sub.unwrap_or(0) };
        let Some(found) = store.all_after(here).find(fits) else { return Outcome::NotFound };
        if found == here && self.showing == Some(here) {
            return Outcome::NotFound;
        }
        let _ = self.open(store, found.page);
        self.go(store, found.page, Some(found.sub))
    }

    /// Behind the coloured keys: what the page says, otherwise by TOP the block before, the next group, the one after
    /// that and the next block.
    pub fn links(&self, store: &Store) -> [Option<Link>; 4] {
        let sent =
            store.latest(self.page).and_then(|id| store.page(self.showing.filter(|_| self.is_there()).unwrap_or(id)));
        if let Some(page) = sent.filter(|page| self.settings.links && page.links.iter().any(Option::is_some)) {
            let titles = page.row(24).map(|row| titles(row, self.screen.charset)).unwrap_or_default();
            let mut titles = titles.into_iter();
            return page.links.map(|link| {
                let title = titles.next().unwrap_or_default();
                link.map(|page| Link { page, title: if title.is_empty() { page.to_string() } else { title } })
            });
        }
        let top = &store.top;
        let before = top.next(self.page, false, false);
        let group = top.next(self.page, true, true);
        let second = top.next(group, true, true);
        let block = top.next(second, true, false);
        [before, group, second, block].map(|page| {
            let title = top.title(page, self.screen.charset);
            let title = match title.is_empty() {
                true if page < self.page => format!("{page}<"),
                true => format!(">{page}"),
                false => title,
            };
            Some(Link { page, title })
        })
    }

    /// The pages around the current one by TOP, as many as fit; empty without TOP.
    pub fn overview(&self, store: &Store, lines: usize) -> Vec<OverviewLine> {
        let top = &store.top;
        if !top.is_known() || lines == 0 {
            return Vec::new();
        }
        let keys = self.links(store).map(|link| link.map(|link| link.page));
        let line = |page: PageNumber| {
            let (indent, color) = match top.level(page) {
                2 | 3 => (0, 2),
                4 | 5 => (0, 3),
                6 | 7 => (1, 6),
                _ => (2, 7),
            };
            OverviewLine {
                page,
                title: top.title(page, self.screen.charset),
                indent,
                color: if page == self.page { 5 } else { color },
                key: keys.iter().position(|key| *key == Some(page)).map(|key| key as u8),
            }
        };
        let mut overview: Vec<_> = keys[0].into_iter().map(line).collect();
        let mut page = self.page.previous();
        while overview.len() < lines {
            // the targets of the keys have their place in the last lines at the latest
            let left = lines - overview.len();
            let missing = (1..4).filter_map(|key| keys[key]);
            let missing: Vec<_> = missing.filter(|key| overview.iter().skip(1).all(|line| line.page != *key)).collect();
            if left <= missing.len() {
                overview.extend(missing.into_iter().take(left).map(line));
                break;
            }
            let after = std::iter::successors(Some(page.next()), |page| Some(page.next())).take(PageNumber::COUNT);
            let fits = |page: &PageNumber| {
                *page == self.page
                    || keys[1..].contains(&Some(*page))
                    || top.is_block(*page)
                    || top.is_group(*page)
                    || !top.title(*page, self.screen.charset).is_empty()
            };
            page = after.into_iter().find(fits).unwrap_or(self.page);
            if overview.iter().skip(1).any(|line| line.page == page) {
                break;
            }
            overview.push(line(page));
        }
        overview
    }

    /// `area` is that of `Renderer::draw`.
    pub fn frame(&self, store: &Store, area: Rect) -> Frame {
        if self.look == Look::Hidden {
            let mut screen = Screen::transparent();
            if self.news {
                let number = self.page.to_string();
                screen.cells[1..4].fill(Cell::new(Glyph::Blank, 7, 0));
                screen.write(1, number.as_bytes());
            }
            return Frame { look: self.look, ..Frame::new(screen, &self.settings) };
        }
        let mut frame = Frame::new(self.screen.clone(), &self.settings);
        let screen = &mut frame.screen;
        frame.look = self.look;
        frame.zoom = self.zoom;
        if !self.is_there() {
            self.awaited(store, screen);
        } else if !screen.boxed {
            screen.write(32, &store.clock());
        }
        if let Some(&(line, column, _)) =
            self.chosen.and_then(|chosen| self.screen.numbers().get(chosen).cloned()).as_ref()
        {
            for cell in &mut screen.cells[line * COLUMNS + column..][..3] {
                std::mem::swap(&mut cell.fg, &mut cell.bg);
                cell.flash = None;
            }
        }
        if !self.digits.is_empty() {
            let mut codes = [b'-'; 3];
            codes.iter_mut().zip(&self.digits).for_each(|(code, digit)| *code = b'0' + digit);
            screen.cells[..8].fill(Cell::new(Glyph::Blank, 7, 0));
            screen.write(1, &codes);
        }
        if screen.boxed {
            // news flashes and subtitles lie over the picture
            return frame;
        }
        if self.look == Look::Normal {
            frame.split = self.settings.split;
        }
        let sent = self.settings.links && self.screen_has_links(store);
        frame.links = (!sent).then(|| self.links(store));
        if let Some(menu) = super::render::layout(area, &frame).menu {
            let lines = menu.h / (area.h / screen::LINES as i32).max(1);
            frame.overview = self.overview(store, lines.max(0) as usize);
        }
        frame
    }

    /// Line 25 comes with the page.
    fn screen_has_links(&self, store: &Store) -> bool {
        let page = self.showing.filter(|_| self.is_there()).and_then(|id| store.page(id));
        page.is_some_and(|page| page.links.iter().any(Option::is_some) && page.row(24).is_some())
    }

    /// The header of a page that is not there: the number that is wanted, and the pages that come by.
    fn awaited(&self, store: &Store, screen: &mut Screen) {
        screen.boxed = false;
        if screen.border == TRANSPARENT {
            *screen = Screen::empty();
        }
        screen.cells[..COLUMNS].fill(Cell::new(Glyph::Blank, 3, NOTICE));
        // it may come nevertheless
        if store.top.is_known() && store.top.level(self.page) == 0 {
            screen.cells[..8].fill(Cell::new(Glyph::Blank, 7, 1));
        }
        screen.write(0, &screen::number(PageId { page: self.page, sub: 0 }));
        if let Some((_, page)) = store.last_header().filter(|(id, _)| id.page.is_decimal()) {
            screen.write(8, &page.title);
        }
        screen.write(32, &store.clock());
    }

    /// The context menu, in the order in which it is to be shown.
    pub fn menu(&self, store: &Store) -> Vec<MenuEntry> {
        let switch = |on| Value::Key(if on { "options.on" } else { "options.off" });
        let entry = |action, label, value: Value, enabled| MenuEntry { action, label, value, enabled, shortcut: None };
        let toggle = |action, label, on: bool| entry(action, label, switch(on), true);
        let there = self.is_there();
        let mut menu = Vec::new();
        for (key, link) in self.links(store).into_iter().enumerate() {
            let Some(Link { page, title }) = link else { continue };
            let title = title.trim_matches(['<', '>']);
            let value = if title == page.to_string() { title.into() } else { format!("{page} {title}") };
            let shortcut = Some(Shortcut::Color(key as u8));
            menu.push(MenuEntry { shortcut, ..entry(Action::Open(page), "teletext.open", Value::Text(value), true) });
        }
        menu.push(entry(Action::Ok, "teletext.choose", Value::None, there && !self.screen.numbers().is_empty()));
        let before = self.history.back().map(PageNumber::to_string);
        menu.push(MenuEntry {
            shortcut: Some(Shortcut::Digit(0)),
            ..entry(
                Action::PageBefore,
                "teletext.before",
                before.clone().map_or(Value::None, Value::Text),
                before.is_some(),
            )
        });
        let subpages: Vec<_> = store.subpages(self.page).collect();
        let several = subpages.len() > 1;
        let count = |sub: Option<u8>| {
            let at = subpages.iter().position(|known| Some(*known) == sub);
            at.filter(|_| several)
                .map(|at| Value::Text(format!("{}/{}", at + 1, subpages.len())))
                .unwrap_or(Value::None)
        };
        menu.push(entry(Action::NextSubpage, "teletext.next_subpage", count(self.sub), several));
        menu.push(entry(Action::PreviousSubpage, "teletext.previous_subpage", Value::None, several));
        menu.push(toggle(Action::Hold, "teletext.hold", self.hold));
        menu.push(entry(Action::Reveal, "teletext.reveal", switch(self.reveal), there));
        let zoom = match self.zoom {
            Zoom::Whole => "teletext.zoom_whole",
            Zoom::Upper => "teletext.zoom_upper",
            Zoom::Lower => "teletext.zoom_lower",
        };
        menu.push(entry(Action::Zoom, "teletext.zoom", Value::Key(zoom), true));
        let split = match self.settings.split {
            Split::None => "teletext.split_none",
            Split::Overview => "teletext.split_overview",
            Split::Half => "teletext.split_half",
        };
        menu.push(entry(Action::Split, "teletext.split", Value::Key(split), true));
        menu.push(toggle(Action::Transparency, "teletext.transparent", self.look == Look::Transparent));
        menu.push(entry(
            Action::SearchOn,
            "teletext.search_on",
            Value::Text(self.search.clone()),
            !self.search.is_empty(),
        ));
        for &page in self.favourites.pages().iter().filter(|page| page.is_decimal()) {
            menu.push(entry(
                Action::Open(page),
                "teletext.favourite",
                Value::Text(page.to_string()),
                page != self.page,
            ));
        }
        let known = self.favourites.pages().contains(&self.page);
        let (label, enabled) = match known {
            true => ("teletext.favourite_remove", self.favourites.pages().len() > 1),
            false => ("teletext.favourite_add", self.favourites.has_room()),
        };
        menu.push(entry(Action::Favourite, label, Value::Text(self.page.to_string()), enabled));
        let (brightness, transparency) = (self.settings.brightness, self.settings.transparency);
        menu.push(entry(
            Action::Brightness(1),
            "teletext.brighter",
            Value::Text(brightness.to_string()),
            brightness < 24,
        ));
        menu.push(entry(
            Action::Brightness(-1),
            "teletext.darker",
            Value::Text(brightness.to_string()),
            brightness > 1,
        ));
        menu.push(entry(
            Action::Transparent(1),
            "teletext.more_transparent",
            Value::Text(transparency.to_string()),
            transparency < 24,
        ));
        menu.push(entry(
            Action::Transparent(-1),
            "teletext.less_transparent",
            Value::Text(transparency.to_string()),
            transparency > 1,
        ));
        let charset = match self.settings.auto_charset {
            true => Value::Key("teletext.characters_auto"),
            false => Value::Text(self.settings.charset.name().to_owned()),
        };
        menu.push(entry(Action::Charset, "teletext.characters", charset, true));
        menu.push(toggle(Action::Wide, "teletext.wide", self.settings.wide));
        menu.push(toggle(Action::Level, "teletext.level", self.settings.level_2_5));
        menu.push(toggle(Action::Links, "teletext.links", self.settings.links));
        menu.push(toggle(Action::FirstColumn, "teletext.first_column", self.settings.hide_first));
        menu.push(toggle(Action::Swap, "teletext.swap", self.settings.swap));
        menu
    }
}

/// The four names in line 25, told apart by their colours: red, green, yellow, and blue or cyan.
fn titles(row: &[u8; COLUMNS], charset: Charset) -> [String; 4] {
    let mut titles = [const { String::new() }; 4];
    let mut key = None;
    for &code in row {
        match code {
            1..=3 => key = Some(usize::from(code) - 1),
            4 | 6 => key = Some(3),
            0..=7 => key = None,
            _ => {
                if let Some(key) = key {
                    titles[key].push(charset.letter(code));
                }
            }
        }
    }
    titles.map(|title| title.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, w: 1280, h: 720 };

    fn page(number: u16) -> PageNumber {
        PageNumber::new(number).unwrap()
    }

    fn view(store: &Store, number: u16) -> View {
        View::new(Settings::default(), Favourites::default(), "deu", page(number), store)
    }

    fn some() -> Store {
        let pages = [
            Sent::new(0x100, 0).text(1, b"200 text 300").text(3, b"  400").text(20, b"555"),
            Sent::new(0x200, 1).text(1, b"first").text(2, b"half of a"),
            Sent::new(0x200, 2).text(1, b"second").text(2, b"  long line"),
            Sent::new(0x200, 3).text(1, b"third"),
            Sent::new(0x300, 0).text(1, b"\x18hidden"),
        ];
        store(&pages)
    }

    /// The lines of the picture without the colours.
    fn text(view: &View, store: &Store) -> Vec<String> {
        view.frame(store, AREA).screen.text().lines().map(Into::into).collect()
    }

    fn all(view: &mut View, store: &Store, actions: &[Action]) -> u16 {
        for action in actions {
            assert_ne!(view.act(store, action.clone()), Outcome::Leave, "{action:?}");
        }
        view.page().number()
    }

    #[test]
    fn arrows() {
        let store = some();
        let mut view = view(&store, 0x100);
        assert_eq!(all(&mut view, &store, &[Action::Up]), 0x200);
        assert_eq!(view.sub, Some(3));
        let _ = view.act(&store, Action::Right);
        assert_eq!((view.sub, view.hold), (Some(1), true));
        let _ = view.act(&store, Action::Left);
        assert_eq!(view.sub, Some(3));
        assert_eq!(all(&mut view, &store, &[Action::Down, Action::Down]), 0x300);
        assert_eq!(view.act(&store, Action::Left), Outcome::NotFound);
        view.settings.swap = true;
        assert_eq!(all(&mut view, &store, &[Action::Up]), 0x200);
        assert_eq!(view.act(&store, Action::Back), Outcome::Leave);
    }

    #[test]
    fn numbers_on_the_page() {
        let store = some();
        let mut view = view(&store, 0x100);
        let chosen = |view: &View| {
            let screen = view.frame(&store, AREA).screen;
            let at = screen.cells.iter().skip(40).position(|cell| cell.bg == 7).unwrap() + 40;
            (at / 40, at % 40)
        };
        let mut steps = Vec::new();
        for action in [Action::Ok, Action::Right, Action::Down, Action::Up, Action::Left, Action::Left, Action::Down] {
            let _ = view.act(&store, action);
            steps.push(chosen(&view));
        }
        assert_eq!(steps, [(1, 0), (1, 9), (3, 2), (1, 9), (1, 0), (20, 0), (1, 0)]);
        // back ends the choice only
        assert_eq!((view.act(&store, Action::Back), view.chosen), (Outcome::Draw, None));
        assert_eq!(all(&mut view, &store, &[Action::Ok, Action::Right, Action::Ok]), 0x300);
        // the half that is shown goes along
        let _ = view.act(&store, Action::Open(page(0x100)));
        all(&mut view, &store, &[Action::Zoom, Action::Ok, Action::Left]);
        assert_eq!(view.zoom, Zoom::Lower);
    }

    #[test]
    fn digits() {
        let store = some();
        let mut view = view(&store, 0x100);
        assert_eq!(all(&mut view, &store, &[Action::Digit(3), Action::Digit(0)]), 0x100);
        assert!(text(&view, &store)[0].starts_with("30-"));
        assert_eq!(view.act(&store, Action::Back), Outcome::Draw);
        assert_eq!(all(&mut view, &store, &[Action::Digit(3), Action::Digit(0), Action::Digit(0)]), 0x300);
        // there and back again
        assert_eq!(all(&mut view, &store, &[Action::Digit(0)]), 0x100);
        assert_eq!(all(&mut view, &store, &[Action::Digit(0)]), 0x300);
        // the favourites 100 and 303
        assert_eq!(all(&mut view, &store, &[Action::Digit(9)]), 0x100);
        assert_eq!(all(&mut view, &store, &[Action::Digit(9)]), 0x303);
        // every other action ends the entry
        assert_eq!(
            all(
                &mut view,
                &store,
                &[Action::Digit(2), Action::Reveal, Action::Digit(1), Action::Digit(9), Action::Digit(9)]
            ),
            0x199
        );
    }

    #[test]
    fn a_page_that_is_awaited() {
        let mut store = some();
        let mut view = view(&store, 0x400);
        assert_eq!(view.text(), None);
        let screen = view.frame(&store, AREA).screen;
        assert_eq!((screen.cell(0, 1).bg, screen.text()), (NOTICE, "400 12:34:56\n".into()));
        let received = send(&mut store, &[Sent::new(0x400, 0).text(1, b"there")]);
        assert!(view.received(&store, &received));
        assert_eq!(text(&view, &store), ["400 12:34:56", "there"]);
        // TOP knows that there is none
        send(&mut store, &super::super::store::tests::top());
        assert_eq!(all(&mut view, &store, &[Action::Open(page(0x401))]), 0x401);
        assert_eq!(view.frame(&store, AREA).screen.cell(0, 1).bg, 1);
        // the last page stays until the new one is there
        assert_eq!(text(&view, &store)[1], "there");
    }

    #[test]
    fn subpages_change_unless_held() {
        let mut store = some();
        let mut view = view(&store, 0x200);
        let mut come = |view: &mut View, sub| {
            let received = send(&mut store, &[Sent::new(0x200, sub)]);
            view.received(&store, &received);
            view.sub
        };
        assert_eq!((come(&mut view, 1), come(&mut view, 2)), (Some(1), Some(2)));
        let store = some();
        let _ = view.act(&store, Action::Hold);
        let received = [Received { id: id(0x200, 1), changed: true, announced: false }];
        assert!(view.received(&store, &received));
        assert_eq!(view.sub, Some(2));
        let _ = view.act(&store, Action::Hold);
        assert_eq!(view.sub, Some(3));
    }

    #[test]
    fn over_the_picture() {
        let store = some();
        let mut view = view(&store, 0x100);
        let look = |view: &mut View, action| (view.act(&store, action), view.look());
        assert_eq!(look(&mut view, Action::Transparency), (Outcome::Draw, Look::Transparent));
        assert_eq!(look(&mut view, Action::Transparency), (Outcome::Draw, Look::Hidden));
        assert_eq!(view.frame(&store, AREA).screen, Screen::transparent());
        // only what the sender announces is news
        let news = |announced| [Received { id: id(0x100, 0), changed: true, announced }];
        assert!(
            !view.received(&store, &news(false))
                && view.received(&store, &news(true))
                && !view.received(&store, &news(true))
        );
        assert_eq!(text(&view, &store), ["100"]);
        assert_eq!(look(&mut view, Action::Text), (Outcome::Draw, Look::Normal));
        assert_eq!(look(&mut view, Action::Text), (Outcome::Draw, Look::Transparent));
        assert_eq!(look(&mut view, Action::Text).0, Outcome::Leave);
    }

    #[test]
    fn search() {
        let store = some();
        let mut view = view(&store, 0x100);
        assert_eq!(view.act(&store, Action::SearchOn), Outcome::NotFound);
        assert_eq!(view.act(&store, Action::Search("SECOND  long".into())), Outcome::Draw);
        assert_eq!((view.page().number(), view.sub), (0x200, Some(2)));
        assert_eq!(view.act(&store, Action::SearchOn), Outcome::NotFound);
        // the numbers in the headers do not count, nor hidden text
        assert_eq!(view.act(&store, Action::Search("12:34".into())), Outcome::NotFound);
        assert_eq!(view.act(&store, Action::Search("hidden".into())), Outcome::NotFound);
        let _ = view.act(&store, Action::Search("ir".into()));
        assert_eq!(view.sub, Some(3));
        let _ = view.act(&store, Action::SearchOn);
        assert_eq!(view.sub, Some(1));
    }

    #[test]
    fn colored_keys() {
        let sent = Sent::new(0x110, 0)
            .row(27, colored(1, [0x111, 0x222, 0x1f0, 0x444]))
            .text(24, b"\x01One\x02Two \x02 x\x03\x06Four");
        let mut pages = super::super::store::tests::top();
        pages.insert(0, sent);
        let store = store(&pages);
        let mut view = view(&store, 0x110);
        let links = |view: &View| view.links(&store).map(|link| link.map(|link| (link.page.number(), link.title)));
        assert_eq!(
            links(&view),
            [Some((0x111, "One".into())), Some((0x222, "Two x".into())), None, Some((0x444, "Four".into()))]
        );
        assert_eq!(view.frame(&store, AREA).links, None);
        assert_eq!(view.act(&store, Action::Color(2)), Outcome::Nothing);
        // by TOP: the block before, the group, what follows it, the next block
        let _ = view.act(&store, Action::Links);
        let top = links(&view);
        assert_eq!(top.map(|link| link.unwrap().0), [0x100, 0x120, 0x130, 0x100]);
        assert_eq!(all(&mut view, &store, &[Action::Color(1)]), 0x120);
        assert!(view.frame(&store, AREA).links.is_some());
    }

    #[test]
    fn overview() {
        let mut pages = super::super::store::tests::top();
        pages.push(Sent::new(0x110, 0));
        let store = store(&pages);
        let mut view = view(&store, 0x110);
        let _ = view.act(&store, Action::Split);
        let frame = view.frame(&store, AREA);
        assert_eq!(frame.split, Split::Overview);
        let lines: Vec<_> = frame.overview.iter().map(|line| (line.page.number(), line.indent, line.key)).collect();
        assert_eq!(
            lines,
            [(0x100, 0, Some(0)), (0x110, 1, None), (0x120, 0, Some(1)), (0x130, 1, Some(2)), (0x100, 0, Some(0))]
        );
        assert_eq!(frame.overview[1].title, "Sport  Ä1Ü");
        // the target of blue has a place even if there is none for all
        assert!((0..20).all(|lines| view.overview(&store, lines).len() <= lines));
    }

    #[test]
    fn everything_is_in_the_menu() {
        let store = some();
        let mut view = view(&store, 0x200);
        let menu = view.menu(&store);
        let has = |action: &Action| menu.iter().any(|entry| entry.action == *action);
        let wanted = [
            Action::Ok,
            Action::PageBefore,
            Action::NextSubpage,
            Action::PreviousSubpage,
            Action::Hold,
            Action::Reveal,
            Action::Zoom,
            Action::Split,
            Action::Transparency,
            Action::SearchOn,
            Action::Favourite,
            Action::Open(page(0x303)),
            Action::Brightness(1),
            Action::Transparent(-1),
            Action::Charset,
            Action::Wide,
            Action::Swap,
            Action::Level,
            Action::FirstColumn,
            Action::Links,
        ];
        assert!(wanted.iter().all(has));
        assert_eq!(menu.iter().filter(|entry| matches!(entry.shortcut, Some(Shortcut::Color(_)))).count(), 4);
        assert!(menu.iter().any(|entry| entry.label == "teletext.next_subpage"
            && entry.value == Value::Text("3/3".into())
            && entry.enabled));
        assert!(menu.iter().any(|entry| entry.action == Action::PageBefore && !entry.enabled));
        // and all of it works
        for entry in menu {
            let _ = view.act(&store, entry.action);
            view.frame(&store, AREA);
        }
    }

    #[test]
    fn settings_have_limits() {
        let store = some();
        let mut view = view(&store, 0x100);
        for _ in 0..30 {
            let _ = view.act(&store, Action::Brightness(1));
            let _ = view.act(&store, Action::Transparent(-1));
        }
        assert_eq!((view.settings.brightness, view.settings.transparency), (24, 1));
        // by the channel, all of them, and by the channel again
        assert_eq!(view.charset(), Some(Charset::German));
        let _ = view.act(&store, Action::Charset);
        assert_eq!((view.settings.auto_charset, view.charset()), (false, Some(Charset::Latin)));
        all(&mut view, &store, &[const { Action::Charset }; 20]);
        assert_eq!((view.settings.auto_charset, view.settings.charset), (true, Charset::Latin));
        // unknown language: by the page
        view.language = None;
        assert_eq!(view.charset(), None);
    }
}
