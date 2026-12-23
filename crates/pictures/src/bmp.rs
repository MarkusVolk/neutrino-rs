//! BMP files as programs write them today: with a palette, 24 or 32 bits, not compressed.

use crate::SIDE_MAX;
use nn_ui::Image;

pub fn read(bytes: &[u8]) -> Option<Image> {
    let short = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let (start, header) = (usize::try_from(long(10)?).ok()?, usize::try_from(long(14)?).ok()?);
    let (w, h, bits) = (usize::try_from(long(18)?).ok()?, long(22)?, usize::from(short(28)?));
    // upside down unless the height is negative
    let (is_flipped, h) = (h > 0, h.unsigned_abs() as usize);
    // 3 has masks, which are always these colours in 32 bits
    let is_plain = long(30)? == 0 || long(30)? == 3 && bits == 32;
    if header < 40 || !is_plain || !(1..=SIDE_MAX).contains(&w) || !(1..=SIDE_MAX).contains(&h) {
        return None;
    }
    let palette = bytes.get(14_usize.checked_add(header)?..start)?.as_chunks::<4>().0;
    let line = (w * bits).div_ceil(32) * 4;
    let lines = bytes.get(start..start.checked_add(line * h)?)?;
    let opaque = |&[b, g, r]: &[u8; 3]| u32::from_be_bytes([255, r, g, b]);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let y = if is_flipped { h - 1 - y } else { y };
        let line = &lines[y * line..][..line];
        match bits {
            24 => pixels.extend(line.as_chunks().0.iter().take(w).map(opaque)),
            32 => pixels.extend(line.as_chunks::<4>().0.iter().map(|&[b, g, r, _]| opaque(&[b, g, r]))),
            1 | 4 | 8 => {
                for x in 0..w {
                    let at = x * bits;
                    let number = usize::from(line[at / 8] >> (8 - bits - at % 8)) & ((1 << bits) - 1);
                    let &[b, g, r, _] = palette.get(number)?;
                    pixels.push(opaque(&[b, g, r]));
                }
            }
            _ => return None,
        }
    }
    Some(Image::new(w, h, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: (i32, i32), bits: u16, palette: &[u8], pixels: &[u8]) -> Vec<u8> {
        let mut file = b"BM\0\0\0\0\0\0\0\0".to_vec();
        file.extend((54 + palette.len() as i32).to_le_bytes());
        [40, size.0, size.1].iter().for_each(|number| file.extend(number.to_le_bytes()));
        file.extend([1, 0]);
        file.extend(bits.to_le_bytes());
        file.extend([0; 24]);
        file.extend(palette);
        file.extend(pixels);
        file
    }

    #[test]
    fn colours_and_palettes() {
        let expected = Image::new(1, 2, vec![0xffff_0000, 0xff00_00ff]);
        let blue_red = [255, 0, 0, 0, 0, 0, 255, 0];
        assert_eq!(read(&file((1, 2), 24, &[], &blue_red)), Some(expected.clone()));
        assert_eq!(read(&file((1, 2), 32, &[], &blue_red)), Some(expected.clone()));
        let numbers = [0x80, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(read(&file((1, -2), 1, &blue_red, &numbers)), Some(expected));
        let whole = file((1, 2), 24, &[], &blue_red);
        for short in 0..whole.len() {
            assert_eq!(read(&whole[..short]), None);
        }
        assert_eq!(read(&file((1, 2), 8, &blue_red, &[9, 0, 0, 0, 0, 0, 0, 0])), None);
        assert_eq!(read(&file((i32::MAX, i32::MIN), 24, &[], &blue_red)), None);
    }
}
