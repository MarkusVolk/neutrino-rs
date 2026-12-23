//! What lies over all else: notes that came from outside, and questions only the viewer may see and answer.

use super::quick::Order;
use super::{Effect, State, choice};
use nn_script::Button;
use nn_ui::{Action, DialogScreen, Reply, Screen};
use nn_web::pairing::{ASK_TIME, About, Question};
use nn_web::tv::Message;
use std::time::{Duration, Instant};

/// More of them only bury the screen.
const MOST_NOTES: usize = 5;

/// What the box asks before it goes off by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asks {
    SkipSleep,
    SkipShutdown,
    /// Any answer keeps the box on.
    Idle,
    /// Any key at all, for a function.
    Key,
}

/// What the answer to one of our own questions does.
pub(super) struct Then {
    pub(super) yes: Order,
    pub(super) no: Option<Order>,
    /// Without an answer.
    pub(super) late: Option<Order>,
}

pub(super) struct Over {
    pub(super) screen: DialogScreen,
    /// When it goes by itself.
    until: Option<Instant>,
    /// Thrown away it counts as answered with no.
    question: Option<Question>,
    pub(super) asks: Option<Asks>,
    /// Only the viewer may answer it.
    then: Option<Then>,
    /// Without it the keys go to what lies below.
    pub(super) has_answer: bool,
}

impl Over {
    fn is_note(&self) -> bool {
        !self.is_for_viewer() && self.asks.is_none()
    }

    fn is_for_viewer(&self) -> bool {
        self.question.is_some() || self.then.is_some()
    }

    /// In words, where it has an answer.
    pub(super) fn answers(&self) -> &'static str {
        if matches!(self.asks, Some(Asks::SkipSleep | Asks::SkipShutdown)) { "yes no" } else { "ok" }
    }
}

impl State {
    /// A question for the viewer is on the screen. There is one at most, on top of the notes.
    pub(super) fn has_question(&self) -> bool {
        self.over.last().is_some_and(Over::is_for_viewer)
    }

    /// Asks with No chosen. False if another question is open.
    pub fn ask_viewer(&mut self, question: Question) -> (bool, Vec<Effect>) {
        // nobody sees it behind an application
        if self.has_question() || self.has_page() || self.is_away() {
            return (false, Vec::new());
        }
        let (title, text) = match &question.about {
            About::Pairing { name, client, digits } => {
                let (ask, code) =
                    (self.text("networkmenu.httpd_pair_ask"), self.text("networkmenu.httpd_pair_ask_code"));
                ("networkmenu.httpd_pair", format!("{ask}\n\n{name} ({client})\n\n{code}  {digits}"))
            }
            About::Assistant { name, host } => {
                let consent = self.text("assistant.consent");
                ("assistant_setup.box_server", format!("{name} ({host})\n\n{consent}"))
            }
        };
        let answers = [Button::Yes, Button::No].map(|button| choice(&self.texts, button)).to_vec();
        let screen = self.dialog(self.text(title), &text, answers, 1);
        let until = Some(Instant::now() + Duration::from_secs(ASK_TIME as u64));
        self.over.push(Over { screen, until, question: Some(question), asks: None, then: None, has_answer: true });
        self.rearranged = true;
        (true, self.refresh())
    }

    /// A question of our own that no client may answer, with No chosen. Without an answer nothing is done but what is said for that.
    pub(super) fn ask_only_viewer(&mut self, text: &str, then: Then) -> Vec<Effect> {
        if self.has_question() {
            return Vec::new();
        }
        let answers = [Button::Yes, Button::No].map(|button| choice(&self.texts, button)).to_vec();
        let screen = self.dialog(self.text("messagebox.info"), text, answers, 1);
        let until = Some(Instant::now() + Duration::from_secs(ASK_TIME as u64));
        self.over.push(Over { screen, until, question: None, asks: None, then: Some(then), has_answer: true });
        self.rearranged = true;
        self.refresh()
    }

    /// Asks for a while whether the box is to stay on.
    pub(super) fn ask_over(&mut self, text: &str, asks: Asks, time: Duration) -> Vec<Effect> {
        let (buttons, selected): (&[Button], _) =
            if asks == Asks::Idle { (&[Button::Cancel], 0) } else { (&[Button::Yes, Button::No], 1) };
        let answers = buttons.iter().map(|button| choice(&self.texts, *button)).collect();
        let screen = self.dialog(self.text("messagebox.info"), self.text(text), answers, selected);
        self.over.retain(|over| over.asks != Some(asks));
        let at = self.over.len() - usize::from(self.has_question());
        let until = Some(Instant::now() + time);
        self.over.insert(at, Over { screen, until, question: None, asks: Some(asks), then: None, has_answer: true });
        self.rearranged = true;
        self.refresh()
    }

