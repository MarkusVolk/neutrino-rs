//! Pages of settings that are not in neutrino.conf. What is on them is made anew after each change.

use super::manage::What;
use super::menus::HEAD;
use super::quick::Order;
use super::{Content, Effect, State};
use nn_config::lists::Sources;
use nn_dvb::tuners::TunerId;
use nn_ui::{InputScreen, MenuItem, MenuScreen};

/// A page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Scan(super::scan::Page),
    Tuner(super::tuners::Page),
    Net(super::network::Page),
    Sources(Sources),
    Timer(super::timer_page::Page),
    /// The menus of the coloured keys, or one of them.
    Keys(Option<usize>),
    /// What the keys do.
    Bindings,
    Displays,
    /// What the menus have.
    Shown,
    Finder,
    /// What is known about films.
    Film,
    /// The sound of recordings.
    Tracks,
    Drives,
    /// One of the disks.
    Drive(usize),
    Assistant(super::assistant::Page),
}

impl Form {
    /// They share what is written when the last one closes.
    pub fn is_of_tuners(self) -> bool {
        matches!(self, Self::Scan(_) | Self::Tuner(_))
    }
}

/// Where a value is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Scan(super::scan::Place),
    Tuner(TunerId, super::tuners::TunerPlace),
    Site(super::tuners::SitePlace),
    Net(super::network::Place),
    Timer(super::timer_page::Place),
    Find(super::finder::Place),
    Shown(super::shown::EntryName),
    Film(crate::films::Number),
    /// Of another box at home.
    Box(super::other_boxes::Number),
    /// Whether others may use this box as a server.
    BoxServer,
    /// For the next drive that is formatted.
    FileSystem,
    /// In neutrino.conf.
    Setting(&'static nn_config::Setting),
    /// These bits of it.
    Bits(&'static nn_config::Setting, i64),
}

/// A text to be typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Words {
    /// One of the addresses of an interface, by its place on the page.
    Address(usize),
    Host,
    Passphrase(Box<nn_net::wlan::Network>),
    HiddenName,
    /// For the network with this name.
    HiddenPassphrase(String),
    /// Of a device that is paired.
    Pin,
    Web(super::web::Text),
    Volume(super::volumes::Text),
    /// Kept where passwords are, under this key; and its name.
    Secret(String, &'static str),
    ThemeName,
    /// Of a playlist.
    Playlist,
    /// Of the menu of a coloured key.
    KeyTitle(usize),
    /// To look for in the guide.
    Find,
    Film(crate::films::Text),
    Box(super::other_boxes::Text),
    Assistant(super::assistant::Text),
    /// Of the timer that is edited.
    Reminder,
    /// Of the drive that is to be formatted.
    DriveLabel,
    /// The address of a list, a new one without a place.
    Source(Sources, Option<usize>),
    /// In this directory.
    SaveAs(What, std::path::PathBuf),
}

/// What a value can be.
#[derive(Clone, Debug)]
pub(crate) enum Takes {
    /// One of these, with their texts.
    One(Vec<(i64, String)>),
    Number(i64, i64),
    /// Up to so many degrees, in millionths.
    Degrees(i64),
    /// Minutes of a day.
    Clock,
}

#[derive(Clone, Debug)]
pub(crate) enum Does {
    Nothing,
    Open(Form),
    Value(Place, Takes),
    Write(Words),
    Do(Order),
}

pub(crate) type Line = (MenuItem, Does);

impl Takes {
    pub fn text(&self, number: i64) -> String {
        match self {
            Self::One(list) => {
                list.iter().find(|(n, _)| *n == number).map(|(_, text)| text.clone()).unwrap_or_default()
            }
            Self::Number(..) => number.to_string(),
            Self::Degrees(_) => format!("{}.{:06}", number / 1_000_000, number % 1_000_000),
            Self::Clock => format!("{:02}:{:02}", number / 60, number % 60),
        }
    }

    fn longest(&self) -> String {
        match self {
            Self::One(list) => list.iter().map(|(_, text)| text).max_by_key(|text| text.chars().count()).cloned(),
            Self::Number(_, max) => Some(max.to_string()),
            Self::Degrees(max) => Some(format!("{max}.000000")),
            Self::Clock => Some("00:00".into()),
        }
        .unwrap_or_default()
    }

    /// The value beside this one, around the ends.
    fn beside(&self, number: i64, by: i64) -> Option<i64> {
        match self {
            Self::One(list) => {
                let count = list.len() as i64;
                let at =
                    list.iter().position(|(n, _)| *n == number).map_or(if by > 0 { -1 } else { 0 }, |at| at as i64);
                (count > 0).then(|| list[(at + by).rem_euclid(count) as usize].0)
            }
            Self::Number(min, max) if number + by > *max => Some(*min),
            Self::Number(min, max) if number + by < *min => Some(*max),
            Self::Number(..) => Some(number + by),
            Self::Degrees(max) => Some((number + by * 100_000).clamp(0, max * 1_000_000)),
            Self::Clock => Some((number + by * 5).rem_euclid(24 * 60)),
        }
    }

    /// What was typed. What is no number or out of range is none.
    pub(super) fn parse(&self, text: &str) -> Option<i64> {
        let text = text.trim();
        match self {
            Self::One(_) => None,
            Self::Number(min, max) => {
                // cleared is nought
                let number = if text.is_empty() { Some(0) } else { text.parse().ok() };
                number.filter(|number| (min..=max).contains(&number))
            }
            Self::Degrees(max) => {
                let degrees: f64 = text.replace(',', ".").parse().ok()?;
                (0.0..=*max as f64).contains(&degrees).then(|| (degrees * 1e6).round() as i64)
            }
            Self::Clock => {
                let digits = text.replace([':', '.'], "");
                let time: i64 = digits.parse().ok().filter(|_| (3..=4).contains(&digits.len()))?;
                ((0..24).contains(&(time / 100)) && time % 100 < 60).then_some(time / 100 * 60 + time % 100)
            }
        }
    }

    /// A value by its text, for clients.
    pub fn find(&self, wanted: &str) -> Result<i64, String> {
        match self {
            Self::One(list) => {
                let names = list.iter().map(|(_, text)| Some(text.as_str()));
                super::remote::find(names, wanted, "value").map(|at| list[at].0)
            }
            _ => self.parse(wanted).ok_or_else(|| format!("no value \"{wanted}\"; it takes {}", self.words())),
        }
    }

    pub fn words(&self) -> String {
        match self {
            // a list of transponders is long
            Self::One(list) if list.len() > 40 => format!("one of {} texts", list.len()),
            Self::One(list) => list.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>().join(", "),
            Self::Number(min, max) => format!("{min} to {max}"),
            Self::Degrees(max) => format!("0 to {max} degrees"),
            Self::Clock => "HH:MM".into(),
        }
    }
}

impl State {
    /// An entry with text and hint.
    pub(super) fn named(&self, name: &str, hint: &str) -> MenuItem {
        MenuItem {
            hint: self.text(hint).to_owned(),
            picture: super::menus::picture(hint).to_owned(),
            ..MenuItem::entry(self.text(name))
        }
    }

    pub(super) fn value_line(&self, item: MenuItem, place: impl Into<Place>, takes: Takes) -> Line {
        let place = place.into();
        let value = takes.text(self.number_at(place));
        (MenuItem { value, longest: takes.longest(), ..item }, Does::Value(place, takes))
    }

    /// A setting as every page has it.
    pub(super) fn setting_line(&self, setting: &'static nn_config::Setting, hint: &str, takes: Takes) -> Line {
        self.value_line(self.named(setting.label.unwrap_or(setting.key), hint), Place::Setting(setting), takes)
    }

    pub(super) fn on_off(&self) -> Takes {
        Takes::One(vec![(0, self.text("options.off").to_owned()), (1, self.text("options.on").to_owned())])
    }

    /// With the texts of these keys.
    pub(super) fn one_of(&self, list: &[(i64, &str)]) -> Takes {
        Takes::One(list.iter().map(|(number, key)| (*number, self.text(key).to_owned())).collect())
    }

    fn form(&self, form: Form, selected: usize) -> Content {
        let (items, does) = self.form_lines(form);
        let screen = self.menu(&self.form_title(form), "settings", items, selected);
        Content::Form { screen, form, does }
    }

    fn form_lines(&self, form: Form) -> (Vec<MenuItem>, Vec<Does>) {
        let back = MenuItem { name: self.text("menu.back").to_owned(), ..MenuItem::back() };
        let head = [(back, Does::Nothing), (MenuItem::separator(), Does::Nothing)];
        head.into_iter().chain(self.lines_of(form)).unzip()
    }

    fn form_title(&self, form: Form) -> String {
        match form {
            Form::Scan(page) => self.scan_title(page),
            Form::Tuner(page) => self.tuner_title(page),
            Form::Net(page) => self.net_title(page),
            Form::Sources(of) => self.text(super::sources::title(of)).to_owned(),
            Form::Timer(page) => self.timer_page_title(page),
            Form::Keys(None) => self.text("usermenus.head").to_owned(),
            Form::Keys(Some(at)) => self.key_title(at),
            Form::Bindings => self.text("keybindingmenu.edit").to_owned(),
            Form::Displays => self.text("mainsettings.lcd").to_owned(),
            Form::Tracks => self.text("recordingmenu.apids").to_owned(),
            Form::Finder => self.text("eventfinder.head").to_owned(),
            Form::Shown => self.text("shown.title").to_owned(),
            Form::Film => self.film_form_title(),
            Form::Drives => self.text("hdd_settings").to_owned(),
            Form::Drive(at) => self.drive_title(at),
            Form::Assistant(page) => self.assistant_title(page),
        }
    }

    fn lines_of(&self, form: Form) -> Vec<Line> {
        match form {
            Form::Scan(page) => self.scan_lines(page),
            Form::Tuner(page) => self.tuner_lines(page),
            Form::Net(page) => self.net_lines(page),
            Form::Sources(of) => self.source_lines(of),
            Form::Timer(page) => self.timer_page_lines(page),
            Form::Keys(at) => self.key_lines(at),
            Form::Bindings => self.binding_lines(),
            Form::Displays => self.display_lines(),
            Form::Tracks => self.track_lines(),
            Form::Finder => self.finder_lines(),
            Form::Film => self.film_lines(),
            Form::Shown => self.shown_lines(),
            Form::Drives => self.drives_lines(),
            Form::Drive(at) => self.drive_lines(at),
            Form::Assistant(page) => self.assistant_lines(page),
        }
    }

    pub(super) fn number_at(&self, place: Place) -> i64 {
        match place {
            Place::Scan(place) => self.scan_number(place),
            Place::Tuner(id, place) => self.tuner_number(id, place),
            Place::Site(place) => self.site_number(place),
            Place::Net(place) => self.net_number(place),
            Place::Timer(place) => self.timer_number(place),
            Place::Setting(setting) => self.settings.number_of(setting).unwrap_or(0),
            Place::Bits(setting, bits) => (self.settings.number_of(setting).unwrap_or(0) & bits != 0).into(),
            Place::Find(place) => self.find_number(place),
            Place::Shown(name) => self.shown_number(name),
            Place::Film(of) => self.film_number(of),
            Place::Box(of) => self.box_number(of),
            Place::BoxServer => self.serves_others().into(),
            Place::FileSystem => self.file_system_number(),
        }
    }

    fn track_lines(&self) -> Vec<Line> {
        use nn_record::streams::{DOLBY, OTHERS, STANDARD};
        let line = |name: &str, hint: &str, bit: u8| {
            let place = Place::Bits(nn_config::table::RECORDING_AUDIO_PIDS_DEFAULT.info(), bit.into());
            self.value_line(self.named(name, hint), place, self.on_off())
        };
        vec![
            line("recordingmenu.apids_std", "menu.hint_record_apid_std", STANDARD),
            line("recordingmenu.apids_alt", "menu.hint_record_apid_alt", OTHERS),
            line("recordingmenu.apids_ac3", "menu.hint_record_apid_ac3", DOLBY),
        ]
    }

    pub(super) fn show_form(&mut self, form: impl Into<Form>) -> Vec<Effect> {
        let form = form.into();
        let content = self.form(form, HEAD);
        self.push(content)
    }

    /// The pages say what is true now; `all` of them, also those with other lines or texts.
    pub(super) fn renew_forms(&mut self, all: bool) {
        for at in 0..self.layers.len() {
            let Content::Form { screen, form, .. } = &self.layers[at].content else { continue };
            let (form, count, selected) = (*form, screen.items().len(), screen.selected().unwrap_or(HEAD));
            let (items, lines) = self.form_lines(form);
            let switched = self.with_switches(items);
            if all || switched.len() != count {
                self.layers[at].content = self.form(form, selected);
                self.rearranged = true;
            } else if let Content::Form { screen, does, .. } = &mut self.layers[at].content {
                screen.update(switched);
                *does = lines;
            }
        }
    }

    /// What the line does and how it is called.
    pub(super) fn form_line(&self, index: usize) -> Option<(&str, &Does)> {
        let Content::Form { screen, does, .. } = &self.layers.last()?.content else { return None };
        Some((&screen.items().get(index)?.name, does.get(index)?))
    }

    pub(super) fn choose_on_form(&mut self, index: usize) -> Vec<Effect> {
        let Some((name, does)) = self.form_line(index).filter(|_| index >= HEAD) else { return self.pop() };
        let (name, does) = (name.to_owned(), does.clone());
        match does {
            Does::Nothing => Vec::new(),
            Does::Open(form) => self.show_form(form),
            Does::Do(order) => self.obey(order, index),
            Does::Write(words) => self.write(words),
            Does::Value(place, Takes::One(list)) if list.len() > 2 => {
                let now = self.number_at(place);
                let selected = list.iter().position(|(number, _)| *number == now).unwrap_or(0);
                let entry = |(number, text)| (MenuItem::entry(text), Some(Order::Put(place, number)));
                self.show_choice(&name, list.into_iter().map(entry).collect(), selected)
            }
            Does::Value(_, Takes::One(_)) => self.step_form(1),
            Does::Value(place, takes) => {
                let (skin, profile, text) =
                    (self.skin.clone(), self.profile.clone(), takes.text(self.number_at(place)));
                let screen = InputScreen::new(skin, profile, self.size, name, text, &self.keyboard());
                self.push(Content::Number { screen, place, takes })
            }
        }
    }

    /// Left and Right.
    pub(super) fn step_form(&mut self, by: i64) -> Vec<Effect> {
        let Some(Content::Form { screen, does, .. }) = self.layers.last().map(|layer| &layer.content) else {
            return Vec::new();
        };
        let Some(index) = screen.selected() else { return Vec::new() };
        match does.get(index) {
            Some(Does::Value(place, takes)) => {
                let place = *place;
                let next = takes.beside(self.number_at(place), by);
                next.map(|number| self.put(place, number)).unwrap_or_default()
            }
            _ if by > 0 => self.choose_on_form(index),
            _ => Vec::new(),
        }
    }

    pub(super) fn put(&mut self, place: Place, number: i64) -> Vec<Effect> {
        match place {
            Place::Scan(place) => self.set_scan_number(place, number),
            Place::Tuner(id, place) => self.set_tuner_number(id, place, number),
            Place::Site(place) => self.set_site_number(place, number),
            Place::Net(place) => self.set_net_number(place, number),
            Place::Timer(place) => self.set_timer_number(place, number),
            Place::Find(place) => self.set_find_number(place, number),
            Place::Shown(name) => return self.set_shown(name, number),
            Place::Film(of) => return self.set_film_number(of, number),
            Place::Box(of) => return self.set_box_number(of, number),
            Place::BoxServer => {
                let change = crate::webserver::ServerChange::Enabled(number != 0);
                return vec![Effect::Web(crate::webserver::WebJob::Serve(Some(change)))];
            }
            Place::FileSystem => self.set_file_system(number),
            Place::Bits(setting, bits) => {
                let others = self.settings.number_of(setting).unwrap_or(0) & !bits;
                return self.put(Place::Setting(setting), if number == 0 { others } else { others | bits });
            }
            Place::Setting(setting) => {
                let mut effects = self.set_number(setting, number);
                effects.push(Effect::SaveSettings);
                self.renew_forms(false);
                return effects;
            }
        }
        self.renew_forms(false);
        vec![Effect::Draw]
    }

    /// What is no number or out of range changes nothing.
    pub(super) fn take_number(&mut self, place: Place, takes: &Takes, text: &str) -> Vec<Effect> {
        let mut effects = self.pop();
        if let Some(number) = takes.parse(text) {
            effects.extend(self.put(place, number));
        }
        effects
    }

    pub(super) fn has_tuner_forms(&self) -> bool {
        self.layers.iter().any(|layer| matches!(layer.content, Content::Form { form, .. } if form.is_of_tuners()))
    }

    pub(super) fn words_line(&self, item: MenuItem, words: Words) -> Line {
        (MenuItem { value: self.net_words(&words), ..item }, Does::Write(words))
    }

    /// Lets the viewer type it.
    pub(super) fn write(&mut self, words: Words) -> Vec<Effect> {
        let (title, masked) = match &words {
            Words::Address(at) => (super::network::TEXTS[*at].0, false),
            Words::Host => ("networkmenu.hostname", false),
            Words::Passphrase(_) | Words::HiddenPassphrase(_) => ("networkmenu.password", true),
            Words::HiddenName => ("networkmenu.ssid", false),
            Words::Pin => ("bluetooth.pin", false),
            Words::Web(text) => (text.name(), *text == super::web::Text::Password),
            Words::Volume(text) => (text.name(), false),
            Words::ThemeName => ("colorthememenu.name", false),
            Words::Playlist => ("audioplayer.playlist_name", false),
            Words::KeyTitle(_) => ("usermenu.name", false),
            Words::Reminder => ("timerlist.message", false),
            Words::Box(super::other_boxes::Text::Address) => ("remotebox_rbaddr", false),
            Words::Box(super::other_boxes::Text::Name) => ("remotebox_rbname", false),
            Words::Box(super::other_boxes::Text::User) => ("remotebox_user", false),
            Words::Assistant(text) => (text.name(), false),
            Words::Film(crate::films::Text::Title) => ("moviebrowser.info_title", false),
            Words::Film(crate::films::Text::Subtitle) => ("moviebrowser.info_info1", false),
            Words::Film(crate::films::Text::Series) => ("moviebrowser.edit_serie", false),
            Words::Film(crate::films::Text::Country) => ("moviebrowser.info_prodcountry", false),
            Words::Find => ("eventfinder.keyword", false),
            Words::DriveLabel => ("hdd_label", false),
            Words::Source(..) => ("sources.address", false),
            Words::SaveAs(..) => ("manage.name", false),
            Words::Secret(_, name) => (*name, true),
        };
        let (skin, profile, title) = (self.skin.clone(), self.profile.clone(), self.text(title).to_owned());
        let text = match &words {
            Words::SaveAs(what, _) => self.copy_name(*what),
            Words::Source(of, at) => self.source_words(*of, *at),
            Words::KeyTitle(at) => self.key_title(*at),
            Words::Reminder => self.reminder(),
            Words::Film(of) => self.film_words(*of),
            Words::Box(of) => self.box_text(*of),
            Words::Assistant(of) => self.assistant_text(*of),
            Words::Find => self.finder.text.clone(),
            Words::DriveLabel => self.drive_label(),
            words => self.net_words(words),
        };
        let mut screen = InputScreen::new(skin, profile, self.size, title, text, &self.keyboard());
        if masked {
            screen.mask();
        }
        self.push(Content::Write { screen, words })
    }

    pub(super) fn take_words(&mut self, words: Words, text: String) -> Vec<Effect> {
        // not by way of `pop`, which would answer for the viewer
        self.layers.pop();
        self.rearranged = true;
        let mut effects = self.refresh();
        effects.extend(match words {
            Words::Secret(key, _) => vec![Effect::Secret(key, crate::network::Hidden(text))],
            Words::ThemeName => {
                let name = super::manage::file_name(&text, ".theme");
                if name.is_empty() { Vec::new() } else { vec![Effect::Theme(super::manage::ThemeOrder::Save(name))] }
            }
            Words::Playlist => self.save_titles(&text),
            Words::SaveAs(what, dir) => self.save_copy(what, &dir, &text),
            Words::Source(of, at) => self.take_source(of, at, &text),
            Words::KeyTitle(at) => self.set_key_title(at, &text),
            Words::DriveLabel => self.set_drive_label(&text),
            Words::Find => {
                self.set_find_words(&text);
                vec![Effect::Draw]
            }
            Words::Film(of) => self.set_film_words(of, &text),
            Words::Box(of) => self.set_box_text(of, &text),
            Words::Assistant(of) => self.set_assistant_text(of, &text),
            Words::Reminder => {
                self.set_reminder(&text);
                vec![Effect::Draw]
            }
            words => self.take_net_words(words, text),
        });
        effects
    }
}

/// The screen of a page, for those that only look at its items.
pub(super) fn menu_of(content: &Content) -> Option<&MenuScreen> {
    match content {
        Content::Choice { screen, .. }
        | Content::Menu { screen, .. }
        | Content::Page { screen, .. }
        | Content::Form { screen, .. } => Some(screen),
        _ => None,
    }
}

pub(super) fn menu_of_mut(content: &mut Content) -> Option<&mut MenuScreen> {
    match content {
        Content::Choice { screen, .. }
        | Content::Menu { screen, .. }
        | Content::Page { screen, .. }
        | Content::Form { screen, .. } => Some(screen),
        _ => None,
    }
}
