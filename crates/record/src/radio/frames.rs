//! Where the pieces of a sound stream begin, so that it can be cut between them.

use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mpeg,
    Aac,
    /// Each song is a stream of its own and carries its name.
    Ogg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Whole {
        bytes: usize,
        length: Duration,
        /// Another stream begins here.
        begins: bool,
    },
    /// The rest is still to come.
    More,
    /// None begins here.
    Nothing,
}

impl Kind {
    pub fn ending(self) -> &'static str {
        match self {
            Self::Mpeg => ".mp3",
            Self::Aac => ".aac",
            Self::Ogg => ".ogg",
        }
    }

    pub fn frame(self, data: &[u8]) -> Frame {
        let read = match self {
            Self::Mpeg => mpeg,
            Self::Aac => aac,
            Self::Ogg => ogg,
        };
        match read(data) {
            Frame::Whole { bytes, .. } if bytes > data.len() => Frame::More,
            frame => frame,
        }
    }
}

fn lasts(samples: u32, rate: u32) -> Duration {
    Duration::from_secs(samples.into()) / rate
}

fn mpeg(data: &[u8]) -> Frame {
    const FIRST_III: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const FIRST_II: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
    const SECOND: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let &[sync, about, rates, _, ..] = data else { return Frame::More };
    if sync != 0xff || about & 0xe0 != 0xe0 {
        return Frame::Nothing;
    }
    let is_third = match (about >> 1) & 3 {
        1 => true,
        2 => false,
        _ => return Frame::Nothing,
    };
    let (rates_of, slower) = match (about >> 3) & 3 {
        3 if is_third => (FIRST_III, 1),
        3 => (FIRST_II, 1),
        2 => (SECOND, 2),
        0 => (SECOND, 4),
        _ => return Frame::Nothing,
    };
    let bits = usize::from(rates >> 4).checked_sub(1).and_then(|at| rates_of.get(at));
    let rate = [44_100, 48_000, 32_000].get(usize::from((rates >> 2) & 3)).map(|rate| rate / slower);
    let (Some(bits), Some(rate)) = (bits, rate) else { return Frame::Nothing };
    let samples = if is_third && slower > 1 { 576 } else { 1152 };
    let bytes = samples / 8 * bits * 1000 / rate + u32::from((rates >> 1) & 1);
    Frame::Whole { bytes: bytes as usize, length: lasts(samples, rate), begins: false }
}

/// AAC with the headers of ADTS.
fn aac(data: &[u8]) -> Frame {
    const RATES: [u32; 13] =
        [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8000, 7350];
    let &[sync, about, rate, high, middle, low, blocks, ..] = data else { return Frame::More };
    let bytes = usize::from(high & 3) << 11 | usize::from(middle) << 3 | usize::from(low >> 5);
    match RATES.get(usize::from((rate >> 2) & 15)) {
        Some(rate) if sync == 0xff && about & 0xf6 == 0xf0 && bytes >= 7 => {
            Frame::Whole { bytes, length: lasts(1024 * (u32::from(blocks & 3) + 1), *rate), begins: false }
        }
        _ => Frame::Nothing,
    }
}

const OGG_HEAD: usize = 27;

/// A page; how long it plays is not known here.
fn ogg(data: &[u8]) -> Frame {
    let known = data.len().min(4);
    if data[..known] != b"OggS"[..known] {
        return Frame::Nothing;
    }
    let Some(count) = data.get(OGG_HEAD - 1) else { return Frame::More };
    let Some(sizes) = data.get(OGG_HEAD..OGG_HEAD + usize::from(*count)) else { return Frame::More };
    let bytes = OGG_HEAD + sizes.len() + sizes.iter().map(|size| usize::from(*size)).sum::<usize>();
    Frame::Whole { bytes, length: Duration::ZERO, begins: data[5] & 2 != 0 }
}

/// What a page carries.
pub fn ogg_content(page: &[u8]) -> &[u8] {
    page.get(OGG_HEAD + page.get(OGG_HEAD - 1).map_or(0, |count| usize::from(*count))..).unwrap_or_default()
}

/// The performer and the name from the comments at the beginning of a stream, None if they are not there yet.
pub fn ogg_title(content: &[u8]) -> Option<String> {
    let after = |mark: &[u8]| content.windows(mark.len()).position(|part| part == mark).map(|at| at + mark.len());
    let mut at = after(b"\x03vorbis").or_else(|| after(b"OpusTags"))?;
    let number = |at: usize| Some(u32::from_le_bytes(content.get(at..at + 4)?.try_into().ok()?) as usize);
    let mut next = || {
        let size = number(at)?;
        let text = content.get(at + 4..(at + 4).checked_add(size)?)?;
        at += 4 + size;
        Some(text)
    };
    next()?;
    // the number of comments stands in front of them
    let count = number(at)?;
    at += 4;
    let (mut by, mut name) = (String::new(), String::new());
    for _ in 0..count {
        let size = number(at)?;
        let text = String::from_utf8_lossy(content.get(at + 4..(at + 4).checked_add(size)?)?).into_owned();
        at += 4 + size;
        match text.split_once('=') {
            Some((key, value)) if key.eq_ignore_ascii_case("artist") => value.trim().clone_into(&mut by),
            Some((key, value)) if key.eq_ignore_ascii_case("title") => value.trim().clone_into(&mut name),
            _ => {}
        }
    }
    Some(if by.is_empty() || name.is_empty() { by + &name } else { format!("{by} - {name}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_of_each_kind() {
        let whole = |kind: Kind, head: &[u8]| {
            let mut data = head.to_vec();
            assert_eq!(kind.frame(&data), Frame::More);
            data.resize(5000, 0);
            match kind.frame(&data) {
                Frame::Whole { bytes, length, .. } => (bytes, length.as_micros()),
                other => panic!("{other:?}"),
            }
        };
        // 128 kbit/s with 44.1 kHz, and 64 kbit/s with 22.05 kHz
        assert_eq!(whole(Kind::Mpeg, &[0xff, 0xfb, 0x90, 0]), (417, 26_122));
        assert_eq!(whole(Kind::Mpeg, &[0xff, 0xf3, 0x82, 0]), (209, 26_122));
        assert_eq!(whole(Kind::Aac, &[0xff, 0xf1, 0x50, 0x80, 0x20, 0x1f, 0xfc]), (256, 23_219));
        assert_eq!(Kind::Mpeg.frame(&[0xff, 0xff, 0xff, 0xff]), Frame::Nothing);
        assert_eq!(Kind::Aac.frame(&[0xff, 0xfb, 0x90, 0, 0, 0, 0]), Frame::Nothing);
        assert_eq!(Kind::Ogg.frame(b"no page"), Frame::Nothing);
    }

    #[test]
    fn the_name_in_an_ogg_stream() {
        let text = |text: &str| [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat();
        let all = [
            b"\x01vorbis....\x03vorbis".to_vec(),
            text("maker"),
            3_u32.to_le_bytes().to_vec(),
            text("Title=Song"),
            text("ARTIST=One"),
            text("x=y"),
        ]
        .concat();
        assert_eq!(ogg_title(&all).as_deref(), Some("One - Song"));
        assert_eq!(ogg_title(&all[..all.len() - 1]), None);
        assert_eq!(ogg_title(b"\x03vorbis\xff\xff\xff\xff"), None);
    }
}
