//! What the theme files have. In the settings they are all there from the first start on, as plugins read them there.

use crate::{Choice, Int, Kind, Setting};

pub const THEME_NAME: &str = "theme_name";
/// Without it the settings have no theme yet.
pub const FIRST: &str = "menu_Head_red";

/// Red, green, blue and how much shines through, in percent.
pub struct Colour(pub [&'static Setting; 4]);

macro_rules! part {
    ($key:expr, $label:literal) => {
        &Setting { key: $key, label: Some($label), kind: Kind::Int { default: 0, min: 0, max: 100 } }
    };
}

macro_rules! colours {
    ($($name:ident = $key:literal;)*) => {
        $(pub const $name: Colour = Colour([
            part!(concat!($key, "_red"), "colorchooser.red"),
            part!(concat!($key, "_green"), "colorchooser.green"),
            part!(concat!($key, "_blue"), "colorchooser.blue"),
            part!(concat!($key, "_alpha"), "colorchooser.alpha"),
        ]);)*
    };
}

colours! {
    HEAD = "menu_Head";
    HEAD_TEXT = "menu_Head_Text";
    CONTENT = "menu_Content";
    CONTENT_TEXT = "menu_Content_Text";
    INACTIVE = "menu_Content_inactive";
    INACTIVE_TEXT = "menu_Content_inactive_Text";
    SELECTED = "menu_Content_Selected";
    SELECTED_TEXT = "menu_Content_Selected_Text";
    FOOT = "menu_Foot";
    FOOT_TEXT = "menu_Foot_Text";
    INFOBAR = "infobar";
    INFOBAR_TEXT = "infobar_Text";
    DESCRIPTION = "channellist_Description_Text";
    EVENTS = "colored_events";
    CLOCK = "clock_Digit";
    SHADOW = "shadow";
    BAR_ACTIVE = "progressbar_active";
    BAR_PASSIVE = "progressbar_passive";
}

const GRADIENTS: &[(i64, &str)] = &[
    (0, "options.off"),
    (3, "color.gradient_a2b"),
    (4, "color.gradient_b2a"),
    (1, "color.gradient_l2d"),
    (2, "color.gradient_d2l"),
    (5, "color.gradient_ldl"),
    (6, "color.gradient_dld"),
];

const fn gradient(key: &'static str) -> Setting {
    Setting { key, label: Some("color.gradient"), kind: Kind::Choice { default: 0, values: GRADIENTS } }
}

pub const HEAD_GRADIENT: Choice = Choice(&gradient("menu_Head_gradient"));
pub const FOOT_GRADIENT: Choice = Choice(&gradient("menu_Foot_gradient"));

pub const BAR_DESIGN: Choice = Choice(&Setting {
    key: "progressbar_design",
    label: Some("miscsettings.progressbar_design_long"),
    kind: Kind::Choice {
        default: 3,
        values: &[
            (-1, "miscsettings.progressbar_design_4"),
            (0, "miscsettings.progressbar_design_0"),
            (1, "miscsettings.progressbar_design_1"),
            (2, "miscsettings.progressbar_design_2"),
            (3, "miscsettings.progressbar_design_3"),
        ],
    },
});

pub const BAR_DESIGN_LISTS: Choice = Choice(&Setting {
    key: "progressbar_design_channellist",
    label: Some("channellist.extended"),
    kind: Kind::Choice {
        default: 3,
        values: &[
            (-2, "options.off"),
            (-1, "miscsettings.progressbar_design_4"),
            (0, "miscsettings.progressbar_design_0"),
            (1, "miscsettings.progressbar_design_1"),
            (2, "miscsettings.progressbar_design_2"),
            (3, "miscsettings.progressbar_design_3"),
        ],
    },
});

const fn share(key: &'static str, label: &'static str, default: i64) -> Setting {
    Setting { key, label: Some(label), kind: Kind::Int { default, min: 0, max: 100 } }
}

pub const BAR_RED: Int = Int(&share("progressbar_timescale_red", "miscsettings.progressbar_timescale_red", 0));
pub const BAR_YELLOW: Int =
    Int(&share("progressbar_timescale_yellow", "miscsettings.progressbar_timescale_yellow", 70));
pub const BAR_GREEN: Int = Int(&share("progressbar_timescale_green", "miscsettings.progressbar_timescale_green", 100));

pub const BAR_INVERTED: Choice = Choice(&Setting {
    key: "progressbar_timescale_invert",
    label: Some("miscsettings.progressbar_timescale_invert"),
    kind: Kind::Choice {
        default: 0,
        values: &[
            (0, "miscsettings.progressbar_timescale_red_green"),
            (1, "miscsettings.progressbar_timescale_green_red"),
        ],
    },
});

const fn switch(
    key: &'static str,
    label: &'static str,
    default: i64,
    values: &'static [(i64, &'static str)],
) -> Setting {
    Setting { key, label: Some(label), kind: Kind::Choice { default, values } }
}

// numbers, not words, as the theme files have them
pub const BAR_GRADIENT: Choice = Choice(&switch(
    "progressbar_gradient",
    "miscsettings.progressbar_gradient",
    1,
    &[(0, "options.off"), (1, "options.on")],
));
pub const ROUND: Choice = Choice(&switch(
    "rounded_corners",
    "extra.rounded_corners",
    0,
    &[(0, "extra.rounded_corners_off"), (1, "extra.rounded_corners_on")],
));

/// How much darker the picture is behind a menu, in percent.
pub const VIDEO_DIM: Int = Int(&Setting {
    key: "video_dim",
    label: Some("colormenu.video_dim"),
    kind: Kind::Int { default: 40, min: 0, max: 80 },
});

const COLOURED: &[(i64, &str)] =
    &[(0, "miscsettings.colored_events_0"), (1, "miscsettings.colored_events_1"), (2, "miscsettings.colored_events_2")];
pub const EVENTS_IN_LIST: Choice =
    Choice(&switch("colored_events_channellist", "miscsettings.colored_events_channellist", 0, COLOURED));
pub const EVENTS_IN_INFOBAR: Choice =
    Choice(&switch("colored_events_infobar", "miscsettings.colored_events_infobar", 0, COLOURED));

/// Whether a theme has something to say about it.
pub fn is_of_theme(key: &str) -> bool {
    const STARTS: [&str; 10] = [
        "theme_name",
        "menu_",
        "infobar_",
        "channellist_Description",
        "colored_events",
        "clock_Digit",
        "shadow_",
        "progressbar_",
        "rounded_corners",
        "video_dim",
    ];
    STARTS.iter().any(|start| key.starts_with(start))
}
