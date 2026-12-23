//! Which way up a photo is, as the camera has written it into the file (EXIF).

use nn_ui::Image;

/// The number of the tag "Orientation" in the first directory of a TIFF file; 1 if there is none.
pub fn orientation(tiff: &[u8]) -> u8 {
    find(tiff).filter(|turn| (1..=8).contains(turn)).unwrap_or(1)
}

fn find(tiff: &[u8]) -> Option<u8> {
    let tiff = tiff.strip_prefix(b"Exif\0\0").unwrap_or(tiff);
    let is_little = tiff.starts_with(b"II");
    let short = |at: usize| {
        let two: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if is_little { u16::from_le_bytes(two) } else { u16::from_be_bytes(two) })
    };
    let long = |at: usize| {
        let (one, two) = (u32::from(short(at)?), u32::from(short(at + 2)?));
        Some(if is_little { two << 16 | one } else { one << 16 | two })
    };
    let directory = usize::try_from(long(4)?).ok()?;
    let count = usize::from(short(directory)?);
    let entry = (0..count).map(|i| directory + 2 + i * 12).find(|at| short(*at) == Some(0x112))?;
    short(entry + 8)?.try_into().ok()
}

/// Puts it the right way up.
pub fn turned(image: Image, orientation: u8) -> Image {
    if orientation < 2 {
        return image;
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (new_w, new_h) = if orientation > 4 { (h, w) } else { (w, h) };
    let from = image.pixels();
    let at = |x: usize, y: usize| match orientation {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        _ => (w - 1 - y, x),
    };
    let mut pixels = Vec::with_capacity(from.len());
    for y in 0..new_h {
        pixels.extend((0..new_w).map(|x| {
            let (x, y) = at(x, y);
            from[y * w + x]
        }));
    }
    Image::new(new_w, new_h, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tag() {
        let little = b"Exif\0\0II*\0\x08\0\0\0\x02\0\x0f\x01\x02\0\0\0\0\0\0\0\0\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";
        assert_eq!((orientation(little), orientation(big)), (6, 8));
        for short in 0..big.len() - 3 {
            assert_eq!(orientation(&big[..short]), 1);
        }
        assert_eq!(orientation(b"MM\0*\xff\xff\xff\xff"), 1);
    }

    #[test]
    fn turns() {
        // 1 2 3
        // 4 5 6
        let image = || Image::new(3, 2, (1..=6).collect::<Vec<u32>>());
        let expect = [
            (1, 3, [1, 2, 3, 4, 5, 6]),
            (2, 3, [3, 2, 1, 6, 5, 4]),
            (3, 3, [6, 5, 4, 3, 2, 1]),
            (4, 3, [4, 5, 6, 1, 2, 3]),
            (5, 2, [1, 4, 2, 5, 3, 6]),
            (6, 2, [4, 1, 5, 2, 6, 3]),
            (7, 2, [6, 3, 5, 2, 4, 1]),
            (8, 2, [3, 6, 2, 5, 1, 4]),
        ];
        for (turn, width, pixels) in expect {
            assert_eq!(turned(image(), turn), Image::new(width, 6 / width, pixels.to_vec()), "{turn}");
        }
    }
}
