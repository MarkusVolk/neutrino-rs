//! Text as DVB sends it (EN 300 468, annex A), with the hints of `encoding.conf` for senders that leave the
//! character table out.

mod freesat;
mod tables;

use std::collections::{HashMap, HashSet};

/// ISO 6937 in the numbering of `encoding.conf`; the others are the parts of ISO 8859.
const ISO6937: u8 = 64;

/// What to assume about a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hint {
    /// Goes before the table named in the text, except for ISO 6937.
    table: Option<u8>,
    /// Accents stand before their letter, as in ISO 6937, whatever the table is.
    accents: bool,
}

/// The hints of `encoding.conf`, by language and by transponder.
#[derive(Clone, Debug, Default)]
pub struct Encodings {
    languages: HashMap<String, u8>,
    /// Stream and network.
    transponders: HashMap<(u16, u16), u8>,
    accents: HashSet<(u16, u16)>,
}

impl Encodings {
    pub fn parse(file: &[u8]) -> Self {
        let mut all = Self::default();
        for line in String::from_utf8_lossy(file).lines().filter(|line| !line.starts_with('#')) {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words[..] {
                [language, name, ..] if part(name).is_some() => {
                    all.languages.extend(part(name).map(|n| (language.to_lowercase(), n)));
                }
                [stream, network, ref rest @ ..] => {
                    let (Some(stream), Some(network)) = (number(stream), number(network)) else { continue };
                    let named = rest.first().and_then(|name| part(name).or((*name == "ISO6937").then_some(ISO6937)));
                    match named {
                        Some(table) => all.transponders.insert((stream, network), table).is_none(),
                        None => all.accents.insert((stream, network)),
                    };
                }
                _ => {}
            }
        }
        all
    }

    pub fn hint(&self, stream: u16, network: u16, language: &str) -> Hint {
        let place = (stream, network);
        Hint {
            table: self.transponders.get(&place).or_else(|| self.languages.get(language)).copied(),
            accents: self.accents.contains(&place),
        }
    }
}

fn part(name: &str) -> Option<u8> {
    name.strip_prefix("ISO8859-")?.parse().ok().filter(|&n| n != 0)
}

