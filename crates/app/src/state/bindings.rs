//! Which key does what, as the viewer wants it. Kept apart from the settings, in the words of the key profiles.

use super::quick::Order;
use super::setup::{Does, Line};
use super::*;
use nn_config::{Kind, Settings};
use nn_ui::{MenuItem, Press};

/// So long the box waits for the key.
const WAIT: Duration = Duration::from_secs(10);
const SEEN: Duration = Duration::from_secs(3);

/// Without them nobody finds back.
const NEEDED: [Action; 6] = [Action::Up, Action::Down, Action::Left, Action::Right, Action::Confirm, Action::Back];

/// What a key can be chosen for, and its name; without a function a title.
const FUNCTIONS: [(&str, &str); 55] = [
    ("", "keybindingmenu.modechange"),
    ("command tv-radio", "keybindingmenu.tvradiomode"),
    ("command television", "mainmenu.tvmode"),
    ("command radio", "mainmenu.radiomode"),
    ("standby", "keybindingmenu.poweroff"),
    ("power-menu", "mainmenu.poweroff_menu"),
    ("command sleep", "extra.key_sleep"),
    ("", "keybindingmenu.channellist"),
    ("channel-up", "keybindingmenu.channelup"),
    ("channel-down", "keybindingmenu.channeldown"),
    ("page-up", "keybindingmenu.pageup"),
    ("page-down", "keybindingmenu.pagedown"),
    ("command last-channel", "keybindingmenu.lastchannel"),
    ("command history", "keybindingmenu.zaphistory"),
    ("command transponder", "channellist.current_tp"),
    ("command favourites", "keybindingmenu.favorites"),
    ("command shelves", "bouquetlist.head"),
    ("command satellites", "channellist.sats"),
    ("command web-channels", "webtv.head"),
    ("", "keybindingmenu.volume"),
    ("volume-up", "keybindingmenu.volumeup"),
    ("volume-down", "keybindingmenu.volumedown"),
    ("mute", "web.key.mute"),
    ("", "keybindingmenu.video"),
    ("command next-format", "extra.key_format_mode"),
    ("command next-43mode", "extra.key_next43mode"),
    ("command next-resolution", "extra.key_switchformat"),
    ("command screenshot", "extra.key_screenshot"),
    ("command pip", "pip.title"),
    ("command pip-swap", "pip.swap"),
    ("command pip-corner", "pip.next_corner"),
    ("", "mainmenu.movieplayer"),
    ("play-pause", "movieplayer.help_button_pause"),
    ("stop", "movieplayer.help_button_stop"),
    ("seek-back", "movieplayer.help_button_backward"),
    ("seek-forward", "movieplayer.help_button_forward"),
    ("command record", "extra.key_record"),
    ("", "keybindingmenu.misc"),
    ("main-menu", "mainmenu.head"),
    ("context", "bindings.options"),
    ("info", "keybindingmenu.mode_left_right_key_tv_infobar"),
    ("command epg", "eventlist.name"),
    ("command timers", "timerlist.name"),
    ("command speech", "settings.speech"),
    ("command films", "moviebrowser.head"),
    ("command teletext", "usermenu.item_vtxt"),
    ("command subtitles", "mpkey.subtitle"),
    ("command red", "usermenu.button_red"),
    ("command green", "usermenu.button_green"),
    ("command yellow", "usermenu.button_yellow"),
    ("command blue", "usermenu.button_blue"),
    ("command menu-1", "ownmenu.title_1"),
    ("command menu-2", "ownmenu.title_2"),
    ("command menu-3", "ownmenu.title_3"),
    ("command menu-4", "ownmenu.title_4"),
];

/// Of the old program: the setting, the key it has by itself, and the function here.
const OLD: [(&str, u16, &str); 24] = [
    ("key_tvradio_mode", 0, "command tv-radio"),
    ("key_power_off", 116, "standby"),
    ("key_channelList_pageup", 104, "page-up"),
    ("key_channelList_pagedown", 109, "page-down"),
    ("key_quickzap_up", 103, "channel-up"),
    ("key_quickzap_down", 108, "channel-down"),
    ("key_lastchannel", 11, "command last-channel"),
    ("key_zaphistory", 102, "command history"),
    ("key_current_transponder", 0, "command transponder"),
    ("key_favorites", 393, "command favourites"),
    ("key_volumeup", 115, "volume-up"),
    ("key_volumedown", 114, "volume-down"),
    ("key_next43mode", 0, "command next-43mode"),
    ("key_switchformat", 0, "command next-resolution"),
    ("key_screenshot", 417, "command screenshot"),
    ("key_sleep", 142, "command sleep"),
    ("key_record", 167, "command record"),
    ("mpkey.play", 207, "play-pause"),
    ("mpkey.pause", 164, "play-pause"),
    ("mpkey.stop", 128, "stop"),
    ("mpkey.rewind", 168, "seek-back"),
    ("mpkey.forward", 159, "seek-forward"),
    ("mpkey.subtitle", 370, "command subtitles"),
    ("key_timeshift", 119, "play-pause"),
];
/// It is added to the number of a key that is held.
const OLD_HELD: u16 = 0x400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BindOrder {
    /// The function at this place.
    Function(usize),
    /// The next key is for it, too.
    Wait(usize),
    Without(usize),
    /// All as it was. True: the viewer was asked.
    Reset(bool),
}