    /// The next key is for a function. Without one it goes after a while.
    pub(super) fn ask_for_key(&mut self, title: &str, time: Duration) -> Vec<Effect> {
        let screen = DialogScreen::hint(self.skin.clone(), self.size, title.to_owned(), self.text("keychooser.text"));
        self.over.retain(|over| over.asks != Some(Asks::Key));
        let until = Some(Instant::now() + time);
        let asks = Some(Asks::Key);
        self.over.push(Over { screen, until, question: None, asks, then: None, has_answer: false });
        self.rearranged = true;
        self.refresh()
    }

    pub fn wants_key(&self) -> bool {
        self.over.iter().any(|over| over.asks == Some(Asks::Key))
    }

    pub(super) fn has_key(&mut self) {
        self.over.retain(|over| over.asks != Some(Asks::Key));
        self.rearranged = true;
    }

    pub fn show_note(&mut self, message: &Message) -> Vec<Effect> {
        let has_answer = message.popup && !message.silent;
        let answers = if has_answer { vec![choice(&self.texts, Button::Ok)] } else { Vec::new() };
        let screen = self.dialog(self.text("messagebox.info"), &message.text, answers, 0);
        let given = Some(Duration::from_secs(message.timeout.into())).filter(|time| !time.is_zero());
        let usual = if has_answer { self.viewing.message_time } else { self.viewing.hint_time };
        let until = given.or(usual).map(|time| Instant::now() + time);
        self.put_note(Over { screen, until, question: None, asks: None, then: None, has_answer })
    }

    /// Only to look at, for so long.
    pub(super) fn note(&mut self, screen: DialogScreen, time: Duration) -> Vec<Effect> {
        let until = Some(Instant::now() + time);
        self.put_note(Over { screen, until, question: None, asks: None, then: None, has_answer: false })
    }

    fn put_note(&mut self, note: Over) -> Vec<Effect> {
        if self.over.iter().filter(|over| over.is_note()).count() >= MOST_NOTES
            && let Some(at) = self.over.iter().position(Over::is_note)
        {
            self.over.remove(at);
        }
        // never over a question
        let at = self.over.len() - usize::from(self.has_question());
        self.over.insert(at, note);
        self.rearranged = true;
        self.refresh()
    }

    /// None if the key is for what lies below.
    pub(super) fn act_on_over(&mut self, action: &Action) -> Option<Vec<Effect>> {
        let over = self.over.last_mut()?;
        if !over.has_answer && *action != Action::Back {
            return None;
        }
        let yes = match over.screen.on_action(action.clone()) {
            Reply::Handled => return Some(vec![Effect::Draw]),
            Reply::Chosen(at) => at == 0,
            Reply::Close => false,
            _ if !over.has_answer => false,
            _ => return Some(self.act_on_sound(action.clone())),
        };
        let over = self.over.pop()?;
        if let Some(question) = over.question {
            question.answer(yes);
        }
        self.rearranged = true;
        let mut effects = self.refresh();
        if let Some(then) = over.then {
            let order = if yes { Some(then.yes) } else { then.no };
            effects.extend(order.map(|order| self.follow(order, 0)).unwrap_or_default());
        }
        effects.extend(over.asks.map(|asks| self.power_answer(asks, Some(yes))).unwrap_or_default());
        Some(effects)
    }

    pub(super) fn over_until(&self) -> Option<Instant> {
        self.over.iter().filter_map(|over| over.until).min()
    }

    /// Takes away what is over; None if nothing is.
    pub(super) fn end_over(&mut self, now: Instant) -> Option<Vec<Effect>> {
        self.over_until().filter(|until| *until <= now)?;
        let is_over = |over: &mut Over| over.until.is_some_and(|until| until <= now);
        let gone: Vec<Over> = self.over.extract_if(.., is_over).collect();
        self.rearranged = true;
        let mut effects = self.refresh();
        for over in gone {
            effects.extend(over.asks.map(|asks| self.power_answer(asks, None)).unwrap_or_default());
            let late = over.then.and_then(|then| then.late);
            effects.extend(late.map(|order| self.follow(order, 0)).unwrap_or_default());
        }
        Some(effects)
    }
}
