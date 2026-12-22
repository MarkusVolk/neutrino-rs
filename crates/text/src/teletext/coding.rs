//! How the bytes of teletext are protected, EN 300 706 chapter 8. The bit that is sent first is the lowest one.

const HAMMING: [u8; 16] =
    [0x15, 0x02, 0x49, 0x5e, 0x64, 0x73, 0x38, 0x2f, 0xd0, 0xc7, 0x8c, 0x9b, 0xa1, 0xb6, 0xfd, 0xea];

/// The four bits of a byte that is up to one bit away from a code word; 0xff for the others.
const NIBBLES: [u8; 256] = {
    let mut table = [0xff; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut value = 0;
        while value < 16 {
            if (byte as u8 ^ HAMMING[value]).count_ones() <= 1 {
                table[byte] = value as u8;
            }
            value += 1;
        }
        byte += 1;
    }
    table
};

pub(super) fn nibble(byte: u8) -> Option<u8> {
    Some(NIBBLES[usize::from(byte)]).filter(|&value| value != 0xff)
}

/// A character; a damaged one is a blank.
pub(super) fn character(byte: u8) -> u8 {
    odd(byte).unwrap_or(b' ')
}

pub(super) fn odd(byte: u8) -> Option<u8> {
    (byte.count_ones() % 2 == 1).then_some(byte & 0x7f)
}

/// 18 bits in three bytes.
pub(super) fn triplet(bytes: &[u8]) -> Option<u32> {
    const GROUPS: [u32; 5] = [0x55_5555, 0x66_6666, 0x78_7878, 0x00_7f80, 0x7f_8000];
    let &[a, b, c] = bytes else { return None };
    let mut word = u32::from_le_bytes([a, b, c, 0]);
    // the number of the wrong bit, if it is one
    let mut wrong = 0;
    for (i, group) in GROUPS.iter().enumerate() {
        wrong |= u32::from((word & group).count_ones().is_multiple_of(2)) << i;
    }
    if wrong != 0 {
        if word.count_ones() % 2 == 1 || wrong > 24 {
            return None;
        }
        word ^= 1 << (wrong - 1);
    }
    Some(word >> 2 & 1 | word >> 3 & 0xe | word >> 4 & 0x7f0 | word >> 5 & 0x3f800)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::teletext) fn hamming(value: u8) -> u8 {
        HAMMING[usize::from(value)]
    }

    pub(in crate::teletext) fn parity(byte: u8) -> u8 {
        byte | if byte.count_ones().is_multiple_of(2) { 0x80 } else { 0 }
    }

    pub(in crate::teletext) fn protect(value: u32) -> [u8; 3] {
        let mut word = (value & 1) << 2 | (value & 0xe) << 3 | (value & 0x7f0) << 4 | (value & 0x3f800) << 5;
        for (bit, group) in [(0, 0x55_5555), (1, 0x66_6666), (3, 0x78_7878), (7, 0x00_7f80), (15, 0x7f_8000)] {
            word |= u32::from((word & group).count_ones().is_multiple_of(2)) << bit;
        }
        word |= u32::from(word.count_ones().is_multiple_of(2)) << 23;
        let [a, b, c, _] = word.to_le_bytes();
        [a, b, c]
    }

    #[test]
    fn nibbles() {
        // some entries of the table of the old program
        for (byte, value) in [(0, 1), (2, 1), (0x0c, 10), (0x49, 2), (0xff, 14)] {
            assert_eq!(nibble(byte), Some(value));
        }
        assert_eq!([1, 0x5b, 0xa8].map(nibble), [None; 3]);
        for value in 0..16 {
            assert!((0..8).all(|bit| nibble(hamming(value) ^ 1 << bit) == Some(value)));
        }
        assert_eq!((character(0x80 | b'a'), character(b'a'), character(0x20), odd(3)), (b' ', b'a', b' ', None));
    }

    #[test]
    fn triplets() {
        for value in [0, 1, 0x3ffff, 0x2a5c3, 0x155aa] {
            let bytes = protect(value);
            assert_eq!(triplet(&bytes), Some(value));
            for bit in 0..24 {
                let mut bad = bytes;
                bad[bit / 8] ^= 1 << (bit % 8);
                assert_eq!(triplet(&bad), Some(value), "bit {bit}");
                bad[(bit + 5) % 24 / 8] ^= 1 << ((bit + 5) % 8);
                assert_eq!(triplet(&bad), None);
            }
        }
        assert_eq!((triplet(&[0; 3]), triplet(&[0; 2])), (None, None));
    }
}
