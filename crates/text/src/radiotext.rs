//! What a radio station writes about itself: messages of the radio data system in the frames of the sound.

use crate::pes::Pes;
use std::collections::VecDeque;

/// How many of the last texts are kept.
const LINES: usize = 2;
/// Header, 255 bytes, checksum and the marks at both ends.
const LONGEST: usize = 263;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RadioText {
    /// The number of the kind of programme; 0 if it is not told.
    pub kind: u8,
    /// How the station names the kind of programme.
    pub name: String,
    /// The newest one last.
    pub lines: VecDeque<String>,
}

/// Feed it with the packets of one PID.
#[derive(Debug, Default)]
pub struct Decoder {
    text: RadioText,
    message: Message,
    /// Only where the sound is packed that way.
    latm: Option<Latm>,
}

impl Decoder {
    /// `latm`: the sound is AAC in LATM, otherwise that of MPEG.
    pub fn new(latm: bool) -> Self {
        Self { latm: latm.then(Latm::default), ..Self::default() }
    }

    /// Something is missing here.
    pub fn reset(&mut self) {
        self.message = Message::default();
        self.latm = self.latm.is_some().then(Latm::default);
    }

    pub fn text(&self) -> &RadioText {
        &self.text
    }

    /// Whether there is something new.
    pub fn push(&mut self, pes: &Pes) -> bool {
        let before = self.text.clone();
        let (text, message) = (&mut self.text, &mut self.message);
        let mut take = |byte| {
            if message.push(byte) {
                text.read(&message.bytes);
            }
        };
        match &mut self.latm {
            Some(latm) => latm.push(pes.data, &mut take),
            None => mpeg(pes.data, &mut take),
        }
        self.text != before
    }
}

impl RadioText {
    /// A whole message, without the marks around it.
    fn read(&mut self, message: &[u8]) {
        // address, counter and length
        let [_, _, _, length, body @ ..] = message else { return };
        let Some([code, body @ ..]) = body.get(..usize::from(*length)) else { return };
        // the numbers of the data set and of the programme
        let Some(body) = body.get(2..) else { return };
        match (code, body) {
            (0x0a, [length, _status, text @ ..]) => {
                let Some(text) = usize::from(*length).checked_sub(1).and_then(|length| text.get(..length)) else {
                    return;
                };
                let text = decode(text);
                if !text.is_empty() && !self.lines.contains(&text) {
                    self.lines.push_back(text);
                    if self.lines.len() > LINES {
                        self.lines.pop_front();
                    }
                }
            }
            (0x07, [kind, ..]) => self.kind = kind & 0x1f,
            (0x3e, name) => self.name = decode(&name[..name.len().min(8)]),
            _ => {}
        }
    }
}

/// The bytes of a message as they come in.
#[derive(Debug, Default)]
struct Message {
    bytes: Vec<u8>,
    open: bool,
    /// The next byte stands for one that would be a mark.
    escaped: bool,
}

impl Message {
    /// True once a whole one is there and its checksum is right.
    fn push(&mut self, byte: u8) -> bool {
        match byte {
            0xfe => *self = Self { open: true, ..Self::default() },
            _ if !self.open => {}
            0xff => {
                self.open = false;
                return self.is_right();
            }
            0xfd => self.escaped = true,
            _ => {
                let escaped = std::mem::take(&mut self.escaped);
                self.bytes.push(if escaped && byte < 3 { 0xfd + byte } else { byte });
                self.open = self.bytes.len() < LONGEST;
            }
        }
        false
    }

    /// Takes the checksum off.
    fn is_right(&mut self) -> bool {
        let Some((body, sum)) = self.bytes.split_last_chunk::<2>() else { return false };
        let is_right = checksum(body) == u16::from_be_bytes(*sum);
        let length = body.len();
        self.bytes.truncate(length);
        is_right
    }
}

/// CRC-16 of the CCITT, inverted.
fn checksum(bytes: &[u8]) -> u16 {
    let mut sum = 0xffff_u16;
    for &byte in bytes {
        sum = sum.rotate_left(8) ^ u16::from(byte);
        sum ^= (sum & 0xff) >> 4;
        sum ^= sum << 12;
        sum ^= (sum & 0xff) << 5;
    }
    !sum
}

