//! Colours from the `.theme` files of the old Neutrino.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::Path;

/// A colour and the seven steps from it towards its text colour.
pub type Ramp = [u32; 8];

/// Shading of a box from top to bottom, as numbered in the theme files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gradient {
    #[default]
    Off,
    LightToDark,
    DarkToLight,
    /// From the colour of the box to that of the menu content, or back.
    ToContent,
    FromContent,
    LightDarkLight,
    DarkLightDark,
}

impl Gradient {
    fn from_number(n: i32) -> Self {
        match n {
            1 => Self::LightToDark,
            2 => Self::DarkToLight,
            3 => Self::ToContent,
            4 => Self::FromContent,
            5 => Self::LightDarkLight,
            6 => Self::DarkLightDark,
            _ => Self::Off,
        }
    }

    /// The colour of each line of a box `height` lines high.
    pub fn lines(self, color: u32, content: u32, height: i32) -> Vec<u32> {
        let n = height.max(0);
        let there_and_back = matches!(self, Self::LightDarkLight | Self::DarkLightDark);
        let steps = if there_and_back { (n + 1) / 2 } else { n };
        let last = (steps - 1).max(1) as f32;
        (0..n)
            .map(|y| if y < steps { y } else { n - 1 - y } as f32 / last)
            .map(|t| match self {
                Self::Off => color,
                Self::LightToDark | Self::LightDarkLight => shade(color, 224.0 - 160.0 * t),
                Self::DarkToLight | Self::DarkLightDark => shade(color, 64.0 + 160.0 * t),
                Self::ToContent => between(color, content, 0.125 + 0.75 * t),
                Self::FromContent => between(content, color, 0.125 + 0.75 * t),
            })
            .collect()
    }
}

fn channels(c: u32, f: impl Fn(u32) -> f32) -> u32 {
    let ch = |s: u32| (f(s).clamp(0.0, 255.0) as u32) << s;
    c & 0xff00_0000 | ch(16) | ch(8) | ch(0)
}

/// The colour at another brightness (HSV value) and three quarters of its saturation.
fn shade(c: u32, value: f32) -> u32 {
    let get = |s: u32| (c >> s & 0xff) as f32;
    let max = get(0).max(get(8)).max(get(16));
    let min = get(0).min(get(8)).min(get(16));
    let grey = max == 0.0 || (max - min) / max <= 0.05;
    channels(c, |s| if grey { value } else { value * (1.0 - 192.0 / 255.0 * (1.0 - get(s) / max)) })
}

fn between(a: u32, b: u32, t: f32) -> u32 {
    let get = |c: u32, s: u32| (c >> s & 0xff) as f32;
    let mixed = |s: u32| get(a, s) + (get(b, s) - get(a, s)) * t;
    channels((mixed(24) as u32) << 24, mixed)
}

/// How a progress bar looks, as numbered in the theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarDesign {
    Off,
    /// Two colours of the theme.
    Mono,
    Matrix,
    VerticalLines,
    HorizontalLines,
    /// From red over yellow to green.
    Colour,
}

impl BarDesign {
    fn from_number(n: i32) -> Self {
        match n {
            -2 => Self::Off,
            -1 => Self::Mono,
            0 => Self::Matrix,
            1 => Self::VerticalLines,
            2 => Self::HorizontalLines,
            _ => Self::Colour,
        }
    }
}

/// The programme that is told from the others by its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coloured {
    #[default]
    None,
    Current,
    Next,
}

impl Coloured {
    fn of(number: i32) -> Self {
        match number {
            1 => Self::Current,
            2 => Self::Next,
            _ => Self::None,
        }
    }
}

/// All colours are ARGB.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub head: Ramp,
    pub head_text: u32,
    pub head_gradient: Gradient,
    pub content: Ramp,
    pub content_text: u32,
    /// Text of the marked row.
    pub content_text_marked: u32,
    pub content_dark: Ramp,
    pub selected: Ramp,
    pub selected_text: u32,
    pub inactive: Ramp,
    pub inactive_text: u32,
    pub foot: Ramp,
    pub foot_text: u32,
    pub foot_gradient: Gradient,
    pub infobar: Ramp,
    pub infobar_text: u32,
    /// Of its line with the logo, which is made for a dark ground, and of the number.
    pub infobar_head: u32,
    pub infobar_head_text: u32,
    pub coloured_event_text: u32,
    /// Which programme has that colour in the channel list and in the infobar.
    pub coloured_in_list: Coloured,
    pub coloured_in_infobar: Coloured,
    /// Programme names in the channel list.
    pub description_text: u32,
    pub clock_text: u32,
    pub shadow: Ramp,
    pub bar: BarDesign,
    pub bar_in_lists: BarDesign,
    pub bar_gradient: bool,
    pub bar_active: u32,
    pub bar_passive: u32,
    /// Shares of red, yellow and green in a coloured bar.
    pub bar_shares: [u32; 3],
    pub bar_inverted: bool,
    pub rounded_corners: bool,
}

