//! The pictures of light on black in the colours of the theme.

use crate::theme::Theme;
use crate::{Image, canvas};
use std::path::Path;

/// Those that take the colours.
const FILES: [&str; 5] = ["start.jpg", "radiomode.jpg", "turntable.jpg", "turntable_arm.png", "turntable_label.png"];
/// So much green belongs to the red of the writing.
const YELLOW: u32 = 174;
/// Blue so dark cannot be seen, and is no part of the sign: the compression has left it.
const HAZE: u32 = 16;
/// The colours of the pictures themselves, as those of a theme are compared with them.
const OWN: [u32; 2] = [0xff_29_ff_48, 0xff_ff_70_00];
/// Two colours are the same up to this sum of their differences.
const ALIKE: u32 = 100;
/// A light is at least so bright, of 255.
const BRIGHT: u32 = 100;
const WHITE: u32 = 0xffff_ffff;
const SILVER: u32 = 0xffa0_a0a0;

/// What becomes of the green, of the yellow and of the blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    orbits: [u32; 3],
    writing: [u32; 3],
    sign: [u32; 3],
}

fn parts(colour: u32) -> [u32; 3] {
    [16, 8, 0].map(|shift| colour >> shift & 0xff)
}

fn differ(a: u32, b: u32) -> u32 {
    parts(a).into_iter().zip(parts(b)).map(|(a, b)| a.abs_diff(b)).sum()
}

/// How bright it looks, of 255.
fn level([r, g, b]: [u32; 3]) -> u32 {
    (r * 77 + g * 150 + b * 29) >> 8
}

/// As light: of a dark colour only the hue counts. Grey is white.
fn light(colour: u32) -> u32 {
    let [r, g, b] = parts(colour);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    if (most - least) * 6 < most.max(48) {
        return WHITE;
    }
    0xff00_0000 | (r * 255 / most) << 16 | (g * 255 / most) << 8 | (b * 255 / most)
}

/// Paler until it is bright enough.
fn bright(colour: u32) -> u32 {
    let paler = |share: u32| canvas::mix(colour, WHITE, share);
    (0..=240).step_by(16).map(paler).find(|colour| level(parts(*colour)) >= BRIGHT).unwrap_or(WHITE)
}

/// What stands beside the colour of the bars where they have only one: that of the windows, or none.
pub fn second(theme: &Theme) -> Option<u32> {
    let [head, selected, window] = [theme.head[0], theme.selected[0], theme.content[0]].map(light);
    if differ(head, selected) >= ALIKE {
        return None;
    }
    if window != WHITE && differ(window, head) >= ALIKE {
        return Some(window);
    }
    Some(if head == WHITE { SILVER } else { WHITE })
}

impl Tint {
    /// None for a theme that has the colours of the pictures.
    pub fn of(theme: &Theme) -> Option<Self> {
        let [orbits, writing] = [theme.head[0], theme.selected[0]].map(light);
        if differ(orbits, OWN[0]) < ALIKE && differ(writing, OWN[1]) < ALIKE {
            return None;
        }
        let (orbits, writing) = match second(theme) {
            Some(second) if orbits == WHITE => (second, writing),
            Some(second) => (orbits, second),
            None => (orbits, writing),
        };
        let (orbits, writing) = (bright(orbits), bright(writing));
        Some(Self::with(orbits, writing))
    }

    fn with(orbits: u32, writing: u32) -> Self {
        let sign = canvas::mix(orbits, WHITE, 90);
        Self { orbits: parts(orbits), writing: parts(writing), sign: parts(sign) }
    }

    /// To be noted beside a picture that has the colours.
    pub fn to_bytes(self) -> [u8; 6] {
        let [[a, b, c], [d, e, f]] = [self.orbits, self.writing];
        [a, b, c, d, e, f].map(|part| part as u8)
    }

    pub fn from_bytes([a, b, c, d, e, f]: [u8; 6]) -> Self {
        Self::with(u32::from_be_bytes([0xff, a, b, c]), u32::from_be_bytes([0xff, d, e, f]))
    }

    pub fn is_for(path: &Path) -> bool {
        path.file_name().is_some_and(|name| FILES.iter().any(|file| name == *file))
    }

