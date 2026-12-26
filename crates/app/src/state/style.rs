//! How large texts and windows are, what menus show, and which part of the picture is used.

use super::{Effect, State};
use nn_config::{Int, Kind, Settings, look, table};
use nn_ui::{Canvas, MenuPlace, Rect, Sizes, Skin, Style, Text};
use std::path::PathBuf;

const SIZES: [(Text, Int); 21] = [
    (Text::Menu, table::FONTSIZE_MENU),
    (Text::MenuTitle, table::FONTSIZE_MENU_TITLE),
    (Text::MenuHint, table::FONTSIZE_MENU_HINT),
    (Text::MenuFoot, table::FONTSIZE_MENU_FOOT),
    (Text::Channel, table::FONTSIZE_CHANNELLIST),
    (Text::ChannelNumber, table::FONTSIZE_CHANNELLIST_NUMBER),
    (Text::ChannelEvent, table::FONTSIZE_CHANNELLIST_DESCR),
    (Text::ChannelAbout, table::FONTSIZE_CHANNELLIST_EVENT),
    (Text::Event, table::FONTSIZE_EVENTLIST_ITEMLARGE),
    (Text::EventTime, table::FONTSIZE_EVENTLIST_DATETIME),
    (Text::EventSmall, table::FONTSIZE_EVENTLIST_ITEMSMALL),
    (Text::EventAbout, table::FONTSIZE_EVENTLIST_EVENT),
    (Text::Summary, table::FONTSIZE_EPG_INFO1),
    (Text::Description, table::FONTSIZE_EPG_INFO2),
    (Text::Date, table::FONTSIZE_EPG_DATE),
    (Text::BarNumber, table::FONTSIZE_INFOBAR_NUMBER),
    (Text::BarName, table::FONTSIZE_INFOBAR_CHANNAME),
    (Text::BarInfo, table::FONTSIZE_INFOBAR_INFO),
    (Text::BarSmall, table::FONTSIZE_INFOBAR_SMALL),
    (Text::Message, table::FONTSIZE_MESSAGE_TEXT),
    (Text::Button, table::FONTSIZE_BUTTON_TEXT),
];

/// All of it as the settings have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Chosen {
    style: Style,
    sizes: Sizes,
    zoom: (i32, i32),
    /// None is the one of the program.
    font: Option<PathBuf>,
    /// What is left free at each side, for a picture of 1280x720.
    margins: [i32; 4],
}

impl Chosen {
    pub(super) fn of(settings: &Settings) -> Self {
        let number = |setting: Int| settings.get(setting) as i32;
        let mut sizes = Sizes::default();
        for (text, setting) in SIZES {
            sizes.set(text, settings.get(setting));
        }
        let font = settings.get(table::FONT_FILE);
        let is_own = matches!(table::FONT_FILE.info().kind, Kind::Text { default } if font == default);
        Self {
            style: Style {
                windows: (number(table::WINDOW_WIDTH), number(table::WINDOW_HEIGHT)),
                menus: MenuPlace::from_number(settings.get(table::MENU_POS)),
                hints: settings.get(table::SHOW_MENU_HINTS),
                numbers: settings.get(table::MENU_NUMBERS),
            },
            sizes,
            zoom: (number(table::FONT_SCALING_X), number(table::FONT_SCALING_Y)),
            font: (!is_own && !font.is_empty()).then(|| font.into()),
            margins: [table::MARGIN_LEFT, table::MARGIN_TOP, table::MARGIN_RIGHT, table::MARGIN_BOTTOM].map(number),
        }
    }

    pub(super) fn apply(&self, skin: &Skin) {
        skin.style.set(self.style);
        if let Err(e) = skin.fonts.change(self.font.as_deref()) {
            eprintln!("[font] {}: {e}", self.font.as_deref().unwrap_or("".as_ref()).display());
        }
        skin.fonts.resize(self.sizes, self.zoom);
    }

    /// The part of a picture of this size that is used.
    pub(super) fn area(&self, (w, h): (i32, i32)) -> Rect {
        let [left, top, right, bottom] = self.margins;
        let (x, y) = (left * w / 1280, top * h / 720);
        Rect::new(x, y, w - x - right * w / 1280, h - y - bottom * h / 720)
    }
}

impl State {
    /// The part of the screen that is drawn on. The screensaver leaves nothing of the picture.
    pub fn area(&self) -> Rect {
        if self.is_saving() || self.deck_is_full() {
            return Rect::new(0, 0, self.screen.0, self.screen.1);
        }
        self.chosen.area(self.screen)
    }

    /// How much darker the picture is behind what is drawn, in percent.
    pub fn dim(&self) -> i32 {
        let is_open = !self.over.is_empty() || self.layers.last().is_some_and(|layer| layer.content.darkens());
        if is_open && !self.is_saving() && !self.is_away() { self.settings.get(look::VIDEO_DIM) as i32 } else { 0 }
    }

    /// Takes over what the settings say now; whether that is something else.
    pub(super) fn take_style(&mut self) -> bool {
        let chosen = Chosen::of(&self.settings);
        if chosen == self.chosen {
            return false;
        }
        chosen.apply(&self.skin);
        self.chosen = chosen;
        let area = self.chosen.area(self.screen);
        self.size = (area.w, area.h);
        true
    }

    /// The viewer sees where the picture ends while setting it up.
    pub(super) fn draw_area(&self, canvas: &mut Canvas) {
        let is_open = |layer: &super::Layer| matches!(&layer.content, super::Content::Page { page, .. } if **page == super::pages::AREA);
        if !self.layers.last().is_some_and(is_open) {
            return;
        }
        let (w, h) = self.size;
        let (line, colour) = (h / 180, 0xffff_ffff);
        canvas.fill(Rect::new(0, 0, w, line), colour);
        canvas.fill(Rect::new(0, h - line, w, line), colour);
        canvas.fill(Rect::new(0, 0, line, h), colour);
        canvas.fill(Rect::new(w - line, 0, line, h), colour);
    }

    /// The settings whose keys begin like this get their defaults.
    pub(super) fn reset_sizes(&mut self, group: &str) -> Vec<Effect> {
        for setting in SIZES.map(|(_, setting)| setting.info()) {
            if let (true, Kind::Int { default, .. }) = (setting.key.starts_with(group), &setting.kind) {
                self.settings.set_number(setting, *default);
            }
        }
        self.setting_changed(group)
    }
}

/// The old program has two pairs of corners. The one for cathode ray tubes is left out, also when it is in use.
pub fn import_margins(settings: &mut Settings) {
    let number = |key: &str| settings.file().get(key)?.trim().parse::<i64>().ok();
    if number("screen_StartX_a_0").is_none() || settings.file().contains(table::MARGIN_LEFT.info().key) {
        return;
    }
    let corner = |name: &str| number(&format!("screen_{name}_a_0"));
    let margins = [
        corner("StartX").unwrap_or(0),
        corner("StartY").unwrap_or(0),
        corner("EndX").map_or(0, |end| 1279 - end),
        corner("EndY").map_or(0, |end| 719 - end),
    ];
    let into = [table::MARGIN_LEFT, table::MARGIN_TOP, table::MARGIN_RIGHT, table::MARGIN_BOTTOM];
    for (setting, margin) in into.into_iter().zip(margins) {
        settings.set_number(setting.info(), margin);
    }
}
