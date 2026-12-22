//! Small helpers for text as it comes over the network.

/// The space characters that are cut off values.
const SPACE: [char; 6] = [' ', '\t', '\r', '\n', '\u{b}', '\u{c}'];

pub fn trim(text: &str) -> &str {
    text.trim_matches(SPACE)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded() {
        assert_eq!(decode("a%20b+c%2Fd%C3%A4"), "a b c/dä");
        assert_eq!(decode("50%"), "50%");
        assert_eq!(decode("50%2"), "50%2");
        assert_eq!(decode("%ff"), "\u{fffd}");
    }
}
