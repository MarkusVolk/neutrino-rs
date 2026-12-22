//! As much of DER as the certificates of the box need, for writing and for reading them back.

pub const INTEGER: u8 = 0x02;
pub const BITS: u8 = 0x03;
pub const OCTETS: u8 = 0x04;
pub const OID: u8 = 0x06;
pub const UTF8: u8 = 0x0c;
pub const UTC_TIME: u8 = 0x17;
pub const TIME: u8 = 0x18;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

pub fn tlv(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = vec![tag];
    match len {
        0..=0x7f => out.push(len as u8),
        0x80..=0xff => out.extend([0x81, len as u8]),
        // nothing here comes near 64 KiB
        _ => out.extend([0x82, (len >> 8) as u8, len as u8]),
    }
    parts.iter().for_each(|part| out.extend_from_slice(part));
    out
}

pub fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SEQUENCE, parts)
}

/// A string of bits that fills whole bytes.
pub fn bits(bytes: &[u8]) -> Vec<u8> {
    tlv(BITS, &[&[0], bytes])
}

/// One value of DER, as it lies in the text.
#[derive(Clone, Copy)]
pub struct Value<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    /// With tag and length.
    pub raw: &'a [u8],
}

/// The values that follow one another; ends at the first broken one.
pub struct Values<'a>(pub &'a [u8]);

impl<'a> Iterator for Values<'a> {
    type Item = Value<'a>;

    fn next(&mut self) -> Option<Value<'a>> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let more = if first < 0x80 { 0 } else { usize::from(first & 0x7f) };
        if more > 3 || first == 0x80 {
            return None;
        }
        let (long, rest) = rest.split_at_checked(more)?;
        let len = if more == 0 { first.into() } else { long.iter().fold(0, |len, &b| len << 8 | usize::from(b)) };
        let content = rest.get(..len)?;
        let (raw, tail) = self.0.split_at(2 + more + len);
        self.0 = tail;
        Some(Value { tag, content, raw })
    }
}

impl<'a> Value<'a> {
    pub fn inside(&self) -> Values<'a> {
        Values(self.content)
    }
}