/// The keys somebody has chosen in the old program, as lines of a profile.
pub fn from_old(settings: &Settings, first: &Profile) -> String {
    let mut own = first.clone();
    for (key, usual, function) in OLD {
        let number = settings.file().get(key).and_then(|text| text.trim().parse::<u16>().ok());
        let Some(number) = number.filter(|number| ![0, usual].contains(number)) else { continue };
        let press = Press { code: number & !OLD_HELD, held: number & OLD_HELD != 0 };
        // there the same key may do many things, here it has to be free
        if own.action(press.code, press.held).is_none() {
            own.set(press, function.parse().ok());
        }
    }
    own.changes_from(first)
}

impl State {
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub(super) fn own_keys(&self) -> String {
        self.profile.changes_from(&self.first_keys)
    }

    /// At the start, or from a file. What cannot be read is left out.
    pub fn take_keys(&mut self, file: &str) {
        self.first_keys = self.keys_of_remote();
        let mut profile = (*self.first_keys).clone();
        for fault in profile.change(file) {
            eprintln!("[keys] {fault}");
        }
        for action in NEEDED {
            let keys = self.first_keys.keys_for(&action);
            keys.into_iter().filter(|key| !key.held).for_each(|key| profile.set(key, Some(action.clone())));
        }
        self.set_keys(profile);
    }

    pub fn load_keys(&mut self, file: &str) -> Vec<Effect> {
        self.take_keys(file);
        vec![Effect::Keys(self.own_keys()), Effect::Draw]
    }

    /// What the remote has for keys and whether they may be held, as the settings say.
    pub(super) fn take_remote(&mut self) {
        let first = self.keys_of_remote();
        if first != self.first_keys {
            let own = self.own_keys();
            self.first_keys = first;
            self.take_keys(&own);
        } else if self.profile.can_hold != self.wants_hold() {
            self.set_keys((*self.profile).clone());
        }
    }

    fn keys_of_remote(&self) -> Rc<Profile> {
        if self.settings.get(table::REMOTE_COLOURS) {
            return self.given_keys.clone();
        }
        Rc::new(Profile::parse(Profile::DPAD).expect("it is built in"))
    }

    fn wants_hold(&self) -> bool {
        self.first_keys.can_hold && self.settings.get(table::KEY_HOLD_DURATION) > 0
    }

    fn set_keys(&mut self, mut profile: Profile) {
        profile.can_hold = self.wants_hold();
        self.classic = Profile::parse(Profile::INFRARED).expect("it is built in");
        self.classic.can_hold = profile.can_hold;
        self.classic.change(&profile.changes_from(&self.first_keys));
        self.profile = Rc::new(profile);
        self.renew_list();
        self.kept.clear();
        self.renew_pages();
    }

    fn keys_changed(&mut self, profile: Profile) -> Vec<Effect> {
        self.set_keys(profile);
        vec![Effect::Keys(self.own_keys()), Effect::Draw]
    }

    fn press_name(&self, press: Press) -> String {
        let name = nn_ui::keys::name(press.code);
        let name = name.strip_prefix("KEY_").unwrap_or(&name).replace('_', " ");
        if press.held { format!("{name} ({})", self.text("bindings.held")) } else { name }
    }

    fn key_names(&self, function: &str) -> String {
        let keys = function.parse().map(|action| self.profile.keys_for(&action)).unwrap_or_default();
        let names: Vec<String> = keys.into_iter().map(|press| self.press_name(press)).collect();
        if names.is_empty() { self.text("keychoosermenu.setnone").to_owned() } else { names.join(", ") }
    }

