//! The pages of the web server: its ports, who may use it, and the devices that are paired with the box.

use super::network::{NetOrder, Page, Place};
use super::quick::Order;
use super::remote::day_and_time;
use super::setup::{Does, Form, Line, Takes, Words};
use super::{Content, Effect, Keeps, State};
use crate::webserver::{Invitation, Seen, WebJob};
use nn_ui::{CodeScreen, Colour, MenuItem};
use nn_web::config::Config;

/// Bytes of the fingerprint in one line.
const BYTES: usize = 8;

/// A text of this page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Text {
    Host,
    User,
    Password,
    Trusted,
}

impl Text {
    pub fn name(self) -> &'static str {
        match self {
            Self::Host => "networkmenu.httpd_host",
            Self::User => "networkmenu.httpd_user",
            Self::Password => "networkmenu.httpd_pass",
            Self::Trusted => "networkmenu.httpd_noauth",
        }
    }

    fn of(self, config: &mut Config) -> &mut String {
        match self {
            Self::Host => &mut config.host,
            Self::User => &mut config.user,
            Self::Password => &mut config.password,
            Self::Trusted => &mut config.trusted_client,
        }
    }
}

/// What is wanted on these pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WebOrder {
    Open,
    Pair,
    Devices,
    /// True once the viewer was asked.
    NewCertificate(bool),
    Remove(String, bool),
    RemoveAll,
}

#[derive(Default)]
pub(super) struct Web {
    seen: Option<Seen>,
    edit: Config,
    /// How many layers there were when the page was wanted.
    wanted: Option<usize>,
}

impl Web {
    fn is_edited(&self) -> bool {
        self.seen.as_ref().is_some_and(|seen| seen.config != self.edit)
    }
}

impl State {
    pub(super) fn web_order(&mut self, order: WebOrder) -> Vec<Effect> {
        let ask = |order| Order::Net(NetOrder::Web(order));
        match order {
            WebOrder::Open => {
                self.web.seen = None;
                self.web.wanted = Some(self.layers.len());
                vec![Effect::Web(WebJob::Look)]
            }
            WebOrder::Pair => vec![Effect::Web(WebJob::Pair)],
            WebOrder::Devices => self.show_form(Page::Devices),
            WebOrder::NewCertificate(false) => {
                let text = self.text("web.new_cert_ask").to_owned();
                self.ask(&text, false, ask(WebOrder::NewCertificate(true)))
            }
            WebOrder::NewCertificate(true) => vec![Effect::Web(WebJob::NewCertificate)],
            WebOrder::Remove(id, false) => {
                let text = self.text("networkmenu.httpd_devices_remove").to_owned();
                self.ask(&text, false, ask(WebOrder::Remove(id, true)))
            }
            WebOrder::Remove(id, true) => vec![Effect::Web(WebJob::Remove(id)), Effect::Web(WebJob::Look)],
            WebOrder::RemoveAll => vec![Effect::Web(WebJob::RemoveAll), Effect::Web(WebJob::Look)],
        }
    }

    /// What was typed on the page stays.
    pub fn web_seen(&mut self, seen: Seen) -> Vec<Effect> {
        if !self.web.is_edited() {
            self.web.edit = seen.config.clone();
        }
        self.web.seen = Some(seen);
        // the viewer has gone elsewhere meanwhile
        if self.web.wanted.take() == Some(self.layers.len()) {
            return self.show_form(Page::Web);
        }
        self.renew_net()
    }

    // --- the pages ---

    pub(super) fn web_number(&self, place: Place) -> i64 {
        let config = &self.web.edit;
        match place {
            Place::Port => config.port.into(),
            Place::Https => config.https.into(),
            Place::HttpsPort => config.https_port.into(),
            _ => config.authenticate.into(),
        }
    }

    pub(super) fn set_web_number(&mut self, place: Place, number: i64) {
        let config = &mut self.web.edit;
        match place {
            Place::Port => config.port = number as u16,
            Place::Https => config.https = number != 0,
            Place::HttpsPort => config.https_port = number as u16,
            _ => config.authenticate = number != 0,
        }
    }

    pub(super) fn web_text(&self, text: Text) -> String {
        text.of(&mut self.web.edit.clone()).clone()
    }

    pub(super) fn set_web_text(&mut self, text: Text, words: &str) {
        words.trim().clone_into(text.of(&mut self.web.edit));
    }