/// The end of each frame of the sound holds a piece of the message, written backwards, its length and a mark.
fn mpeg(sound: &[u8], take: &mut impl FnMut(u8)) {
    const FRAME: [u8; 2] = [0xff, 0xfd];
    let find = |from: usize, mark: [u8; 2]| {
        sound.get(from..)?.windows(2).position(|bytes| bytes == mark).map(|position| from + position)
    };
    let mut from = 0;
    while let Some(start) = find(from, FRAME) {
        let last = || Some(sound.len() - 1).filter(|&last| last > start + 1 && sound[last] == 0xfd);
        let Some(end) = find(start + 1, [0xfd, 0xff]).or_else(last) else { return };
        let length = usize::from(sound[end - 1]);
        if let Some(piece) = (end - 1).checked_sub(length).and_then(|start| sound.get(start..end - 1)) {
            piece.iter().rev().for_each(|&byte| take(byte));
        }
        from = end + 1;
    }
}

/// Reads bits; None behind the end.
#[derive(Clone)]
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at }
    }

    fn left(&self) -> usize {
        (8 * self.bytes.len()).saturating_sub(self.at)
    }

    /// Up to 32.
    fn take(&mut self, count: usize) -> Option<usize> {
        if count > self.left() {
            return None;
        }
        let value = (self.at..self.at + count)
            .fold(0, |value, at| value << 1 | usize::from(self.bytes[at / 8] >> (7 - at % 8) & 1));
        self.at += count;
        Some(value)
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        self.at += Some(count).filter(|&count| count <= self.left())?;
        Some(())
    }

    fn bytes(&mut self, count: usize) -> Option<Vec<u8>> {
        // before anything is allocated
        if count > self.left() / 8 {
            return None;
        }
        (0..count).map(|_| self.take(8).map(|byte| byte as u8)).collect()
    }

    /// A number that says itself how long it is.
    fn value(&mut self) -> Option<usize> {
        let bytes = self.take(2)? + 1;
        self.take(8 * bytes)
    }
}

/// How the length of a frame is given.
#[derive(Clone, Copy, Debug)]
enum Length {
    Counted,
    Fixed(usize),
}

#[derive(Debug, Default)]
struct Latm {
    /// What is not a whole frame yet.
    waiting: Vec<u8>,
    /// Once the configuration has come.
    length: Option<Length>,
}

impl Latm {
    fn push(&mut self, sound: &[u8], take: &mut impl FnMut(u8)) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.extend_from_slice(sound);
        let mut at = 0;
        while let Some(&[a, b, c]) = waiting.get(at..at + 3) {
            let length = usize::from(b & 0x1f) << 8 | usize::from(c);
            if a != 0x56 || b & 0xe0 != 0xe0 || length == 0 {
                at += 1;
                continue;
            }
            let Some(frame) = waiting.get(at + 3..at + 3 + length) else { break };
            if let Some(payload) = self.payload(frame) {
                data(&payload).into_iter().flatten().for_each(&mut *take);
            }
            at += 3 + length;
        }
        waiting.drain(..at);
        self.waiting = waiting;
    }

    fn payload(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let mut bits = Bits::new(frame, 0);
        if bits.take(1)? == 0 {
            self.length = Some(configuration(&mut bits)?);
        }
        let length = match self.length? {
            Length::Fixed(length) => length,
            Length::Counted => {
                let mut length = 0;
                loop {
                    let part = bits.take(8)?;
                    length += part;
                    if part < 255 {
                        break length;
                    }
                }
            }
        };
        bits.bytes(length)
    }
}

/// Of one programme with one layer; others are not sent.
fn configuration(bits: &mut Bits) -> Option<Length> {
    let version = bits.take(1)?;
    if version == 1 {
        if bits.take(1)? == 1 {
            return None;
        }
        bits.value()?;
    }
    // same timing, frames, programmes, layers
    bits.skip(1 + 6)?;
    if bits.take(4 + 3)? != 0 {
        return None;
    }
    if version == 1 {
        let length = bits.value()?;
        bits.skip(length)?;
    } else {
        sound_configuration(bits)?;
    }
    let length = match bits.take(3)? {
        0 => {
            bits.skip(8)?;
            Length::Counted
        }
        1 => Length::Fixed(bits.take(9)?),
        _ => return None,
    };
    if bits.take(1)? == 1 {
        if version == 1 {
            let other = bits.value()?;
            bits.skip(other)?;
        } else {
            while bits.take(1 + 8)? & 0x100 != 0 {}
        }
    }
    if bits.take(1)? == 1 {
        bits.skip(8)?;
    }
    Some(length)
}