fn number(word: &str) -> Option<u16> {
    match word.strip_prefix("0x") {
        Some(hex) => u16::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

pub fn decode(data: &[u8], hint: Hint) -> String {
    let mut out = Vec::new();
    append(&mut out, data, hint);
    finish(out)
}

/// Bytes instead of a string, because a long text comes in pieces that may cut a UTF-8 character in two.
pub fn append(out: &mut Vec<u8>, data: &[u8], hint: Hint) {
    let mut named = None;
    let rest = match data {
        [] | [0x10, _] | [0x10] => return,
        [n @ 0x01..=0x0b, rest @ ..] => {
            named = Some(n + 4);
            rest
        }
        [0x10, high, low, rest @ ..] => {
            named = u8::try_from(u16::from_be_bytes([*high, *low])).ok();
            rest
        }
        [0x11, rest @ ..] => {
            let (pairs, _) = rest.as_chunks::<2>();
            let units = pairs.iter().map(|&pair| u16::from_be_bytes(pair));
            char::decode_utf16(units).for_each(|c| push(out, c.unwrap_or(char::REPLACEMENT_CHARACTER)));
            return;
        }
        [0x15, rest @ ..] => return out.extend(rest),
        [0x1f, rest @ ..] => return freesat(out, rest),
        // reserved, or an Asian table that is not known here
        [0x00..=0x1f, rest @ ..] => rest,
        _ => data,
    };
    let table = match hint.table {
        Some(ISO6937) => named.unwrap_or(ISO6937),
        Some(table) => table,
        None => named.unwrap_or(1),
    };
    let letters = if table == ISO6937 { Some(&tables::ISO6937) } else { tables::iso8859(table) };
    let accents = hint.accents || table == ISO6937;
    let mut rest = rest;
    while let [byte, next @ ..] = rest {
        rest = next;
        if let (true, [letter, after @ ..]) = (accents, next)
            && let Some(c) = accented(*byte, *letter)
        {
            push(out, c);
            rest = after;
            continue;
        }
        let c = match (byte, letters) {
            // in the Cyrillic texts of some senders the line break stands between words
            (0x8a, _) if table == 5 => ' ',
            (0xa0.., Some(letters)) => match char::from_u32(letters[usize::from(byte - 0xa0)].into()) {
                Some('\0') | None => continue,
                Some(c) => c,
            },
            _ => char::from(*byte),
        };
        push(out, c);
    }
}

/// Takes the control codes out of a text that `append` has put together.
pub fn finish(text: Vec<u8>) -> String {
    let text = String::from_utf8(text).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    if !text.contains(is_control) {
        return text;
    }
    let mut out = Vec::with_capacity(text.len());
    text.chars().for_each(|c| push(&mut out, c));
    String::from_utf8(out).unwrap_or_default()
}

/// Emphasis on and off and the like; two-byte tables have the codes in the private area.
fn is_control(c: char) -> bool {
    matches!(c, '\0' | '\u{80}'..='\u{9f}' | '\u{e080}'..='\u{e09f}')
}

fn push(out: &mut Vec<u8>, c: char) {
    let c = match c {
        '\u{8a}' | '\u{e08a}' => '\n',
        c if is_control(c) => return,
        c => c,
    };
    out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
}

fn accented(accent: u8, letter: u8) -> Option<char> {
    let mut pairs = tables::ACCENTS.get(usize::from(accent.checked_sub(0xc0)?))?.chars();
    while let (Some(plain), Some(accented)) = (pairs.next(), pairs.next()) {
        if plain == char::from(letter) {
            return Some(accented);
        }
    }
    None
}

/// Freesat packs its texts: each letter has a Huffman code that depends on the letter before it.
fn freesat(out: &mut Vec<u8>, data: &[u8]) {
    const STOP: u8 = 0;
    const ESCAPE: u8 = 1;
    let (table, data) = match data {
        [1, data @ ..] => (freesat::TABLE1, data),
        [2, data @ ..] => (freesat::TABLE2, data),
        _ => return,
    };
    let bits = data.len() * 8;
    let bit = |at: usize| data.get(at / 8).map_or(0, |byte| u32::from(byte >> (7 - at % 8) & 1));
    let (mut at, mut last) = (0, STOP);
    while at < bits {
        if last == ESCAPE {
            // plain letters up to the first one of ASCII
            let plain = (0..8).fold(0, |code, i| code << 1 | bit(at + i)) as u8;
            at += 8;
            if plain < 0x80 {
                last = plain;
            }
            if plain != STOP {
                out.push(plain);
            }
        } else {
            let follow = table.iter().find(|(letter, _)| *letter == last).map_or(&[][..], |(_, codes)| codes);
            let found = follow.iter().find(|&&entry| {
                let code = entry >> 7;
                let length = code.ilog2() as usize;
                (0..length).fold(1, |read, i| read << 1 | bit(at + i)) == code
            });
            let Some(entry) = found else { return out.extend(b"...") };
            at += (entry >> 7).ilog2() as usize;
            last = (entry & 0x7f) as u8;
            if last > ESCAPE {
                out.push(last);
            }
        }
        if last == STOP {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(data: &[u8]) -> String {
        decode(data, Hint::default())
    }

    #[test]
    fn character_tables() {
        assert_eq!(plain(b"Gr\xfc\xdfe"), "Grüße");
        assert_eq!(plain(b"\x05\xfd\xfe"), "ış");
        assert_eq!(plain(b"\x01\xbf\xe0"), "Пр");
        assert_eq!(plain(b"\x10\x00\x02\xb1\xf8"), "ąř");
        assert_eq!(plain(b"\x10\x00\x0f\xa4"), "€");
        assert_eq!(plain(b"\x11\x20\xac\x00A\x00"), "€A");
        assert_eq!(plain(b"\x15\xe2\x82\xac"), "€");
        // a gap in the table, a reserved code, tables that do not exist, cut codes
        assert_eq!(plain(b"\x10\x00\x03a\xa5b"), "ab");
        assert_eq!(plain(b"\x0da\xe4"), "aä");
        assert_eq!(plain(b"\x10\x00\x0c\xe4") + &plain(b"\x10\x7f\x00\xe4"), "ää");
        assert_eq!(plain(b"\x10\x00") + &plain(b"") + &plain(b"\x11a"), "");
    }

    #[test]
    fn control_codes() {
        assert_eq!(plain(b"\x86a\x87\x8ab\x80"), "a\nb");
        assert_eq!(plain(b"\x01\xbf\x8a\xbf"), "П П");
        assert_eq!(plain(b"\x15a\xee\x82\x8ab\xee\x82\x86\xc2\x8a"), "a\nb\n");
        assert_eq!(plain(b"\x11\x00a\xe0\x8a\x00\x8a\x00\x86"), "a\n\n");
        assert_eq!(plain(b"a\0b"), "ab");
    }

    #[test]
    fn pieces_may_cut_a_character() {
        let mut text = Vec::new();
        append(&mut text, b"\x15a\xe2\x82", Hint::default());
        append(&mut text, b"\x15\xacb", Hint::default());
        assert_eq!(finish(text), "a€b");
        assert_eq!(plain(b"\x15\xff!"), "\u{fffd}!");
    }

    #[test]
    fn hints_of_the_file() {
        let path = "../../tests/data/files/encoding.conf";
        let all = Encodings::parse(&std::fs::read(path).unwrap());
        assert_eq!(all.hint(1, 1, "xyz"), Hint { table: Some(9), accents: false });
        assert_eq!(all.hint(0x101, 0x22bf, "xyz"), Hint { table: Some(2), accents: false });
        assert_eq!(all.hint(1078, 1, ""), Hint { table: Some(ISO6937), accents: false });
        assert_eq!(all.hint(0xc82, 3, ""), Hint { table: None, accents: true });
        assert_eq!((all.languages.len(), all.transponders.len(), all.accents.len()), (1, 2, 1));
    }

    #[test]
    fn hints_and_the_table_in_the_text() {
        let latin2 = Hint { table: Some(2), accents: false };
        assert_eq!(decode(b"\xb1", latin2), "ą");
        assert_eq!(decode(b"\x05\xb1", latin2), "ą");
        let iso6937 = Hint { table: Some(ISO6937), accents: false };
        assert_eq!(decode(b"\xc8u\xcfc\xa4\xc1x\xfb", iso6937), "üč€xß");
        assert_eq!(decode(b"\x05\xfd", iso6937), "ı");
        let accents = Hint { table: None, accents: true };
        assert_eq!(decode(b"\xcfc\xe4\xc2", accents), "čäÂ");
    }

    /// The bits of a text, by the tables.
    fn pack(table: freesat::Follow, text: &[u8]) -> Vec<u8> {
        let (mut bits, mut last) = (String::new(), 0);
        for &letter in text.iter().chain(&[0]) {
            let codes = table.iter().find(|entry| entry.0 == last).unwrap().1;
            let code = codes.iter().find(|&&entry| (entry & 0x7f) as u8 == letter).unwrap() >> 7;
            bits += &format!("{code:b}")[1..];
            last = letter;
        }
        bits.as_bytes()
            .chunks(8)
            .map(|byte| u8::from_str_radix(&format!("{:0<8}", std::str::from_utf8(byte).unwrap()), 2).unwrap())
            .collect()
    }

    #[test]
    fn freesat_texts() {
        assert_eq!(plain(&[&[0x1f, 1][..], &pack(freesat::TABLE1, b"The News")].concat()), "The News");
        assert_eq!(plain(&[&[0x1f, 2][..], &pack(freesat::TABLE2, b"The first part.")].concat()), "The first part.");
        assert_eq!(plain(&[0x1f, 9, 1, 2]) + &plain(&[0x1f]) + &plain(&[0x1f, 1]), "");
        // whatever comes, it ends
        for seed in 0..=255u8 {
            let noise: Vec<u8> = (0..64u8).map(|i| seed.wrapping_mul(i).wrapping_add(i)).collect();
            plain(&[&[0x1f, 1 + seed % 2][..], &noise].concat());
        }
    }
}
