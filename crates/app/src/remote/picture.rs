//! The picture of the screen as PNG or JPEG.

use jpeg_encoder::{ColorType, Encoder};
use std::error::Error;

const QUALITY: u8 = 85;

/// A part of a picture, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// As it was taken, blue first.
pub struct Capture {
    pub bgra: Vec<u8>,
    pub width: usize,
    /// Whether the alpha says something.
    pub is_clear: bool,
}

/// The part of the OSD that shows something.
pub fn shown((pixels, width, height, stride): (&[u32], usize, usize, usize)) -> Option<Part> {
    let mut found: Option<(usize, usize, usize, usize)> = None;
    for (y, row) in pixels.chunks(stride.max(1)).take(height).enumerate() {
        let is_seen = |pixel: &u32| pixel >> 24 != 0;
        let row = &row[..width.min(row.len())];
        if let (Some(first), Some(last)) = (row.iter().position(is_seen), row.iter().rposition(is_seen)) {
            let (left, right, top, _) = found.unwrap_or((first, last, y, y));
            found = Some((left.min(first), right.max(last), top, y));
        }
    }
    found.map(|(left, right, top, bottom)| Part { x: left, y: top, width: right - left + 1, height: bottom - top + 1 })
}

impl Part {
    /// The same part of a picture of another size.
    pub fn scaled(self, from: (usize, usize), to: (usize, usize)) -> Self {
        let (x, y) = (self.x * to.0 / from.0, self.y * to.1 / from.1);
        let right = ((self.x + self.width) * to.0).div_ceil(from.0).min(to.0);
        let bottom = ((self.y + self.height) * to.1).div_ceil(from.1).min(to.1);
        Self { x, y, width: right - x, height: bottom - y }
    }
}

impl Capture {
    /// The OSD alone.
    pub fn osd((pixels, width, height, stride): (&[u32], usize, usize, usize)) -> Self {
        let rows = pixels.chunks(stride.max(1)).take(height);
        let bgra = rows.flat_map(|row| row[..width].iter().flat_map(|pixel| pixel.to_le_bytes())).collect();
        Self { bgra, width, is_clear: true }
    }

    fn height(&self) -> usize {
        self.bgra.len() / 4 / self.width.max(1)
    }

    pub fn cut(self, part: Part) -> Self {
        let rows = self.bgra.chunks(self.width * 4).skip(part.y).take(part.height);
        let bgra = rows.flat_map(|row| &row[part.x * 4..(part.x + part.width) * 4]).copied().collect();
        Self { bgra, width: part.width, ..self }
    }

    /// Without any packing: 32 bits a point, from the top.
    pub fn encode_bmp(self) -> Vec<u8> {
        const HEAD: u32 = 54;
        let size = HEAD + self.bgra.len() as u32;
        let (width, height) = (self.width as i32, self.height() as i32);
        let mut out = Vec::with_capacity(size as usize);
        out.extend(b"BM");
        for number in [size, 0, HEAD, 40] {
            out.extend(number.to_le_bytes());
        }
        out.extend(width.to_le_bytes());
        out.extend((-height).to_le_bytes());
        out.extend([1, 0, 32, 0]);
        out.extend([0; 24]);
        out.extend(self.bgra);
        out
    }

    pub fn encode(self, jpeg: bool) -> Result<Vec<u8>, Box<dyn Error>> {
        let (width, height) = (self.width, self.height());
        let mut out = Vec::new();
        if jpeg {
            let encoder = Encoder::new(&mut out, QUALITY);
            encoder.encode(&self.bgra, width.try_into()?, height.try_into()?, ColorType::Bgra)?;
            return Ok(out);
        }
        let mut encoder = png::Encoder::new(&mut out, width.try_into()?, height.try_into()?);
        encoder.set_color(if self.is_clear { png::ColorType::Rgba } else { png::ColorType::Rgb });
        encoder.set_compression(png::Compression::Fast);
        let colours = if self.is_clear { 4 } else { 3 };
        let pixels = self.bgra.as_chunks::<4>().0.iter();
        let data: Vec<u8> = pixels.flat_map(|&[b, g, r, a]| [r, g, b, a].into_iter().take(colours)).collect();
        encoder.write_header()?.write_image_data(&data)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xffff_0000;

    /// Four by three, with a line of something that is not shown behind each row.
    fn osd() -> Vec<u32> {
        let mut pixels = vec![0; 15];
        for row in pixels.chunks_mut(5) {
            row[4] = RED;
        }
        (pixels[5 + 1], pixels[10 + 2]) = (RED, RED);
        pixels
    }

    #[test]
    fn the_part_that_shows_something() {
        let part = shown((&osd(), 4, 3, 5)).unwrap();
        assert_eq!(part, Part { x: 1, y: 1, width: 2, height: 2 });
        assert_eq!(shown((&[0; 15], 4, 3, 5)), None);
        assert_eq!(part.scaled((4, 3), (8, 6)), Part { x: 2, y: 2, width: 4, height: 4 });
        // rounded so that nothing is lost
        assert_eq!(part.scaled((4, 3), (6, 4)), Part { x: 1, y: 1, width: 4, height: 3 });
    }

    #[test]
    fn as_png_and_jpeg() {
        let pixels = osd();
        let part = shown((&pixels, 4, 3, 5)).unwrap();
        let capture = || Capture::osd((&pixels, 4, 3, 5)).cut(part);
        let png = capture().encode(false).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        assert_eq!((info.width, info.height), (2, 2));
        let (red, none) = ([255, 0, 0, 255], [0; 4]);
        assert_eq!(data, [red, none, none, red].concat());
        let jpeg = capture().encode(true).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
        let bmp = capture().encode_bmp();
        assert_eq!((bmp.len(), &bmp[54..58]), (54 + 16, &[0, 0, 255, 255][..]));
        let solid = Capture { bgra: vec![1, 2, 3, 0], width: 1, is_clear: false }.encode(false).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(solid)).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut data).unwrap();
        assert_eq!(data, [3, 2, 1]);
    }
}