fn sound_configuration(bits: &mut Bits) -> Option<()> {
    let kind = |bits: &mut Bits| match bits.take(5)? {
        31 => Some(32 + bits.take(6)?),
        kind => Some(kind),
    };
    let rate = |bits: &mut Bits| if bits.take(4)? == 15 { bits.skip(24) } else { Some(()) };
    let mut on = kind(bits)?;
    rate(bits)?;
    bits.skip(4)?;
    // with an extension the sound itself comes after it
    if matches!(on, 5 | 29) {
        rate(bits)?;
        on = kind(bits)?;
    }
    // length of the frames, dependence, extension
    if matches!(on, 1..=4) {
        bits.skip(3)?;
    }
    Some(())
}

/// The data element of a frame. Where the elements before it end only a decoder of the sound knows, so that it is
/// looked for: first one that ends where the frame does, then any that looks like one.
fn data(payload: &[u8]) -> Option<Vec<u8>> {
    let positions = 0..(8 * payload.len()).saturating_sub(16);
    let last = |at| {
        let (data, rest) = element(payload, at)?;
        ends(rest).then_some(data)
    };
    let any = |at| Some(element(payload, at)?.0).filter(|data| data.contains(&0xfe));
    positions.clone().find_map(last).or_else(|| positions.step_by(8).find_map(any))
}

fn element(payload: &[u8], at: usize) -> Option<(Vec<u8>, Bits<'_>)> {
    let mut bits = Bits::new(payload, at);
    if bits.take(3)? != 4 {
        return None;
    }
    bits.skip(4)?;
    let aligned = bits.take(1)? == 1;
    let mut count = bits.take(8)?;
    if count == 255 {
        count += bits.take(8)?;
    }
    if aligned {
        bits.at = bits.at.next_multiple_of(8);
    }
    let data = bits.bytes(count).filter(|data| !data.is_empty())?;
    Some((data, bits))
}

/// Only filling is left.
fn ends(mut bits: Bits) -> bool {
    let mut fill = || {
        Some(match bits.take(3)? {
            7 => Some(bits.left() < 8 && bits.take(bits.left())? == 0),
            6 => {
                let mut count = bits.take(4)?;
                if count == 15 {
                    count = (count + bits.take(8)?).checked_sub(1)?;
                }
                bits.skip(8 * count)?;
                None
            }
            _ => Some(false),
        })
    };
    loop {
        match fill() {
            Some(None) => {}
            Some(Some(end)) => return end,
            None => return false,
        }
    }
}

/// The upper half of the characters of the radio data system.
const UPPER: &str = "áàéèíìóòúùÑÇŞß¡Ĳâäêëîïôöûüñçşğıĳªα©‰Ǧěňőπ€£$←↑→↓º¹²³±İńűµ¿÷°¼½¾§\
                     ÁÀÉÈÍÌÓÒÚÙŘČŠŽÐĿÂÄÊËÎÏÔÖÛÜřčšžđŀÃÅÆŒŷÝÕØÞŊŔĆŚŹŦðãåæœŵýõøþŋŕćśźŧ";

