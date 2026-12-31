//! What all screens share.

use crate::{Action, Canvas, Colour, Fonts, Icons, Pictures};

/// What became of an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Not meant for this screen; the caller may use it.
    Ignored,
    Handled,
    Close,
    /// The entry with this index was chosen.
    Chosen(usize),
    /// Show the commands of the screen in a menu.
    Options,
    /// Run the command of this name.
    Run(String),
}

/// A screen draws only what changed since it last drew, so it has to be given
/// the same picture again; after anything else was drawn there, `invalidate`.
pub trait Screen {
    fn on_action(&mut self, action: Action) -> Reply;
    fn draw(&mut self, canvas: &mut Canvas);
    fn invalidate(&mut self);

    /// Screens below this one are not shown. A screen that does not cover them
    /// draws its changes clear of its round corners, as only a full drawing
    /// from the bottom up has the right ground for those.
    fn covers(&self) -> bool {
        false
    }
}

/// Something a screen can do besides moving and choosing. Screens name their
/// commands; which key brings one is the profile's business.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    /// As shown, in the language of the viewer.
    pub label: String,
    /// The coloured key it would like where there are any.
    pub colour: Option<Colour>,
}

impl Command {
    pub fn new(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self { name: name.into(), label: label.into(), colour: None }
    }

    pub fn on(mut self, colour: Colour) -> Self {
        self.colour = Some(colour);
        self
    }

    /// The command goes by this name or colour.
    pub fn answers_to(&self, name: &str) -> bool {
        self.name == name || self.colour.is_some_and(|c| c.name() == name)
    }
}

/// What screens draw with; shared by all of them.
pub struct Skin {
    pub theme: crate::theme::Current,
    pub fonts: Fonts,
    pub icons: Icons,
    pub pictures: Pictures,
    /// Screens take it when they are made.
    pub style: std::cell::Cell<crate::Style>,
    /// The colon of the clocks blinks; now it is away.
    pub colon_off: std::cell::Cell<bool>,
}

impl Skin {
    /// After a change of the theme.
    pub fn take_inks(&self) {
        let t = &self.theme;
        self.pictures.set_tint(crate::Tint::of(t));
        let [content, selected] = [t.content[0], t.selected[0]].map(|colour| colour | 0xff00_0000);
        // seen on both, and the knob in the colour of the text on it
        let switch = crate::canvas::mix(content, selected, 160);
        let inactive_switch = crate::canvas::mix(content, selected, 70);
        self.icons.set_inks(crate::Inks { text: t.content_text, inactive: t.inactive_text, switch, inactive_switch });
    }

    /// The face for a kind of text on a picture of this height.
    pub(crate) fn face(&self, height: i32, text: crate::Text, bold: bool) -> std::rc::Rc<crate::Face> {
        let size = crate::window::Scale(height).px(self.fonts.size_of(text));
        self.fonts.face(size, bold)
    }
}