    pub(super) fn binding_lines(&self) -> Vec<Line> {
        let line = |(at, (function, name)): (usize, &(&str, &str))| {
            if function.is_empty() {
                return (MenuItem { name: self.text(name).to_owned(), ..MenuItem::separator() }, Does::Nothing);
            }
            let item = MenuItem { value: self.key_names(function), ..self.named(name, "bindings.hint") };
            (item, Does::Do(Order::Bind(BindOrder::Function(at))))
        };
        let reset = (self.named("options.default", "bindings.reset"), Does::Do(Order::Bind(BindOrder::Reset(false))));
        let is_there = |(_, (function, _)): &(usize, &(&str, &str))| !function.contains(" pip") || self.can_pip();
        let lines = FUNCTIONS.iter().enumerate().filter(is_there).map(line);
        lines.chain([(MenuItem::separator(), Does::Nothing), reset]).collect()
    }

    pub(super) fn bind_order(&mut self, order: BindOrder) -> Vec<Effect> {
        match order {
            BindOrder::Function(at) => {
                let (function, name) = FUNCTIONS[at];
                let title = format!("{}: {}", self.text(name), self.key_names(function));
                let entry = |key, order| (MenuItem::entry(self.text(key)), Some(Order::Bind(order)));
                let entries = vec![
                    entry("keychoosermenu.setnew", BindOrder::Wait(at)),
                    entry("keychoosermenu.setnone", BindOrder::Without(at)),
                ];
                self.show_choice(&title, entries, 0)
            }
            BindOrder::Wait(at) => {
                let mut effects = self.pop();
                self.binding = Some(at);
                let title = self.text(FUNCTIONS[at].1).to_owned();
                effects.extend(self.ask_for_key(&title, WAIT));
                effects
            }
            BindOrder::Without(at) => {
                let mut effects = self.pop();
                let mut profile = (*self.profile).clone();
                if let Ok(action) = FUNCTIONS[at].0.parse() {
                    profile.keys_for(&action).into_iter().for_each(|press| profile.set(press, None));
                }
                effects.extend(self.keys_changed(profile));
                effects
            }
            BindOrder::Reset(false) => {
                let text = self.text("bindings.reset").to_owned();
                self.ask(&text, false, Order::Bind(BindOrder::Reset(true)))
            }
            BindOrder::Reset(true) => self.keys_changed((*self.first_keys).clone()),
        }
    }

    /// The key that was waited for. It does nothing else any more.
    pub fn key_chosen(&mut self, press: Press) -> Vec<Effect> {
        self.has_key();
        self.stay_awake();
        let function = self.binding.take().and_then(|at| FUNCTIONS[at].0.parse().ok());
        let old = self.profile.action(press.code, press.held);
        let mut effects = match (function, old) {
            (_, Some(Action::Back)) => Vec::new(),
            (_, Some(old)) if NEEDED.contains(&old) => self.tell_of("bindings.needed"),
            (Some(function), _) => {
                let mut profile = (*self.profile).clone();
                profile.set(press, Some(function));
                self.keys_changed(profile)
            }
            (None, _) => Vec::new(),
        };
        effects.extend(self.refresh());
        effects
    }

    // --- functions that are only on keys, and work everywhere ---

    pub(super) fn act_anywhere(&mut self, action: &Action) -> Option<Vec<Effect>> {
        let Action::Command(name) = action else { return None };
        match name.as_str() {
            "next-format" => Some(self.next_of(table::VIDEO_FORMAT.info())),
            "next-43mode" => Some(self.next_of(table::VIDEO_43MODE.info())),
            "next-resolution" => Some(self.next_video_mode()),
            "sleep" if self.depth == 0 && (self.layers.is_empty() || self.bar_shown()) => Some(self.show_sleep()),
            _ => None,
        }
    }

