//! Small helpers for text as it comes over the network.

/// The space characters that are cut off values.
const SPACE: [char; 6] = [' ', '\t', '\r', '\n', '\u{b}', '\u{c}'];

pub fn trim(text: &str) -> &str {
    text.trim_matches(SPACE)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let (pairs, []) = text.as_bytes().as_chunks::<2>() else { return None };
    pairs.iter().map(|&[a, b]| Some(digit(a)? << 4 | digit(b)?)).collect()
}

/// `%XX` and `+` as the characters they stand for. What is no UTF-8 then becomes replacement characters.
pub fn decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        match (first, tail) {
            // like the old program: a digit that is none ends the number
            (b'%', [a, b, more @ ..]) => {
                let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
                out.push(match (digit(*a), digit(*b)) {
                    (Some(a), Some(b)) => a << 4 | b,
                    (Some(a), None) => a,
                    _ => 0,
                });
                rest = more;
            }
            (b'+', _) => out.push(b' '),
            _ => out.push(*first),
        }
    }
    into_string(out)
}

pub fn into_string(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// At most `len` bytes, without cutting a character.
pub fn cut(text: &str, len: usize) -> &str {
    &text[..text.floor_char_boundary(len)]
}

/// Compares two secrets in a time that does not tell where they differ.
pub fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = u8::from(a.len() != b.len());
    for (i, byte) in a.iter().enumerate() {
        diff |= byte ^ b.get(i).unwrap_or(&0);
    }
    std::hint::black_box(diff) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded() {
        assert_eq!(decode("a%20b+c%2Fd%C3%A4"), "a b c/dä");
        assert_eq!(decode("50%"), "50%");
        assert_eq!(decode("50%2"), "50%2");
        assert_eq!(decode("%ff"), "\u{fffd}");
        assert_eq!(unhex("00ffA0"), Some(vec![0, 255, 160]));
        assert_eq!((unhex("0"), unhex("0g")), (None, None));
    }

    #[test]
    fn secrets() {
        assert!(same_secret("abc", "abc") && same_secret("", ""));
        assert!(!same_secret("abc", "abd") && !same_secret("abc", "ab") && !same_secret("ab", "abc"));
        assert!(!same_secret("", "a"));
    }
}