fn decode(text: &[u8]) -> String {
    let text: String = text
        .iter()
        // the rest is what was there before
        .take_while(|&&byte| byte != b'\r')
        .filter_map(|&byte| match byte {
            0x80.. => UPPER.chars().nth(usize::from(byte - 0x80)),
            b' '..=b'~' => Some(char::from(byte)),
            b'\n' | 0x0b => Some(' '),
            _ => None,
        })
        .collect();
    // some stations send what they have on their web page
    let entities = [("&apos;", "'"), ("&quot;", "\""), ("&quote;", "\""), ("&gt;", ">"), ("&lt;", "<"), ("&amp;", "&")];
    let text = entities.into_iter().fold(text, |text, (name, sign)| text.replace(name, sign));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(code: u8, body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0, 0, 0, body.len() as u8 + 3, code, 0, 0];
        bytes.extend(body);
        bytes.extend(checksum(&bytes).to_be_bytes());
        let mut sent = vec![0xfe];
        for byte in bytes {
            match byte {
                0xfd.. => sent.extend([0xfd, byte - 0xfd]),
                _ => sent.push(byte),
            }
        }
        sent.push(0xff);
        sent
    }

    fn text(text: &[u8]) -> Vec<u8> {
        message(0x0a, &[&[text.len() as u8 + 1, 1], text].concat())
    }

    /// Frames that hold a few bytes each.
    fn frames(message: &[u8]) -> Vec<u8> {
        let mut sound = Vec::new();
        for piece in message.chunks(5) {
            sound.extend([0xff, 0xfd, 1, 2, 3]);
            sound.extend(piece.iter().rev());
            sound.extend([piece.len() as u8, 0xfd]);
        }
        sound
    }

    fn push(decoder: &mut Decoder, data: &[u8]) -> bool {
        decoder.push(&Pes { pts: None, data })
    }

    #[test]
    fn sound_of_mpeg() {
        let mut decoder = Decoder::new(false);
        assert!(push(&mut decoder, &frames(&text(b"Now: \x91nderung &amp; more\r   "))));
        assert_eq!(decoder.text().lines, ["Now: änderung & more"]);
        // it is sent again and again
        assert!(!push(&mut decoder, &frames(&text(b"Now: \x91nderung &amp; more"))));
        // over the end of a packet
        let long = frames(&text(b"Another one"));
        let (first, second) = long.split_at(24);
        assert!(!push(&mut decoder, first));
        assert!(push(&mut decoder, second));
        assert!(push(&mut decoder, &frames(&text(b"The third"))));
        assert_eq!(decoder.text().lines, ["Another one", "The third"]);
        assert!(push(&mut decoder, &frames(&message(0x07, &[10]))));
        assert!(push(&mut decoder, &frames(&message(0x3e, b"Charts  "))));
        assert_eq!((decoder.text().kind, decoder.text().name.as_str()), (10, "Charts"));
    }

    #[test]
    fn broken_messages() {
        let mut decoder = Decoder::new(false);
        let mut wrong = text(b"Text");
        wrong[12] ^= 1;
        assert!(!push(&mut decoder, &frames(&wrong)));
        // longer than the message
        assert!(!push(&mut decoder, &frames(&message(0x0a, &[60, 1, b'a', b'b']))));
        assert!(!push(&mut decoder, &frames(&message(0x0a, &[0, 1]))));
        let noise: Vec<u8> = (0..60_000_u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        for latm in [false, true] {
            assert!(!push(&mut Decoder::new(latm), &noise));
        }
        for sound in [&[][..], &[0xff, 0xfd], &[0xff, 0xfd, 0xfd], &[0xff, 0xfd, 9, 0xfd]] {
            assert!(!push(&mut decoder, sound));
        }
    }

    /// Writes bits.
    #[derive(Default)]
    struct Writer(Vec<bool>);

    impl Writer {
        fn put(&mut self, value: usize, count: usize) -> &mut Self {
            self.0.extend((0..count).rev().map(|bit| value >> bit & 1 == 1));
            self
        }

        fn bytes(&self) -> Vec<u8> {
            let byte = |bits: &[bool]| (0..8).fold(0, |byte, at| byte << 1 | u8::from(bits.get(at) == Some(&true)));
            self.0.chunks(8).map(byte).collect()
        }
    }

    fn latm(message: &[u8], configured: bool) -> Vec<u8> {
        let mut element = Writer::default();
        // some sound that does not end with a byte
        element.put(0b01_0110_0101, 10).put(4, 3).put(0, 4).put(0, 1).put(message.len(), 8);
        message.iter().for_each(|&byte| _ = element.put(byte.into(), 8));
        let payload = element.put(7, 3).bytes();
        let mut frame = Writer::default();
        if configured {
            // HE-AAC with 24 and 48 kHz
            frame.put(0, 1).put(0, 1).put(1, 1).put(0, 6 + 4 + 3);
            frame.put(5, 5).put(6, 4).put(2, 4).put(3, 4).put(2, 5).put(0, 3);
            frame.put(0, 3).put(0xff, 8).put(0, 1).put(0, 1);
        } else {
            frame.put(1, 1);
        }
        frame.put(payload.len(), 8);
        payload.iter().for_each(|&byte| _ = frame.put(byte.into(), 8));
        let frame = frame.bytes();
        let mut sound = vec![0x56, 0xe0 | (frame.len() >> 8) as u8, frame.len() as u8];
        sound.extend(frame);
        sound
    }

    #[test]
    fn sound_in_latm() {
        let mut decoder = Decoder::new(true);
        let message = text(b"A song \xfd");
        // before the configuration nothing can be read
        assert!(!push(&mut decoder, &latm(&message, false)));
        let sound: Vec<u8> = message.chunks(7).enumerate().flat_map(|(n, piece)| latm(piece, n == 0)).collect();
        let (first, second) = sound.split_at(40);
        assert!(!push(&mut decoder, first));
        assert!(push(&mut decoder, second));
        assert_eq!(decoder.text().lines, ["A song ź"]);
    }
}
