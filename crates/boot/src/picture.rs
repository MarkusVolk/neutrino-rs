//! The picture of the start, a JPEG file behind its table. A note between the two says what colours it has; without
//! one it is the picture of the image, in its own.

use crate::{partition, place, table, unknown};
use jpeg_encoder::{Encoder, EncodingError, ImageBuffer, JpegColorType, SamplingFactor, rgb_to_ycbcr};
use nn_ui::{Image, Tint};
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const PARTITION: &str = "logo";
const TABLE: &str = "LOGO_TABLE";
const LENGTH: &str = "LOGO_KEY_LEN";
const NOTE_AT: usize = 0x1000;
const NOTE: usize = 16;
const PICTURE_AT: usize = 0x2000;
/// The boot loaders are known to take a picture of this length.
const MOST: usize = 0x1_e000;
const SIZE: (i32, i32) = (1920, 1080);

const OWNER: &[u8; 8] = b"nn-light";
/// To be raised when the same colours give another picture.
const VERSION: u8 = 1;
/// While the picture is being written.
const UNFINISHED: [u8; NOTE] = *b"nn-light\0\0\0\0\0\0\0\0";

fn note(tint: Option<Tint>) -> [u8; NOTE] {
    let mut note = UNFINISHED;
    note[8] = VERSION;
    if let Some(tint) = tint {
        note[9] = 1;
        note[10..].copy_from_slice(&tint.to_bytes());
    }
    note
}

/// The colours of the picture, if that is known.
fn noted(head: &[u8]) -> Option<Option<Tint>> {
    let note = head.get(NOTE_AT..NOTE_AT + NOTE)?;
    if !note.starts_with(OWNER) {
        return Some(None);
    }
    if note[8] != VERSION {
        return None;
    }
    Some((note[9] == 1).then(|| Tint::from_bytes(note[10..].try_into().unwrap_or_default())))
}

fn head(path: &Path) -> Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?.take((NOTE_AT + NOTE) as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// Where the length of the picture is.
fn length_at(head: &[u8]) -> Option<usize> {
    place(head, table(head, TABLE)?, LENGTH)
}

/// The colours the boot loader has shown the picture in.
pub fn shown() -> Option<Tint> {
    let head = head(&partition(PARTITION)?).ok()?;
    length_at(&head)?;
    noted(&head)?
}

/// The boot loader of this box takes the numbers of a JPEG file for those of a video, which makes it darker.
fn is_taken_for_video() -> bool {
    fs::read("/proc/device-tree/compatible").is_ok_and(|names| names.split(|byte| *byte == 0).any(|n| n == b"ax,hd60"))
}

/// What that boot loader makes red, green and blue of: shares of Y, Cb and Cr, and what is added. Measured.
const VIDEO: [[f32; 4]; 3] =
    [[1.038, 0.0, 1.605, -16.236], [1.042, -0.190, -0.477, -16.702], [1.030, 1.896, 0.033, -14.340]];

/// The numbers it makes the colour of.
fn for_video(rgb: [u8; 3]) -> [u8; 3] {
    let [a, b, c] = VIDEO.map(|[y, cb, cr, _]| [y, cb, cr]);
    let cross =
        |u: [f32; 3], v: [f32; 3]| [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let columns = [cross(b, c), cross(c, a), cross(a, b)];
    let whole: f32 = (0..3).map(|i| a[i] * columns[0][i]).sum();
    let wanted: [f32; 3] = std::array::from_fn(|i| f32::from(rgb[i]) - VIDEO[i][3]);
    std::array::from_fn(|i| {
        let value: f32 = (0..3).map(|k| columns[k][i] * wanted[k]).sum::<f32>() / whole;
        (value + if i == 0 { 0.5 } else { 128.5 }) as u8
    })
}

struct Scene<'a> {
    image: &'a Image,
    for_video: bool,
}

impl ImageBuffer for Scene<'_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.image.width() as u16
    }

    fn height(&self) -> u16 {
        self.image.height() as u16
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let width = self.image.width() as usize;
        // most of it is black
        let mut last = None;
        for pixel in &self.image.pixels()[usize::from(y) * width..][..width] {
            let known = last.filter(|(of, _)| of == pixel).map(|(_, parts)| parts);
            let parts = known.unwrap_or_else(|| {
                let [_, r, g, b] = pixel.to_be_bytes();
                if self.for_video { for_video([r, g, b]) } else { rgb_to_ycbcr(r, g, b).into() }
            });
            last = Some((*pixel, parts));
            buffers.iter_mut().zip(parts).for_each(|(buffer, part)| buffer.push(part));
        }
    }
}