    pub(super) fn web_lines(&self) -> Vec<Line> {
        let config = &self.web.edit;
        let number = |name, hint, place, takes, active: bool| {
            let (item, does) = self.value_line(self.named(name, hint), place, takes);
            (MenuItem { disabled: !active, ..item }, does)
        };
        let text = |text: Text, hint, active: bool| {
            let mut item = MenuItem { disabled: !active, ..self.named(text.name(), hint) };
            let words = self.web_text(text);
            item.value = if text == Text::Password { "*".repeat(if words.is_empty() { 0 } else { 6 }) } else { words };
            (item, Does::Write(Words::Web(text)))
        };
        let order = |name, hint, colour, order| self.order_line(name, hint, colour, NetOrder::Web(order));
        let ports = Takes::Number(1, i64::from(u16::MAX));
        let (own, signed_in) = (config.https, config.authenticate);
        vec![
            number("networkmenu.httpd_port", "menu.hint_net_httpd_port", Place::Port, ports.clone(), true),
            text(Text::Host, "menu.hint_net_httpd_host", true),
            number("networkmenu.httpd_https", "menu.hint_net_httpd_https", Place::Https, self.on_off(), true),
            number("networkmenu.httpd_https_port", "menu.hint_net_httpd_https_port", Place::HttpsPort, ports, own),
            (MenuItem::separator(), Does::Nothing),
            order("networkmenu.httpd_pair", "menu.hint_net_httpd_pair", Colour::Red, WebOrder::Pair),
            order("networkmenu.httpd_devices", "menu.hint_net_httpd_devices", Colour::Green, WebOrder::Devices),
            order(
                "networkmenu.httpd_new_cert",
                "menu.hint_net_httpd_new_cert",
                Colour::Yellow,
                WebOrder::NewCertificate(false),
            ),
            (MenuItem::separator(), Does::Nothing),
            number("networkmenu.httpd_auth", "menu.hint_net_httpd_auth", Place::Authenticate, self.on_off(), true),
            text(Text::User, "menu.hint_net_httpd_user", signed_in),
            text(Text::Password, "menu.hint_net_httpd_pass", signed_in),
            text(Text::Trusted, "menu.hint_net_httpd_noauth", signed_in),
        ]
    }

    pub(super) fn device_lines(&self) -> Vec<Line> {
        let devices = self.web.seen.as_ref().map(|seen| &seen.devices[..]).unwrap_or_default();
        if devices.is_empty() {
            let name = self.text("networkmenu.httpd_devices_none");
            return vec![(MenuItem { disabled: true, ..MenuItem::entry(name) }, Does::Nothing)];
        }
        let line = |device: &nn_web::pairing::Device| {
            let item = MenuItem { value: day_and_time(device.last_used), ..MenuItem::entry(device.name.as_str()) };
            (item, Does::Do(Order::Net(NetOrder::Web(WebOrder::Remove(device.id.clone(), false)))))
        };
        let all = "networkmenu.httpd_devices_remove_all";
        let mut lines: Vec<_> = devices.iter().map(line).collect();
        lines.push((MenuItem::separator(), Does::Nothing));
        lines.push(self.order_line(all, all, Colour::Red, NetOrder::Web(WebOrder::RemoveAll)));
        lines
    }

    // --- leaving ---

    pub(super) fn leave_web(&mut self) -> Option<Vec<Effect>> {
        let on_top = self.layers.last().map(|layer| &layer.content);
        if !matches!(on_top, Some(Content::Form { form: Form::Net(Page::Web), .. })) || !self.web.is_edited() {
            return None;
        }
        Some(self.ask_to_keep("networkmenu.apply_settings_now", Keeps::Web))
    }

    /// The answer to that. What is wrong leads back to the page.
    pub(super) fn end_web(&mut self, keep: bool) -> Vec<Effect> {
        let config = self.web.edit.clone();
        if keep && config.https && config.https_port == config.port {
            return self.tell_of("networkmenu.httpd_port_invalid");
        }
        self.web.seen = None;
        let mut effects = self.pop();
        if keep {
            effects.push(Effect::Web(WebJob::Save(Box::new(config))));
        }
        effects
    }

    // --- pairing ---

    pub fn show_invitation(&mut self, invitation: Option<Invitation>) -> Vec<Effect> {
        let Some(Invitation { address, fingerprint }) = invitation else { return self.tell_of("web.no_https") };
        let bytes: Vec<_> = fingerprint.split(':').collect();
        let fingerprint = bytes.chunks(BYTES).map(|line| line.join(":")).collect::<Vec<_>>().join("\n");
        let text = format!(
            "{}\n\n{address}\n\n{}\n\n{}:\n{fingerprint}",
            self.text("networkmenu.httpd_pair_scan"),
            self.text("networkmenu.httpd_pair_hint"),
            self.text("networkmenu.httpd_pair_fingerprint"),
        );
        let title = self.text("networkmenu.httpd_pair").to_owned();
        let mut screen = CodeScreen::new(self.skin.clone(), self.profile.clone(), self.size, title, &address, text);
        screen.set_clock(self.clock());
        let effects = self.push(Content::Code(Box::new(screen)));
        self.stay();
        effects
    }

    /// The code for a device is on the screen; who sees it may pair one.
    pub fn shows_code(&self) -> bool {
        self.layers.iter().any(|layer| matches!(layer.content, Content::Code(_)))
    }

    /// A device has used the code.
    pub fn device_was_paired(&mut self) -> Vec<Effect> {
        self.layers.retain(|layer| !matches!(layer.content, Content::Code(_)));
        self.rearranged = true;
        let mut effects = self.tell_of("networkmenu.httpd_pair_done");
        effects.push(Effect::Web(WebJob::Look));
        effects
    }
}
