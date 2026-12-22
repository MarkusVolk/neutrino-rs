use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

/// Those of foot, as the old program had them.
const BASE: [u32; 16] = [
    0x242424, 0xf62b5a, 0x47b413, 0xe3c401, 0x24acd4, 0xf2affd, 0x13c299, 0xe6e6e6, 0x616161, 0xff4d51, 0x35d450,
    0xe9e836, 0x5dc5f8, 0xfeabf2, 0x24dfc4, 0xffffff,
];
pub const GROUND: u32 = 0xff24_2424;
const TEXT: u32 = 0xffff_ffff;

/// Two thirds of it.
fn dimmed(colour: u32) -> u32 {
    let part = |shift: u32| ((colour >> shift & 0xff) * 2 / 3) << shift;
    0xff00_0000 | part(16) | part(8) | part(0)
}

fn rgb(c: Rgb) -> u32 {
    0xff00_0000 | u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)
}

/// By the numbers of the parser: the 256 of xterm, then the named ones.
pub fn known(index: usize) -> u32 {
    let level = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u32 };
    0xff00_0000
        | match index {
            0..=15 => BASE[index],
            16..=231 => {
                let n = index - 16;
                level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6)
            }
            232..=255 => (8 + 10 * (index as u32 - 232)) * 0x01_0101,
            _ if index == NamedColor::Background as usize => GROUND,
            _ if index >= NamedColor::DimBlack as usize && index <= NamedColor::DimWhite as usize => {
                dimmed(BASE[index - NamedColor::DimBlack as usize])
            }
            _ if index == NamedColor::DimForeground as usize => dimmed(TEXT),
            _ => TEXT,
        }
}

fn found(colour: Color, bold: bool, set: &Colors) -> u32 {
    let index = match colour {
        Color::Spec(c) => return rgb(c),
        Color::Indexed(n) => usize::from(n),
        Color::Named(name) => name as usize,
    };
    let index = if bold && index < 8 { index + 8 } else { index };
    set[index].map_or_else(|| known(index), rgb)
}

/// Text and ground of a cell.
pub fn of_cell(text: Color, ground: Color, flags: Flags, set: &Colors) -> (u32, u32) {
    let mut text = found(text, flags.contains(Flags::BOLD), set);
    let ground = found(ground, false, set);
    if flags.contains(Flags::DIM) {
        text = dimmed(text);
    }
    if flags.contains(Flags::HIDDEN) {
        text = ground;
    }
    if flags.contains(Flags::INVERSE) { (ground, text) } else { (text, ground) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(known(1), 0xfff6_2b5a);
        assert_eq!(known(16), 0xff00_0000);
        assert_eq!(known(231), 0xffff_ffff);
        assert_eq!(known(196), 0xffff_0000);
        assert_eq!(known(255), 0xffee_eeee);
        assert_eq!(known(NamedColor::Background as usize), GROUND);
        assert_eq!(known(NamedColor::DimWhite as usize), 0xff99_9999);
    }
}