impl Theme {
    /// The colour of a programme, `usual` if it is none to be told from the others.
    pub(crate) fn event_ink(&self, which: Coloured, is_next: bool, usual: u32) -> u32 {
        let coloured = if is_next { Coloured::Next } else { Coloured::Current };
        if which == coloured { self.coloured_event_text } else { usual }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::parse("")
    }
}

/// Colours are given in percent, alpha as transparency.
struct Values<G> {
    get: G,
    /// All that was asked for, with what it is or would be.
    seen: RefCell<BTreeMap<String, i32>>,
}

/// The `name=number` lines.
fn lines_of(file: &str) -> HashMap<&str, i32> {
    let lines = file.lines().filter_map(|l| l.split_once('='));
    lines.filter_map(|(k, v)| Some((k.trim(), v.trim().parse().ok()?))).collect()
}

/// The theme all screens draw with. It can change while they are open.
///
/// Each one that was in use stays in memory, a few hundred bytes: a change is the work of a viewer, and the screens
/// need no lock for what they read with every line they draw.
pub struct Current(Cell<&'static Theme>);

impl From<Theme> for Current {
    fn from(theme: Theme) -> Self {
        Self(Cell::new(Box::leak(Box::new(theme))))
    }
}

impl Current {
    pub fn set(&self, theme: Theme) {
        self.0.set(Box::leak(Box::new(theme)));
    }
}

impl std::ops::Deref for Current {
    type Target = Theme;

    fn deref(&self) -> &Theme {
        self.0.get()
    }
}

/// Red, green, blue in percent and the transparency.
type Percent = [i32; 4];

impl<G: Fn(&str) -> Option<i32>> Values<G> {
    fn int(&self, name: &str, default: i32) -> i32 {
        let value = (self.get)(name).unwrap_or(default);
        self.seen.borrow_mut().insert(name.to_owned(), value);
        value
    }

    fn colour(&self, name: &str, default: Percent) -> Percent {
        let parts = ["red", "green", "blue", "alpha"];
        std::array::from_fn(|i| self.int(&format!("{name}_{}", parts[i]), default[i]))
    }
}

fn rgb(p: Percent) -> u32 {
    let ch = |v: i32| (v.clamp(0, 100) * 255 / 100) as u32;
    ch(p[0]) << 16 | ch(p[1]) << 8 | ch(p[2])
}

/// 0 is opaque, 100 invisible.
fn alpha(transparency: i32) -> u32 {
    ((100 - transparency.clamp(0, 100)) * 255 / 100) as u32
}

fn text(p: Percent) -> u32 {
    rgb(p) | 0xff00_0000
}

/// The steps between two colours. The old code loses a little brightness and
/// one step of alpha on the way; kept, so that the colours are the same.
fn ramp(from: u32, to: u32, alpha: u32) -> Ramp {
    std::array::from_fn(|i| {
        let level = i as u32 * (255 / 7);
        let ch = |s: u32| ((to >> s & 0xff) * level + (from >> s & 0xff) * (255 - level)) >> 8 << s;
        alpha.saturating_sub(i as u32) << 24 | ch(16) | ch(8) | ch(0)
    })
}

/// A colour by `less` darker, measured on its brightest channel.
fn darker(c: u32, less: u32) -> u32 {
    let get = |s: u32| c >> s & 0xff;
    let max = get(0).max(get(8)).max(get(16)).max(1);
    let new = max.saturating_sub(less);
    let ch = |s: u32| (get(s) * new / max) << s;
    c & 0xff00_0000 | ch(16) | ch(8) | ch(0)
}

impl Theme {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let bytes = std::fs::read(path)?;
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Never fails: what is missing or no number gets the default.
    pub fn parse(file: &str) -> Self {
        let lines = lines_of(file);
        Self::of(|name| lines.get(name).copied())
    }

    pub fn of(get: impl Fn(&str) -> Option<i32>) -> Self {
        Self::read(&Values { get, seen: RefCell::default() })
    }

    /// All values of a theme file, and those it leaves open.
    pub fn values(file: &str) -> Vec<(String, i32)> {
        let lines = lines_of(file);
        let values = Values { get: |name: &str| lines.get(name).copied(), seen: RefCell::default() };
        Self::read(&values);
        let mut all = values.seen.into_inner();
        all.extend(lines.iter().map(|(name, value)| ((*name).to_owned(), *value)));
        all.into_iter().collect()
    }

    fn read<G: Fn(&str) -> Option<i32>>(v: &Values<G>) -> Self {
        let part = |p: Percent, f: f32, plus: i32| p.map(|c| (c as f32 * f) as i32 + plus);

        // nothing is drawn with it, but it belongs to the look
        v.int("video_dim", 40);
        let head = v.colour("menu_Head", [0, 10, 25, 0]);
        let head_text = v.colour("menu_Head_Text", [95, 70, 0, 0]);
        let content = v.colour("menu_Content", [0, 15, 35, 20]);
        let content_text = v.colour("menu_Content_Text", [100, 100, 100, 0]);
        let selected = v.colour("menu_Content_Selected", [25, 55, 100, 20]);
        let selected_text = v.colour("menu_Content_Selected_Text", [100, 100, 100, 0]);
        let inactive = v.colour("menu_Content_inactive", [0, 15, 35, 20]);
        let inactive_text = v.colour("menu_Content_inactive_Text", [55, 70, 85, 0]);
        let infobar = v.colour("infobar", [0, 14, 35, 20]);
        let infobar_text = v.colour("infobar_Text", [100, 100, 100, 0]);
        let mut foot = part(infobar, 0.4, 14);
        foot[3] = infobar[3];
        let foot = v.colour("menu_Foot", foot);
        let mut foot_text = part(infobar_text, 0.6, 0);
        foot_text[3] = 0;
        let foot_text = v.colour("menu_Foot_Text", foot_text);
        let shadow = v.colour("shadow", [8, 8, 8, 0]);
        let bar = v.int("progressbar_design", 3);
        let content_alpha = alpha(content[3]);
        let fade = |c: Percent, t: Percent| ramp(rgb(c), rgb(t), alpha(c[3]));
        let is_light = |ground: Percent, text: Percent| ground[..3].iter().sum::<i32>() > text[..3].iter().sum();
        let has_dark_head = is_light(infobar, infobar_text) && !is_light(head, head_text);
        let (infobar_head, infobar_head_text) = if has_dark_head { (head, head_text) } else { (infobar, infobar_text) };
        // dark text has to stay readable
        let shade = if is_light(content, content_text) { 0.9 } else { 0.6 };

        Self {
            head: fade(head, head_text),
            head_text: text(head_text),
            head_gradient: Gradient::from_number(v.int("menu_Head_gradient", 0)),
            content: fade(content, content_text),
            content_text: text(content_text),
            content_text_marked: darker(text(content_text), 16),
            content_dark: ramp(rgb(part(content, shade, 0)), rgb(content_text), content_alpha),
            selected: fade(selected, selected_text),
            selected_text: text(selected_text),
            inactive: fade(inactive, inactive_text),
            inactive_text: text(inactive_text),
            foot: fade(foot, foot_text),
            foot_text: text(foot_text),
            foot_gradient: Gradient::from_number(v.int("menu_Foot_gradient", 0)),
            infobar: fade(infobar, infobar_text),
            infobar_text: text(infobar_text),
            infobar_head: fade(infobar_head, infobar_head_text)[0],
            infobar_head_text: text(infobar_head_text),
            coloured_event_text: text(v.colour("colored_events", [95, 70, 0, 0])),
            coloured_in_list: Coloured::of(v.int("colored_events_channellist", 0)),
            coloured_in_infobar: Coloured::of(v.int("colored_events_infobar", 0)),
            description_text: text(v.colour("channellist_Description_Text", content_text)),
            clock_text: text(v.colour("clock_Digit", content_text)),
            shadow: fade(shadow, shadow),
            bar: BarDesign::from_number(bar),
            bar_in_lists: BarDesign::from_number(v.int("progressbar_design_channellist", bar)),
            bar_gradient: v.int("progressbar_gradient", 1) != 0,
            bar_active: rgb(v.colour("progressbar_active", [98, 98, 98, 0])) | content_alpha << 24,
            bar_passive: rgb(v.colour("progressbar_passive", [60, 60, 60, 0])) | content_alpha << 24,
            bar_shares: [("red", 0), ("yellow", 70), ("green", 100)]
                .map(|(n, d)| v.int(&format!("progressbar_timescale_{n}"), d).clamp(0, 100) as u32),
            bar_inverted: v.int("progressbar_timescale_invert", 0) != 0,
            rounded_corners: v.int("rounded_corners", 0) != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_notation() {
        assert_eq!(rgb([100, 50, 0, 0]), 0xff_7f_00);
        assert_eq!(rgb([200, -5, 0, 0]), 0xff_00_00);
        assert_eq!(alpha(0), 255);
        assert_eq!(alpha(20), 204);
        assert_eq!(alpha(100), 0);
    }

    #[test]
    fn values_and_defaults() {
        let t = Theme::parse(
            "menu_Content_Text_red=50\nmenu_Content_Text_green = 0\r\nmenu_Content_Text_blue=0\n\
             rounded_corners=1\nmenu_Head_gradient=1\nnonsense\nmenu_Foot_red=abc\n",
        );
        assert_eq!(t.content_text, 0xff7f_0000);
        assert!(t.rounded_corners);
        assert_eq!(t.head_gradient, Gradient::LightToDark);
        let d = Theme::default();
        assert_eq!(t.foot, d.foot);
        // 14 % of the infobar's zero red, and its alpha
        assert_eq!(d.foot[0] >> 24, 204);
        assert_eq!(d.foot[0] >> 16 & 0xff, (14 * 255 / 100 * 255) >> 8);
        assert_eq!(d.bar_in_lists, BarDesign::Colour);
    }

    #[test]
    fn values_say_the_same_as_the_file() {
        let file = "infobar_red=50\nmenu_Head_gradient_direction=1\n";
        let values = Theme::values(file);
        let get = |name: &str| values.iter().find(|(known, _)| known == name).map(|(_, value)| *value);
        assert_eq!((get("menu_Foot_red"), get("menu_Head_gradient_direction")), (Some(34), Some(1)));
        assert_eq!(Theme::of(get), Theme::parse(file));
        let current = Current::from(Theme::default());
        current.set(Theme::parse(file));
        assert_eq!(*current, Theme::parse(file));
    }

    #[test]
    fn a_light_infobar_gets_the_head_of_a_menu() {
        let of = |ground: i32, text: i32, more: &str| {
            let lines = [("infobar", ground), ("infobar_Text", text)]
                .map(|(name, c)| format!("{name}_red={c}\n{name}_green={c}\n{name}_blue={c}\n"));
            Theme::parse(&(lines.concat() + more))
        };
        let (light, dark) = (of(90, 5, ""), of(5, 90, ""));
        assert_eq!((light.infobar_head, light.infobar_head_text), (light.head[0], light.head_text));
        assert_eq!((dark.infobar_head, dark.infobar_head_text), (dark.infobar[0], dark.infobar_text));
        // one that is light, too, would be no better
        let light = of(90, 5, "menu_Head_red=80\nmenu_Head_green=80\nmenu_Head_blue=80");
        assert_eq!(light.infobar_head, light.infobar[0]);
    }

    #[test]
    fn ramps_run_to_the_text_colour() {
        let r = ramp(0, 0xffffff, 200);
        assert_eq!(r[0], 200 << 24);
        assert!(r.windows(2).all(|w| w[0] & 0xff < w[1] & 0xff));
        assert_eq!(r[7] >> 24, 193);
    }

    #[test]
    fn gradients() {
        let l = Gradient::LightToDark.lines(0xff00_0080, 0, 40);
        assert_eq!(l.len(), 40);
        assert_eq!(l[0] & 0xff, 224);
        assert_eq!(l[39] & 0xff, 64);
        let l = Gradient::LightDarkLight.lines(0xff00_0080, 0, 9);
        assert_eq!(l[0], l[8]);
        assert_eq!(l[4] & 0xff, 64);
        assert_eq!(Gradient::Off.lines(5, 0, 2), [5, 5]);
        assert!(Gradient::DarkToLight.lines(5, 0, 0).is_empty());
        assert_eq!(Gradient::DarkToLight.lines(5, 0, 1).len(), 1);
    }

    #[test]
    fn all_themes_load() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/usr/share/tuxbox/neutrino/themes");
        for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
            if f.extension().is_some_and(|e| e == "theme") {
                assert_ne!(Theme::load(&f).unwrap(), Theme::default(), "{f:?}");
            }
        }
    }
}
