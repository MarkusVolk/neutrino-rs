//! What the viewer has chosen for the looks besides the colours: how large texts and windows are, and what menus show.

/// Kinds of texts, each with a size of its own in lines of a picture with 720.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    Menu,
    MenuTitle,
    MenuHint,
    MenuFoot,
    Channel,
    ChannelNumber,
    /// The programme beside the name of the channel.
    ChannelEvent,
    /// What is told about the marked channel.
    ChannelAbout,
    Event,
    EventTime,
    EventSmall,
    EventAbout,
    Summary,
    Description,
    Date,
    BarNumber,
    BarName,
    BarInfo,
    BarSmall,
    Message,
    Button,
}

const COUNT: usize = Text::Button as usize + 1;

/// The size of each kind, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes([u16; COUNT]);

impl Default for Sizes {
    fn default() -> Self {
        Self([20, 30, 16, 14, 20, 14, 20, 17, 20, 16, 14, 17, 17, 17, 15, 50, 30, 20, 14, 20, 14])
    }
}

impl Sizes {
    pub fn set(&mut self, text: Text, size: i64) {
        self.0[text as usize] = size.clamp(6, 200) as u16;
    }

    pub fn of(&self, text: Text) -> i32 {
        self.0[text as usize].into()
    }
}

/// Where menus are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuPlace {
    #[default]
    Middle,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl MenuPlace {
    /// By the number in the settings.
    pub fn from_number(number: i64) -> Self {
        match number {
            1 => Self::TopLeft,
            2 => Self::TopRight,
            3 => Self::BottomLeft,
            4 => Self::BottomRight,
            _ => Self::Middle,
        }
    }

    /// The left upper corner of a box with this size, which keeps off the edges.
    pub(crate) fn of(self, size: (i32, i32), room: (i32, i32), edge: (i32, i32)) -> (i32, i32) {
        let (right, bottom) = (room.0 - size.0 - edge.0, room.1 - size.1 - edge.1);
        match self {
            Self::Middle => ((room.0 - size.0) / 2, (room.1 - size.1) / 2),
            Self::TopLeft => (edge.0.min(right.max(0)), edge.1.min(bottom.max(0))),
            Self::TopRight => (right.max(0), edge.1.min(bottom.max(0))),
            Self::BottomLeft => (edge.0.min(right.max(0)), bottom.max(0)),
            Self::BottomRight => (right.max(0), bottom.max(0)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Width and height of the large windows, in percent of the picture.
    pub windows: (i32, i32),
    pub menus: MenuPlace,
    pub hints: bool,
    /// Digits before the entries of menus.
    pub numbers: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self { windows: (100, 100), menus: MenuPlace::Middle, hints: true, numbers: true }
    }
}
