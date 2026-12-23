//! The teletext of the running channel, and its subtitles as far as the viewer chooses them.

use super::live::Playing;
use super::quick::Order;
use super::{Content, Effect, State};
use nn_dvb::TunerId;
use nn_dvb::psi::Subtitle;
use nn_dvb::tracks;
use nn_text::teletext::{
    Action as Act, Favourites, Flash, Frame, Outcome, PageNumber, Received, Rect as Area, Renderer, Settings,
    Shortcut as Key, Store, Target, Value, View, layout,
};
use nn_ui::{Action, Canvas, CellFont, Colour, InputScreen, MenuItem, Rect, Reply, Screen, Shortcut};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// A large teletext with all its subpages has about 3 MB.
const MEMORY: usize = 4 * 1024 * 1024;

const COLOURS: [Colour; 4] = [Colour::Red, Colour::Green, Colour::Yellow, Colour::Blue];

/// The pages as the thread that reads them shares them.
pub type Pages = Arc<Mutex<Store>>;

/// A thread that died in the middle leaves nothing worse than an old page.
pub fn lock(pages: &Pages) -> MutexGuard<'_, Store> {
    pages.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What stays of the teletext while it is not shown.
pub struct Teletext {
    /// Of its settings and favourites; None keeps nothing.
    dir: Option<PathBuf>,
    font: Rc<CellFont>,
    /// The pages are read from the beginning on, not only when they are wanted.
    early: bool,
    settings: Settings,
    favourites: Favourites,
    source: Option<Source>,
}

struct Source {
    pid: u16,
    language: String,
    pages: Pages,
    reading: bool,
    /// Where it was left.
    page: PageNumber,
}

impl Teletext {
    pub fn load(dir: Option<PathBuf>, font: Rc<CellFont>, early: bool) -> Self {
        let settings = dir.as_ref().map(|dir| Settings::load(dir)).transpose().unwrap_or_else(|e| {
            eprintln!("[teletext] {e}");
            None
        });
        let settings = settings.unwrap_or_default();
        Self { dir, font, early, settings, favourites: Favourites::default(), source: None }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Where the thread for this PID puts the pages.
    pub fn pages(&mut self, pid: u16) -> Option<Pages> {
        let source = self.source.as_ref().filter(|source| source.pid == pid)?;
        Some(source.pages.clone())
    }

    fn follow(&mut self, pid: Option<u16>, language: &str) {
        self.source = pid.map(|pid| Source {
            pid,
            language: language.to_owned(),
            pages: Arc::new(Mutex::new(Store::new(MEMORY))),
            reading: false,
            page: PageNumber::FIRST,
        });
        let found = self.dir.as_ref().zip(pid).map(|(dir, pid)| Favourites::load(dir, pid)).transpose();
        let found = found.unwrap_or_else(|e| {
            eprintln!("[teletext] {e}");
            None
        });
        self.favourites = found.unwrap_or_default();
    }

    /// Writes what the viewer has changed.
    pub fn save(&mut self) -> std::io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        self.settings.save(dir)?;
        self.source.as_ref().map_or(Ok(()), |source| self.favourites.save(dir, source.pid))
    }
}

pub(crate) struct Reader {
    view: View,
    pages: Pages,
    font: Rc<CellFont>,
    renderer: Renderer,
    /// The part of the screen for all of it.
    area: Area,
    /// Of the picture of the TV beside the text.
    video: Option<Rect>,
    begun: Instant,
    /// When the letters that flash change.
    flash: Option<Instant>,
}

/// Draws letters with a font of the program.
pub struct Letters<'f>(pub &'f CellFont);

impl nn_text::teletext::Glyphs for Letters<'_> {
    fn draw(&mut self, letter: char, width: usize, height: usize, cover: &mut [u8]) -> bool {
        self.0.draw(letter, width, height, cover)
    }
}

/// Where subtitles go: a little away from the edges.
pub fn area((w, h): (i32, i32)) -> Area {
    let edge = h / 40;
    Area { x: edge * w / h.max(1), y: edge, w: w - 2 * (edge * w / h.max(1)), h: h - 2 * edge }
}

fn rect(area: Area) -> Rect {
    Rect::new(area.x, area.y, area.w, area.h)
}