    /// The next value of a setting, and it is said.
    fn next_of(&mut self, setting: &'static nn_config::Setting) -> Vec<Effect> {
        let Kind::Choice { values, .. } = &setting.kind else { return Vec::new() };
        let now = self.settings.number_of(setting).unwrap_or(0);
        let at = values.iter().position(|(number, _)| *number == now).map_or(0, |at| (at + 1) % values.len());
        let Some((number, name)) = values.get(at) else { return Vec::new() };
        let mut effects = self.set_number(setting, *number);
        let title = self.text(setting.label.unwrap_or_default()).to_owned();
        let note = DialogScreen::hint(self.skin.clone(), self.size, title, self.text(name));
        effects.extend(self.note(note, SEEN));
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::super::setup::Form;
    use super::*;

    #[test]
    fn functions_are_known() {
        let texts = Texts::built_in("english");
        for (function, name) in FUNCTIONS {
            assert!(function.is_empty() || function.parse::<Action>().is_ok(), "{function}");
            assert!(name.is_empty() || texts.get(name) != name, "{name}");
        }
        for (_, _, function) in OLD {
            assert!(FUNCTIONS.iter().any(|(known, _)| *known == function), "{function}");
        }
    }

    const BLUE: u16 = 401;
    const GAMES: u16 = 417;
    const HELP: u16 = 138;

    fn place(function: &str) -> usize {
        FUNCTIONS.iter().position(|(known, _)| *known == function).unwrap()
    }

    fn press(code: u16) -> Press {
        Press { code, held: false }
    }

    fn command(name: &str) -> Action {
        Action::Command(name.into())
    }

    #[test]
    fn a_key_gets_a_function() {
        let Some(mut s) = super::super::tests::state("bindings") else { return };
        s.show_form(Form::Bindings);
        s.bind_order(BindOrder::Function(place("command screenshot")));
        s.act(Action::Confirm);
        assert!(s.wants_key());
        let effects = s.key_chosen(press(HELP));
        assert!(!s.wants_key());
        assert!(effects.contains(&Effect::Keys("KEY_HELP = command screenshot\n".into())), "{effects:?}");
        assert_eq!(s.profile().action(HELP, false), Some(command("screenshot")));

        // another function takes the key away
        s.bind_order(BindOrder::Wait(place("command epg")));
        s.key_chosen(press(HELP));
        assert_eq!(s.profile().keys_for(&command("screenshot")), [press(GAMES)]);
        s.bind_order(BindOrder::Reset(false));
        s.act(Action::Left);
        s.act(Action::Confirm);
        assert_eq!(s.own_keys(), "");
    }

    #[test]
    fn a_remote_without_colours() {
        let Some(mut s) = super::super::tests::state("bindings-small") else { return };
        s.given_keys = Rc::new(Profile::parse(Profile::INFRARED).unwrap());
        s.take_keys("KEY_GAMES = mute");
        assert!(s.profile().has_colours && s.quick_has_key());
        s.set_number(table::REMOTE_COLOURS.info(), 0);
        assert!(!s.profile().has_colours && !s.quick_has_key());
        // what the viewer has chosen stays
        assert_eq!(s.own_keys(), "KEY_GAMES = mute\n");
        let titles = |s: &State| s.key_lines(None).iter().filter(|(item, _)| item.key.is_some()).count();
        assert_eq!((titles(&s), s.info().keys.len()), (0, 0));
        s.set_number(table::REMOTE_COLOURS.info(), 1);
        assert!(s.profile().has_colours && titles(&s) == 3);
        assert_eq!(s.profile().action(GAMES, false), Some(Action::Mute));
    }

    #[test]
    fn needed_keys_stay() {
        let Some(mut s) = super::super::tests::state("bindings-needed") else { return };
        let ok = s.profile().keys_for(&Action::Confirm)[0];
        s.bind_order(BindOrder::Wait(place("mute")));
        s.key_chosen(ok);
        assert_eq!(s.own_keys(), "");
        let name = nn_ui::keys::name(ok.code);
        s.take_keys(&format!("{name} = mute\nKEY_BLUE = mute"));
        assert_eq!(s.profile().action(ok.code, false), Some(Action::Confirm));
        assert_eq!(s.profile().action(BLUE, false), Some(Action::Mute));
    }

    #[test]
    fn it_does_not_wait_for_ever() {
        let Some(mut s) = super::super::tests::state("bindings-late") else { return };
        s.bind_order(BindOrder::Wait(place("mute")));
        s.end_over(Instant::now() + WAIT);
        assert!(!s.wants_key());
        assert_eq!(s.own_keys(), "");
    }

    #[test]
    fn keys_of_the_old_program() {
        let dir = std::env::temp_dir().join(format!("nn-old-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("neutrino.conf");
        // the first is as it always was, the second is needed, the last one is held
        std::fs::write(&file, "key_sleep=142\nkey_record=352\nkey_screenshot=138\nmpkey.stop=1425\n").unwrap();
        let first = Profile::parse(Profile::INFRARED).unwrap();
        let own = from_old(&Settings::load(&file).unwrap(), &first);
        assert_eq!(own, "KEY_HELP = command screenshot\nhold KEY_BLUE = stop\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn formats_one_after_the_other() {
        let Some(mut s) = super::super::tests::state("bindings-formats") else { return };
        let before = s.settings.get(table::VIDEO_43MODE);
        s.act(command("next-43mode"));
        assert_ne!(s.settings.get(table::VIDEO_43MODE), before);
        assert!(!s.over.is_empty());
        s.act(command("sleep"));
        assert!(matches!(s.layers.last().map(|layer| &layer.content), Some(Content::Choice { .. })));
    }
}