/// As good as the length allows.
fn jpeg(image: &Image, for_video: bool) -> Result<Vec<u8>> {
    for quality in (50..=94).rev().step_by(4) {
        let mut file = Vec::with_capacity(MOST);
        let mut encoder = Encoder::new(&mut file, quality);
        encoder.set_sampling_factor(SamplingFactor::F_2_2);
        encoder.encode_image(Scene { image, for_video }).map_err(|e| match e {
            EncodingError::IoError(e) => e,
            e => Error::new(ErrorKind::InvalidData, e.to_string()),
        })?;
        if file.len() <= MOST {
            return Ok(file);
        }
    }
    Err(ErrorKind::FileTooLarge.into())
}

fn write_to(path: &Path, picture: &Path, tint: Option<Tint>, for_video: bool) -> Result<bool> {
    let head = head(path)?;
    let length_at = length_at(&head).ok_or_else(unknown)?;
    if noted(&head) == Some(tint) {
        return Ok(false);
    }
    let image = nn_pictures::load_tinted(picture, SIZE, tint)?;
    let mut file = jpeg(&image, for_video)?;
    let length = file.len() as u32;
    file.resize(MOST, 0);
    let partition = OpenOptions::new().write(true).open(path)?;
    let put = |data: &[u8], at: usize| partition.write_all_at(data, at as u64);
    // the next start finds out if this one is cut short
    put(&UNFINISHED, NOTE_AT)?;
    partition.sync_all()?;
    put(&file, PICTURE_AT)?;
    put(&length.to_le_bytes(), length_at)?;
    partition.sync_all()?;
    put(&note(tint), NOTE_AT)?;
    partition.sync_all()?;
    Ok(true)
}

/// Gives the boot loader the picture in these colours for the next start. There is nothing to do where it has no
/// partition for it.
pub fn keep(picture: PathBuf, tint: Option<Tint>) {
    static ONE_BY_ONE: Mutex<()> = Mutex::new(());
    crate::in_background("bootpicture", move || {
        let _turn = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(path) = partition(PARTITION) else { return };
        match write_to(&path, &picture, tint, is_taken_for_video()) {
            Ok(true) => println!("[start] the boot loader has the colours of the theme from now on"),
            Ok(false) => {}
            Err(e) => eprintln!("[start] the boot loader keeps its picture: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    const START: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/usr/share/tuxbox/neutrino/icons/start.jpg");

    fn blank() -> Vec<u8> {
        let entries = [testing::entry("LOGO_KEY_FLAG", &[1, 0, 0, 0]), testing::entry(LENGTH, &[9, 0, 0, 0])];
        let mut data = testing::partition(&[testing::entry(TABLE, &entries.concat())]);
        data.resize(0x4_0000, 0);
        data
    }

    #[test]
    fn a_picture_is_written_once() {
        let path = std::env::temp_dir().join(format!("nn-boot-{}", std::process::id()));
        let blank = blank();
        fs::write(&path, &blank).unwrap();
        let tint = Some(Tint::from_bytes([80, 90, 255, 255, 240, 200]));
        let write = |tint| write_to(&path, START.as_ref(), tint, false).unwrap();
        assert!(!write(None) && fs::read(&path).unwrap() == blank);
        assert!(write(tint) && !write(tint));
        let data = fs::read(&path).unwrap();
        assert_eq!(noted(&data), Some(tint));
        let length = crate::number(&data, length_at(&data).unwrap()).unwrap() as usize;
        assert!((20_000..=MOST).contains(&length));
        assert!(data[PICTURE_AT..].starts_with(&[0xff, 0xd8]));
        assert!(data[..PICTURE_AT + length].ends_with(&[0xff, 0xd9]));
        assert!(data[PICTURE_AT + length..].iter().all(|byte| *byte == 0));
        // back to its own colours, and again after a write that was cut short
        assert!(write(None) && !write(None));
        let mut data = fs::read(&path).unwrap();
        data[NOTE_AT..NOTE_AT + NOTE].copy_from_slice(&UNFINISHED);
        fs::write(&path, &data).unwrap();
        assert!(write(None) && !write(None));
        fs::write(&path, vec![0; 0x4_0000]).unwrap();
        assert!(write_to(&path, START.as_ref(), tint, false).is_err());
        assert!(fs::read(&path).unwrap().iter().all(|byte| *byte == 0));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_numbers_for_a_video_give_the_colour() {
        for rgb in [[0, 0, 0], [0, 77, 0], [200, 120, 30], [60, 90, 220], [180, 180, 180]] {
            let [y, cb, cr] = for_video(rgb).map(f32::from);
            for (part, [a, b, c, d]) in rgb.into_iter().zip(VIDEO) {
                let seen = a * y + b * (cb - 128.0) + c * (cr - 128.0) + d;
                assert!((seen - f32::from(part)).abs() < 2.5, "{rgb:?}: {seen}");
            }
        }
    }
}