/// Draws what has changed; `time` in milliseconds.
pub fn draw(renderer: &mut Renderer, canvas: &mut Canvas, at: Area, frame: &Frame, time: u64, font: &CellFont) {
    let (width, height) = (canvas.width(), canvas.height());
    let (pixels, stride) = canvas.pixels();
    let mut target = Target { pixels, width, height, stride };
    if let Some(changed) = renderer.draw(&mut target, at, frame, time, &mut Letters(font)) {
        canvas.note(rect(changed));
    }
}

impl Reader {
    fn act(&mut self, action: Act) -> Outcome {
        self.view.act(&lock(&self.pages), action)
    }

    pub(super) fn received(&mut self, received: &[Received]) -> bool {
        self.view.received(&lock(&self.pages), received)
    }

    pub(super) fn video(&self) -> Option<Rect> {
        self.video
    }

    pub(super) fn flash(&self) -> Option<Instant> {
        self.flash
    }
}

impl Screen for Reader {
    fn on_action(&mut self, action: Action) -> Reply {
        let colour = |name: &str| COLOURS.iter().position(|c| c.name() == name);
        let act = match action {
            Action::Up => Act::Up,
            Action::Down => Act::Down,
            Action::Left => Act::Left,
            Action::Right => Act::Right,
            Action::Confirm => Act::Ok,
            Action::Back => Act::Back,
            Action::PageUp | Action::ChannelUp => Act::NextPage,
            Action::PageDown | Action::ChannelDown => Act::PreviousPage,
            Action::Digit(digit) => Act::Digit(digit),
            Action::Info => Act::Reveal,
            Action::Context | Action::MainMenu => return Reply::Options,
            Action::Command(name) if name == "teletext" => Act::Text,
            Action::Command(name) => match colour(&name) {
                Some(key) => Act::Color(key as u8),
                None => return Reply::Ignored,
            },
            _ => return Reply::Ignored,
        };
        match self.act(act) {
            Outcome::Leave => Reply::Close,
            Outcome::Nothing | Outcome::Draw | Outcome::NotFound => Reply::Handled,
        }
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let frame = self.view.frame(&lock(&self.pages), self.area);
        self.video = layout(self.area, &frame).video.map(rect);
        self.flash = frame.screen.flashes().then(|| Instant::now() + Flash::PERIOD);
        let time = self.begun.elapsed().as_millis() as u64;
        draw(&mut self.renderer, canvas, self.area, &frame, time, &self.font);
    }

    fn invalidate(&mut self) {
        self.renderer.invalidate();
    }

    fn covers(&self) -> bool {
        true
    }
}

impl State {
    pub fn teletext(&mut self) -> &mut Teletext {
        &mut self.teletext
    }

    /// Whether the teletext can be opened.
    pub(super) fn has_teletext(&self) -> bool {
        self.teletext.source.is_some()
    }

    pub(super) fn show_teletext(&mut self) -> Vec<Effect> {
        let tuner = self.playing.as_ref().map(|playing| playing.tuner);
        let (Some(source), Some(tuner)) = (&mut self.teletext.source, tuner) else {
            let text = self.text("teletext.none").to_owned();
            return self.tell(&text);
        };
        let starts = !std::mem::replace(&mut source.reading, true);
        let (settings, favourites) = (self.teletext.settings.clone(), self.teletext.favourites.clone());
        let view = View::new(settings, favourites, &source.language, source.page, &lock(&source.pages));
        let reader = Reader {
            view,
            pages: source.pages.clone(),
            font: self.teletext.font.clone(),
            renderer: Renderer::new(),
            area: Area { x: 0, y: 0, w: self.size.0, h: self.size.1 },
            video: None,
            begun: Instant::now(),
            flash: None,
        };
        let mut effects = Vec::new();
        if starts {
            effects.push(Effect::Teletext(Some((tuner, source.pid))));
        }
        effects.extend(self.push(Content::Teletext(Box::new(reader))));
        effects
    }

    /// Keeps what the viewer did with it.
    pub(super) fn left_teletext(&mut self, reader: Reader) -> Vec<Effect> {
        self.teletext.settings = reader.view.settings.clone();
        self.teletext.favourites = reader.view.favourites.clone();
        if let Some(source) = &mut self.teletext.source {
            source.page = reader.view.page();
        }
        vec![Effect::SaveTeletext]
    }

