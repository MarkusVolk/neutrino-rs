//! Picture files: JPEG, PNG and SVG, each at the size it is shown in, and a thread that reads them.

mod svg;

use nn_ui::Image;
use nn_ui::pictures::Wanted;
use std::io::{self, Cursor, ErrorKind};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// No picture for a TV set is larger.
const LARGEST: u64 = 64 << 20;
const SIDE_MAX: usize = 8192;

/// The largest size with these proportions within the other.
fn fitted((w, h): (f32, f32), (most_w, most_h): (i32, i32)) -> (usize, usize) {
    let scale = (most_w as f32 / w).min(most_h as f32 / h);
    let side = |length: f32| ((length * scale).round() as usize).clamp(1, SIDE_MAX);
    (side(w), side(h))
}

fn jpeg(bytes: Vec<u8>) -> io::Result<Image> {
    let options = DecoderOptions::default()
        .set_max_width(SIDE_MAX)
        .set_max_height(SIDE_MAX)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(bytes), options);
    let broken = |e| io::Error::new(ErrorKind::InvalidData, format!("{e:?}"));
    let rgb = decoder.decode().map_err(broken)?;
    let (w, h) = decoder.dimensions().ok_or(ErrorKind::InvalidData)?;
    let pixels: Vec<u32> = rgb.as_chunks::<3>().0.iter().map(|&[r, g, b]| u32::from_be_bytes([255, r, g, b])).collect();
    if pixels.len() != w * h {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Image::new(w, h, pixels))
}

/// The picture as large as it can be within the size.
pub fn load(path: &Path, most: (i32, i32)) -> io::Result<Image> {
    if most.0 < 1 || most.1 < 1 {
        return Err(ErrorKind::InvalidInput.into());
    }
    if std::fs::metadata(path)?.len() > LARGEST {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let bytes = std::fs::read(path)?;
    let image = match &bytes[..] {
        [0xff, 0xd8, ..] => jpeg(bytes)?,
        [0x89, b'P', b'N', b'G', ..] => Image::read_png(Cursor::new(bytes))?,
        _ => return svg::draw(bytes, |size| fitted(size, most)),
    };
    let (w, h) = fitted((image.width() as f32, image.height() as f32), most);
    Ok(image.scaled(w, h))
}

/// Reads one after the other.
pub struct Reader(Sender<Wanted>);

impl Reader {
    pub fn start(tell: impl Fn(Wanted, Option<Image>) + Send + 'static) -> io::Result<Self> {
        let (sender, wanted) = mpsc::channel::<Wanted>();
        std::thread::Builder::new().name("pictures".into()).spawn(move || {
            for wanted in wanted {
                let image = load(&wanted.path, wanted.size);
                if let Err(e) = &image {
                    eprintln!("[pictures] {}: {e}", wanted.path.display());
                }
                tell(wanted, image.ok());
            }
        })?;
        Ok(Self(sender))
    }

    pub fn read(&self, wanted: Wanted) {
        let _ = self.0.send(wanted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("nn-pictures-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn keeps_the_proportions() {
        assert_eq!(fitted((300.0, 450.0), (100, 200)), (100, 150));
        assert_eq!(fitted((10.0, 10.0), (100, 50)), (50, 50));
        assert_eq!(fitted((4000.0, 1.0), (100, 50)), (100, 1));
    }

    #[test]
    fn png_and_svg() {
        let mut png = Vec::new();
        Image::new(2, 4, vec![0xff10_2030; 8]).write_png(&mut png).unwrap();
        let path = file("a.png", &png);
        let image = load(&path, (8, 8)).unwrap();
        assert_eq!((image.width(), image.height()), (4, 8));

        // half of it red, the rest nothing
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><path fill="#f00" d="M0 0h10v10H0z"/></svg>"##;
        std::fs::write(&path, text).unwrap();
        let image = load(&path, (40, 40)).unwrap();
        assert_eq!(image, {
            let line = (0..40).map(|x| if x < 20 { 0xffff_0000 } else { 0 });
            Image::new(40, 20, line.collect::<Vec<u32>>().repeat(20))
        });
        for broken in [&b""[..], b"text", b"<svg", b"\xff\xd8\xff\xe0junk", b"\x89PNG"] {
            std::fs::write(&path, broken).unwrap();
            assert!(load(&path, (40, 40)).is_err(), "{broken:?}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_reader_answers_everything() {
        let (sender, told) = mpsc::channel();
        let reader = Reader::start(move |wanted, image| sender.send((wanted, image)).unwrap()).unwrap();
        let wanted = Wanted { path: "/none".into(), size: (1, 1) };
        reader.read(wanted.clone());
        assert_eq!(told.recv().unwrap(), (wanted, None));
    }
}
