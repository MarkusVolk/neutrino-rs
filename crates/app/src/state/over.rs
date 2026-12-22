//! What lies over all else: notes that came from outside, and questions only the viewer may see and answer.

use super::{Effect, State, choice};
use nn_script::Button;
use nn_ui::{Action, DialogScreen, Reply, Screen};
use nn_web::pairing::{ASK_TIME, About, Question};
use nn_web::tv::Message;
use std::time::{Duration, Instant};

/// More of them only bury the screen.
const MOST_NOTES: usize = 5;

pub(super) struct Over {
    pub(super) screen: DialogScreen,
    /// When it goes by itself.
    until: Option<Instant>,
    /// Thrown away it counts as answered with no.
    question: Option<Question>,
    /// Without it the keys go to what lies below.
    pub(super) has_answer: bool,
}

impl State {
    /// A question for the viewer is on the screen. There is one at most, on top of the notes.
    pub(super) fn has_question(&self) -> bool {
        self.over.last().is_some_and(|over| over.question.is_some())
    }

    /// Asks with No chosen. False if another question is open.
    pub fn ask_viewer(&mut self, question: Question) -> (bool, Vec<Effect>) {
        if self.has_question() {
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
        self.over.push(Over { screen, until, question: Some(question), has_answer: true });
        self.rearranged = true;
        (true, self.refresh())
    }

    pub fn show_note(&mut self, message: &Message) -> Vec<Effect> {
        let has_answer = message.popup && !message.silent;
        let answers = if has_answer { vec![choice(&self.texts, Button::Ok)] } else { Vec::new() };
        let screen = self.dialog(self.text("messagebox.info"), &message.text, answers, 0);
        let given = Some(Duration::from_secs(message.timeout.into())).filter(|time| !time.is_zero());
        let until = given.or(self.viewing.message_time).map(|time| Instant::now() + time);
        if self.over.iter().filter(|over| over.question.is_none()).count() >= MOST_NOTES {
            self.over.remove(0);
        }
        // never over a question
        let at = self.over.len() - usize::from(self.has_question());
        self.over.insert(at, Over { screen, until, question: None, has_answer });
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
        if let Some(question) = self.over.pop().and_then(|over| over.question) {
            question.answer(yes);
        }
        self.rearranged = true;
        Some(self.refresh())
    }

    pub(super) fn over_until(&self) -> Option<Instant> {
        self.over.iter().filter_map(|over| over.until).min()
    }

    /// Takes away what is over; None if nothing is.
    pub(super) fn end_over(&mut self, now: Instant) -> Option<Vec<Effect>> {
        self.over_until().filter(|until| *until <= now)?;
        self.over.retain(|over| over.until.is_none_or(|until| until > now));
        self.rearranged = true;
        Some(self.refresh())
    }
}