    /// What the thread has read. The clock on the page goes on as well.
    pub fn pages_received(&mut self, received: &[Received]) -> Vec<Effect> {
        let last = self.layers.len().saturating_sub(1);
        let mut effects = Vec::new();
        for (at, layer) in self.layers.iter_mut().enumerate() {
            if let Content::Teletext(reader) = &mut layer.content
                && reader.received(received)
                && at == last
            {
                effects.push(Effect::Draw);
            }
        }
        effects
    }

    /// Where the picture of the TV goes; None is the whole screen.
    pub fn window(&self) -> Option<Rect> {
        if self.has_page() {
            return self.page_window();
        }
        if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Channels)) && !self.radio {
            return self.list.video();
        }
        if let Some(Content::Music(screen)) = self.layers.last().map(|layer| &layer.content) {
            return screen.video();
        }
        self.layers.iter().find_map(|layer| match &layer.content {
            Content::Teletext(reader) => reader.video(),
            _ => None,
        })
    }

    fn reader(&mut self) -> Option<&mut Reader> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Teletext(reader) => Some(&mut **reader),
            _ => None,
        })
    }

    pub(super) fn show_teletext_menu(&mut self, selected: usize) -> Vec<Effect> {
        let Some(Content::Teletext(reader)) = self.layers.last().map(|l| &l.content) else { return Vec::new() };
        let mut entries: Vec<_> = reader
            .view
            .menu(&lock(&reader.pages))
            .into_iter()
            .map(|entry| {
                let value = match entry.value {
                    Value::None => String::new(),
                    Value::Text(text) => text,
                    Value::Key(key) => self.text(key).to_owned(),
                };
                let key = entry.shortcut.map(|key| match key {
                    Key::Color(at) => Shortcut::Colour(COLOURS[usize::from(at) % 4]),
                    Key::Digit(digit) => Shortcut::Digit(digit),
                });
                let order = entry.enabled.then_some(Order::Page(entry.action));
                (MenuItem { value, key, ..MenuItem::entry(self.text(entry.label)) }, order)
            })
            .collect();
        let search = entries.iter().position(|(_, order)| matches!(order, Some(Order::Page(Act::SearchOn))));
        let search = search.or_else(|| {
            let label = self.text("teletext.search_on");
            entries.iter().position(|(item, _)| item.name == label)
        });
        let new = (MenuItem::entry(self.text("teletext.search")), Some(Order::Search));
        entries.insert(search.unwrap_or(entries.len()), new);
        let title = self.text("web.key.text").to_owned();
        self.show_choice(&title, entries, selected)
    }

    /// From the menu, which is gone; `index` is where it was.
    pub(super) fn act_on_page(&mut self, action: Act, index: usize) -> Vec<Effect> {
        let again = matches!(action, Act::Brightness(_) | Act::Transparent(_));
        let Some(outcome) = self.reader().map(|reader| reader.act(action)) else { return Vec::new() };
        match outcome {
            Outcome::Leave => self.pop(),
            Outcome::NotFound => {
                let text = self.text("teletext.not_found").to_owned();
                self.tell(&text)
            }
            Outcome::Nothing | Outcome::Draw if again => self.show_teletext_menu(index),
            Outcome::Nothing | Outcome::Draw => vec![Effect::Draw],
        }
    }

    pub(super) fn ask_search(&mut self) -> Vec<Effect> {
        let (skin, profile) = (self.skin.clone(), self.profile.clone());
        let title = self.text("teletext.search").to_owned();
        let screen = InputScreen::new(skin, profile, self.size, title, String::new(), self.texts.language());
        self.push(Content::Search(screen))
    }

    // --- both, as the channel has them ---

    /// Starts or ends reading after the tracks of the channel have changed.
    pub(super) fn follow_texts(&mut self) -> Vec<Effect> {
        let Some(playing) = &mut self.playing else { return Vec::new() };
        let mut effects = Vec::new();
        let there = playing.subtitle.clone().filter(|subtitle| playing.pmt.subtitles.contains(subtitle));
        let wanted = match there {
            None if !playing.chosen => self.voices.subtitle(playing.channel, &playing.pmt),
            there => there,
        };
        if wanted != playing.subtitle {
            playing.subtitle.clone_from(&wanted);
            effects.push(Effect::Subtitles(wanted.map(|subtitle| (playing.tuner, subtitle))));
        }
        let (tuner, pid) = (playing.tuner, playing.pmt.teletext);
        if pid != self.teletext.source.as_ref().map(|source| source.pid) {
            let language = playing.pmt.teletext_language.clone();
            let open = self.drop_teletext();
            self.teletext.follow(pid, &language);
            if let Some(source) = self.teletext.source.as_mut().filter(|_| self.teletext.early) {
                source.reading = true;
                effects.push(Effect::Teletext(Some((tuner, source.pid))));
            } else if pid.is_none() {
                effects.push(Effect::Teletext(None));
            }
            effects.extend(open);
        }
        effects
    }

    /// The channel is gone, or has another teletext.
    pub(super) fn drop_teletext(&mut self) -> Vec<Effect> {
        let Some(at) = self.layers.iter().position(|l| matches!(l.content, Content::Teletext(_))) else {
            return Vec::new();
        };
        // with its menus above it
        let mut gone = self.layers.split_off(at);
        self.rearranged = true;
        if let Content::Teletext(reader) = gone.swap_remove(0).content {
            // now, as the favourites change with the source
            self.left_teletext(*reader);
            if let Err(e) = self.teletext.save() {
                eprintln!("[teletext] {e}");
            }
        }
        self.refresh()
    }

    pub(super) fn forget_teletext(&mut self) -> Vec<Effect> {
        let effects = self.drop_teletext();
        self.teletext.follow(None, "");
        effects
    }

    pub(super) fn show_subtitles(&mut self) -> Vec<Effect> {
        if self.stream.is_some() {
            return self.show_film_subtitles();
        }
        let on = self.playing.as_ref().and_then(|playing| playing.subtitle.clone());
        let list = self.playing.as_ref().map_or(Vec::new(), |playing| playing.pmt.subtitles.clone());
        let selected = list.iter().position(|subtitle| Some(subtitle) == on.as_ref()).map_or(0, |at| at + 1);
        let entry = |subtitle: Subtitle| {
            let mut name = self.voices.language(subtitle.language()).to_owned();
            if name.is_empty() {
                name = format!("PID {}", subtitle.pid());
            }
            if subtitle.hearing_impaired() {
                name = format!("{name} ({})", self.text("subtitles.hearing_impaired"));
            }
            let kind = if matches!(subtitle, Subtitle::Dvb { .. }) { "DVB" } else { self.text("web.key.text") };
            (MenuItem { value: kind.to_owned(), ..MenuItem::entry(name) }, Some(Order::Subtitle(Some(subtitle))))
        };
        let mut entries: Vec<_> = list.into_iter().map(entry).collect();
        if !entries.is_empty() {
            entries.insert(0, (MenuItem::entry(self.text("subtitles.stop")), Some(Order::Subtitle(None))));
        }
        self.show_list("subtitles.head", entries, "subtitles.none", selected)
    }

    pub(super) fn choose_subtitle(&mut self, subtitle: Option<Subtitle>) -> Vec<Effect> {
        let volume = self.volume;
        let Some(playing) = &mut self.playing else { return Vec::new() };
        playing.chosen = true;
        self.voices.keep_subtitle(playing, subtitle.as_ref(), volume);
        if playing.subtitle == subtitle {
            return Vec::new();
        }
        playing.subtitle.clone_from(&subtitle);
        vec![Effect::Subtitles(subtitle.map(|subtitle| (playing.tuner, subtitle)))]
    }
}

impl super::Voices {
    fn subtitle(&self, channel: nn_dvb::ChannelId, pmt: &nn_dvb::psi::Pmt) -> Option<Subtitle> {
        tracks::subtitle(pmt, &self.wishes, &self.languages, self.kept.get(channel)).cloned()
    }

    fn language<'a>(&'a self, code: &'a str) -> &'a str {
        self.languages.name(code)
    }

    fn keep_subtitle(&mut self, playing: &Playing, subtitle: Option<&Subtitle>, volume: u8) {
        let mut kept = self.kept_or(playing.channel, playing.audio.unwrap_or(0), volume);
        (kept.subtitle, kept.teletext, kept.teletext_page) = match subtitle {
            None => (0, 0, 0),
            Some(Subtitle::Dvb { pid, .. }) => (*pid, 0, 0),
            Some(Subtitle::Teletext { pid, page, .. }) => (0, *pid, *page),
        };
        self.changed |= self.kept.set(playing.channel, kept);
    }
}

/// For the effects.
pub type Subtitles = Option<(TunerId, Subtitle)>;
