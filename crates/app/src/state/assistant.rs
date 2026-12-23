//! The window of the assistant and the pages of its settings.

use super::quick::Order;
use super::setup::{Does, Form, Line, Place, Words};
use super::{Content, Effect, State};
use crate::assistant::{Job, News};
use crate::network::Hidden;
use crate::webserver::{BoxServer, ServerChange, WebJob};
use nn_assistant::News as Talk;
use nn_config::{Settings, table};
use nn_ui::{Action, Around, CodeScreen, Colour, Command, Details, DetailsScreen, MenuItem, Shortcut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Servers,
    /// One of them.
    Server,
    /// This box as a server for others.
    Box,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Text {
    Question,
    /// Of the server on its page.
    Name,
    Url,
    /// Where this box is reached from outside.
    PublicUrl,
}

impl Text {
    pub fn name(self) -> &'static str {
        match self {
            Self::Question => "assistant.ask",
            Self::Name => "assistant_setup.mcp_name",
            Self::Url => "assistant_setup.url",
            Self::PublicUrl => "assistant_setup.public_url",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssistantOrder {
    Open,
    Servers,
    Server(usize),
    Box,
    /// Only for who is at the TV.
    ShowToken,
    /// True once the viewer was asked.
    NewToken(bool),
    SignOut(bool),
}

/// What it does while the viewer waits.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Doing {
    Listens(u8),
    WritesDown,
    Connects(String),
    Thinks,
    Waits(String),
}

#[derive(Default)]
pub(super) struct Assistant {
    /// All that was said.
    text: String,
    doing: Option<Doing>,
    /// The server on its page.
    slot: usize,
    server: BoxServer,
    /// How many layers there were when the page of the box was wanted.
    wanted: Option<usize>,
}

impl State {
    pub(super) fn assistant_order(&mut self, order: AssistantOrder) -> Vec<Effect> {
        let ask = |order| Order::Assistant(order);
        match order {
            AssistantOrder::Open => self.show_assistant(),
            AssistantOrder::Servers => self.show_form(Form::Assistant(Page::Servers)),
            AssistantOrder::Server(slot) => {
                self.assistant.slot = slot;
                self.show_form(Form::Assistant(Page::Server))
            }
            AssistantOrder::Box => {
                self.assistant.wanted = Some(self.layers.len());
                vec![Effect::Web(WebJob::Serve(None))]
            }
            AssistantOrder::ShowToken => {
                let BoxServer { address, token, .. } = &self.assistant.server;
                let title = self.text("assistant_setup.mcp_token");
                let text = format!("{}:\n{address}\n\n{title}:\n{token}", self.text("assistant_setup.url"));
                let (skin, profile, title) = (self.skin.clone(), self.profile.clone(), title.to_owned());
                let mut screen = CodeScreen::new(skin, profile, self.size, title, token, text);
                screen.set_clock(self.clock());
                self.push(Content::Code(Box::new(screen)))
            }
            AssistantOrder::NewToken(false) => {
                let text = self.text("assistant.new_token_ask").to_owned();
                self.ask(&text, false, ask(AssistantOrder::NewToken(true)))
            }
            AssistantOrder::NewToken(true) => vec![Effect::Web(WebJob::Serve(Some(ServerChange::NewToken)))],
            AssistantOrder::SignOut(false) => {
                let text = format!("{}?", self.text("assistant_setup.revoke"));
                self.ask(&text, false, ask(AssistantOrder::SignOut(true)))
            }
            AssistantOrder::SignOut(true) => {
                let mut effects = vec![Effect::Web(WebJob::Serve(Some(ServerChange::SignOut)))];
                effects.extend(self.tell_of("assistant_setup.revoked"));
                effects
            }
        }
    }

    // --- the window ---

    pub(super) fn show_assistant(&mut self) -> Vec<Effect> {
        let mut screen = DetailsScreen::new(self.skin.clone(), self.profile.clone(), self.size, self.large);
        screen.set_clock(self.clock());
        let command =
            |name: &str, key: &str, colour| Command { colour: Some(colour), ..Command::new(name, self.text(key)) };
        let commands = vec![
            command("ask", "assistant.ask", Colour::Red),
            command("speak", "assistant.speak", Colour::Green),
            command("new", "assistant.new", Colour::Yellow),
            command("settings", "assistant.settings", Colour::Blue),
        ];
        screen.set_commands(self.text("assistant.ask"), self.text("action.options"), commands);
        self.fill_assistant(&mut screen);
        self.push(Content::Assistant(Box::new(screen)))
    }

    fn fill_assistant(&self, screen: &mut DetailsScreen) {
        let Assistant { text, doing, .. } = &self.assistant;
        let text = match text.trim_end() {
            "" => format!("{}\n\n{}", self.text("assistant.hint"), self.text("assistant.help")),
            text => text.to_owned(),
        };
        let does = |key: &str, more: &str| format!("{} {more}", self.text(key)).trim_end().to_owned() + " …";
        let left = match doing {
            None => String::new(),
            Some(Doing::Listens(_)) => does("assistant.listening", ""),
            Some(Doing::WritesDown) => does("assistant.transcribing", ""),
            Some(Doing::Connects(name)) => does("assistant.connecting", name),
            Some(Doing::Thinks) => does("assistant.thinking", ""),
            Some(Doing::Waits(name)) => does("assistant.waiting", name),
        };
        let progress = if let Some(Doing::Listens(level)) = doing { Some(u16::from(*level) * 10) } else { None };
        let around = Around { left, progress, ..Around::default() };
        let is_new = screen.details().text != text;
        let title = self.text("assistant.head").to_owned();
        screen.set(Details { title, summary: String::new(), text, around });
        if is_new && !self.assistant.text.is_empty() {
            screen.show_end();
        }
    }

    pub(super) fn renew_assistant(&mut self) -> Vec<Effect> {
        for at in 0..self.layers.len() {
            // it is there again at once
            let mut content = std::mem::replace(&mut self.layers[at].content, Content::Channels);
            if let Content::Assistant(screen) = &mut content {
                self.fill_assistant(screen);
            }
            self.layers[at].content = content;
        }
        self.redraw()
    }

    fn say(&mut self, text: String) {
        let all = &mut self.assistant.text;
        all.push_str(text.trim_end());
        all.push_str("\n\n");
    }

    pub fn assistant_news(&mut self, news: News) -> Vec<Effect> {
        let aside = |text: &str| format!("({text})");
        match news {
            News::Hears(level) => self.assistant.doing = Some(Doing::Listens(level)),
            News::WritesDown => self.assistant.doing = Some(Doing::WritesDown),
            News::HeardNothing => self.say(aside(self.text("assistant.no_speech"))),
            News::Done => self.assistant.doing = None,
            News::Talk(talk) => match talk {
                Talk::Connecting(name) => self.assistant.doing = Some(Doing::Connects(name)),
                Talk::Thinking => self.assistant.doing = Some(Doing::Thinks),
                Talk::Waiting(name) => self.assistant.doing = Some(Doing::Waits(name)),
                Talk::Asked(text) => self.say(format!("> {text}")),
                Talk::Said(text) => self.say(text),
                Talk::Runs(what) => self.say(format!("   - {what}")),
                Talk::Failed(why) => self.say(aside(&why)),
                Talk::Help => self.say(self.text("assistant.help").to_owned()),
                Talk::NotUnderstood => self.say(self.text("assistant.not_understood").to_owned()),
                Talk::Cancelled => self.say(aside(self.text("assistant.cancelled"))),
                Talk::TooManySteps => self.say(aside(self.text("assistant.too_many_steps"))),
                Talk::Anew => self.assistant.text.clear(),
            },
        }
        self.renew_assistant()
    }

    /// Keys that mean something else there than in other windows.
    pub(super) fn act_in_assistant(&mut self, action: &Action) -> Option<Vec<Effect>> {
        if !matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Assistant(_))) {
            return None;
        }
        match (action, &self.assistant.doing) {
            (Action::Back | Action::Stop, Some(_)) => Some(vec![Effect::Assistant(Job::Stop)]),
            (Action::Confirm, _) => Some(self.assistant_command("ask")),
            (Action::Info, _) => Some(Vec::new()),
            _ => None,
        }
    }

    pub(super) fn assistant_command(&mut self, name: &str) -> Vec<Effect> {
        match (name, &self.assistant.doing) {
            ("ask" | "speak", Some(Doing::Listens(_))) => vec![Effect::Assistant(Job::Enough)],
            ("new", _) => {
                self.assistant.text.clear();
                self.assistant.doing = None;
                let mut effects = vec![Effect::Assistant(Job::Anew)];
                effects.extend(self.renew_assistant());
                effects
            }
            ("settings", _) => self.show_page(&super::pages::ASSISTANT),
            // one question after the other
            (_, Some(_)) => Vec::new(),
            ("ask", None) => self.write(Words::Assistant(Text::Question)),
            ("speak", None) if self.settings.get(table::ASSISTANT_STT_URL).is_empty() => {
                self.tell_of("assistant.no_stt")
            }
            ("speak", None) => {
                self.assistant.doing = Some(Doing::Listens(0));
                let mut effects = vec![Effect::Assistant(Job::Listen)];
                effects.extend(self.renew_assistant());
                effects
            }
            _ => Vec::new(),
        }
    }

    /// Makes room for what is to be shown. False if the window is not there.
    pub fn leave_assistant(&mut self) -> (bool, Vec<Effect>) {
        let is_it = |layer: &super::Layer| matches!(layer.content, Content::Assistant(_));
        let Some(at) = self.layers.iter().position(is_it) else { return (false, Vec::new()) };
        self.layers.truncate(at);
        (true, self.close_menus())
    }

    pub fn return_to_assistant(&mut self) -> Vec<Effect> {
        if self.layers.is_empty() { self.show_assistant() } else { Vec::new() }
    }

    // --- its settings ---

    pub(super) fn assistant_title(&self, page: Page) -> String {
        match page {
            Page::Servers => self.text("assistant_setup.mcp").to_owned(),
            Page::Server => format!("{} {}", self.text("assistant_setup.mcp_server"), self.assistant.slot + 1),
            Page::Box => self.text("assistant_setup.box_server").to_owned(),
        }
    }

    pub(super) fn assistant_lines(&self, page: Page) -> Vec<Line> {
        match page {
            Page::Servers => {
                let server = self.text("assistant_setup.mcp_server");
                let servers = self.settings.mcp_servers().into_iter().enumerate().map(|(at, (name, url))| {
                    let key = Some(Shortcut::Digit(at as u8 + 1));
                    let value = if name.is_empty() { url } else { name };
                    let item = MenuItem { value, key, ..MenuItem::entry(format!("{server} {}", at + 1)) };
                    (item, Does::Do(Order::Assistant(AssistantOrder::Server(at))))
                });
                servers.collect()
            }
            Page::Server => {
                let token = Words::Secret(Settings::mcp_token_key(self.assistant.slot), "assistant_setup.mcp_token");
                vec![
                    self.assistant_text_line(Text::Name, "menu.hint_assistant_mcp_name"),
                    self.assistant_text_line(Text::Url, "menu.hint_assistant_mcp_url"),
                    (self.named("assistant_setup.mcp_token", "menu.hint_assistant_mcp_token"), Does::Write(token)),
                ]
            }
            Page::Box => self.box_server_lines(),
        }
    }

    fn assistant_text_line(&self, text: Text, hint: &str) -> Line {
        let item = MenuItem { value: self.assistant_text(text), ..self.named(text.name(), hint) };
        (item, Does::Write(Words::Assistant(text)))
    }

    fn box_server_lines(&self) -> Vec<Line> {
        let server = &self.assistant.server;
        let told = |name: &str, hint: &str, value: &str| {
            let value = if value.is_empty() { "-" } else { value }.to_owned();
            (MenuItem { value, ..self.named(name, hint) }, Does::Nothing)
        };
        let order = |name: &str, hint: &str, colour, order| {
            let item = MenuItem { key: Some(Shortcut::Colour(colour)), ..self.named(name, hint) };
            (item, Does::Do(Order::Assistant(order)))
        };
        let (item, does) = order(
            "assistant_setup.mcp_token",
            "menu.hint_assistant_box_server_token",
            Colour::Blue,
            AssistantOrder::ShowToken,
        );
        let token = (MenuItem { disabled: server.token.is_empty(), ..item }, does);
        let switch = self.named("assistant_setup.box_server_enabled", "menu.hint_assistant_box_server_enabled");
        vec![
            self.value_line(switch, Place::BoxServer, self.on_off()),
            told("assistant_setup.url", "menu.hint_assistant_box_server_url", &server.address),
            token,
            order("assistant.new_token", "assistant.new_token_hint", Colour::Green, AssistantOrder::NewToken(false)),
            (MenuItem::separator(), Does::Nothing),
            self.assistant_text_line(Text::PublicUrl, "menu.hint_assistant_public_url"),
            told("assistant.clients", "assistant.clients_hint", &server.clients.join(", ")),
            order("assistant_setup.revoke", "menu.hint_assistant_revoke", Colour::Red, AssistantOrder::SignOut(false)),
        ]
    }

    pub fn box_server_seen(&mut self, server: BoxServer) -> Vec<Effect> {
        self.assistant.server = server;
        // the viewer may have gone elsewhere meanwhile
        if self.assistant.wanted.take() == Some(self.layers.len()) {
            return self.show_form(Form::Assistant(Page::Box));
        }
        self.renew_forms(true);
        self.redraw()
    }

    pub(super) fn serves_others(&self) -> bool {
        self.assistant.server.enabled
    }

    pub(super) fn assistant_text(&self, text: Text) -> String {
        let server = || self.settings.mcp_servers().swap_remove(self.assistant.slot);
        match text {
            Text::Question => String::new(),
            Text::Name => server().0,
            Text::Url => server().1,
            Text::PublicUrl => self.assistant.server.public_url.clone(),
        }
    }

    pub(super) fn set_assistant_text(&mut self, text: Text, words: &str) -> Vec<Effect> {
        let words = words.trim();
        let slot = self.assistant.slot;
        let is_address = |starts: &[&str]| words.is_empty() || starts.iter().any(|start| words.starts_with(start));
        let (mut name, mut url) = self.settings.mcp_servers().swap_remove(slot);
        match text {
            Text::Question if words.is_empty() || self.assistant.doing.is_some() => return Vec::new(),
            Text::Question => {
                self.assistant.doing = Some(Doing::Thinks);
                let mut effects = vec![Effect::Assistant(Job::Ask(words.to_owned()))];
                effects.extend(self.renew_assistant());
                return effects;
            }
            Text::PublicUrl if !is_address(&["https://"]) => return self.tell_of("assistant.needs_https"),
            Text::PublicUrl => return vec![Effect::Web(WebJob::Serve(Some(ServerChange::PublicUrl(words.into()))))],
            Text::Url if !is_address(&["http://", "https://"]) => return self.tell_of("assistant.no_address"),
            Text::Name => words.clone_into(&mut name),
            Text::Url => words.clone_into(&mut url),
        }
        self.settings.set_mcp_server(slot, &name, &url);
        self.renew_forms(true);
        let mut effects = vec![Effect::SaveSettings, Effect::Draw];
        if url.is_empty() {
            // a token must not go to whoever is entered next
            effects.push(Effect::Secret(Settings::mcp_token_key(slot), Hidden(String::new())));
        }
        effects
    }
}