    pub fn colour(&self, pixel: u32) -> u32 {
        if pixel & 0xff_ffff == 0 {
            return pixel;
        }
        let [r, g, b] = parts(pixel);
        let white = r.min(g).min(b);
        let (red, blue) = (r - white, (b - white).saturating_sub(HAZE));
        let most = (red * YELLOW) >> 8;
        let yellow = (g - white).min(most);
        let green = g - white - yellow;
        // a pale colour is not to outshine the one it stands for
        let orbits = green.min(level([0, green, 0]) * 255 / level(self.orbits));
        let writing = red.min(level([red, yellow, 0]) * 255 / level(self.writing));
        // the glow is orange: in one colour with the letters it has to be darker, and they stay clean when brighter
        let writing = (writing * (2 * most + 3 * yellow + 1) / (4 * most + 1)).min(red);
        let of = |i: usize| {
            let sum = orbits * self.orbits[i] + writing * self.writing[i] + blue * self.sign[i];
            (white + sum / 255).min(255)
        };
        pixel & 0xff00_0000 | of(0) << 16 | of(1) << 8 | of(2)
    }

    pub fn image(&self, image: &Image) -> Image {
        let pixels = image.pixels().iter().map(|pixel| self.colour(*pixel)).collect();
        Image::new(image.width() as usize, image.height() as usize, pixels)
    }

    /// Of a light on the orbits, from 0 to 1.
    pub(crate) fn orbits(&self) -> [f32; 3] {
        self.orbits.map(|part| part as f32 / 255.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREEN: u32 = 0xff00_a010;
    const YELLOW: u32 = 0xffff_b000;

    fn tint(head: [i32; 3], selected: [i32; 3]) -> Option<Tint> {
        let lines = [("Head", head), ("Content_Selected", selected)]
            .map(|(name, [r, g, b])| format!("menu_{name}_red={r}\nmenu_{name}_green={g}\nmenu_{name}_blue={b}\n"));
        Tint::of(&Theme::parse(&lines.concat()))
    }

    #[test]
    fn its_own_theme_leaves_a_picture_as_it_is() {
        assert_eq!(tint([5, 32, 9], [66, 29, 0]), None);
        assert!(tint([5, 32, 9], [0, 29, 66]).is_some());
    }

    #[test]
    fn a_note_says_it_all() {
        let tint = tint([0, 0, 40], [60, 60, 60]).unwrap();
        assert_eq!(Tint::from_bytes(tint.to_bytes()), tint);
    }

    #[test]
    fn orbits_and_writing_can_be_told_from_each_other_and_from_black() {
        let sum = |colour: u32| parts(colour).iter().sum::<u32>();
        for (head, selected) in [([0, 0, 40], [0, 0, 40]), ([20, 20, 20], [50, 50, 50]), ([0, 0, 0], [0, 0, 9])] {
            let tint = tint(head, selected).unwrap();
            let (orbits, writing) = (tint.colour(GREEN), tint.colour(YELLOW));
            assert!(differ(orbits, writing) > ALIKE && sum(orbits) > 160, "{orbits:08x} {writing:08x}");
        }
    }

    #[test]
    fn the_windows_help_out_where_the_bars_have_one_colour() {
        let parse =
            |head: &str, window: &str| Theme::parse(&format!("{head}\n{window}\nmenu_Content_Selected_blue=27"));
        let head = "menu_Head_red=0\nmenu_Head_green=0\nmenu_Head_blue=28";
        let selected = "menu_Content_Selected_red=0\nmenu_Content_Selected_green=0";
        let cream =
            parse(head, &format!("{selected}\nmenu_Content_red=100\nmenu_Content_green=100\nmenu_Content_blue=70"));
        assert_eq!(second(&cream), Some(light(cream.content[0])));
        let writing = parts(Tint::of(&cream).unwrap().colour(YELLOW));
        assert!(writing[0] == writing[1] && writing[0] > writing[2], "{writing:?}");
        let grey = parse(head, &format!("{selected}\nmenu_Content_red=8\nmenu_Content_green=8\nmenu_Content_blue=9"));
        assert_eq!(second(&grey), Some(WHITE));
    }

    #[test]
    fn a_pale_glow_is_no_brighter_than_the_own_one() {
        let tint = tint([0, 0, 40], [60, 60, 60]).unwrap();
        for pixel in [0xffc8_3200, 0xff40_1000] {
            assert!(level(parts(tint.colour(pixel))) <= level(parts(pixel)));
        }
        assert!(level(parts(tint.colour(YELLOW))) < 240);
    }

    #[test]
    fn black_white_and_what_shines_through_stay() {
        let tint = tint([40, 0, 0], [0, 0, 60]).unwrap();
        for pixel in [0xff00_0000, 0, 0xffff_ffff, 0x80c0_c0c0] {
            assert_eq!(tint.colour(pixel), pixel);
        }
        assert_eq!(tint.colour(0xff00_0010), 0xff00_0000);
        let [red, blue] = [tint.colour(GREEN & 0x7fff_ffff), tint.colour(YELLOW)];
        assert_eq!(red >> 24, 0x7f);
        assert!(parts(red)[0] > parts(red)[2] && parts(blue)[2] > parts(blue)[0]);
    }
}
