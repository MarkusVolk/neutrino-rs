//! Picture files, each at the size it is shown in, and a thread that reads them.

mod bmp;
mod svg;
mod turn;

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
    let pixels = opaque(&rgb);
    if pixels.len() != w * h {
        return Err(ErrorKind::InvalidData.into());
    }
    let turn = decoder.exif().map_or(1, |exif| turn::orientation(exif));
    Ok(turn::turned(Image::new(w, h, pixels), turn))
}

fn opaque(rgb: &[u8]) -> Vec<u32> {
    rgb.as_chunks::<3>().0.iter().map(|&[r, g, b]| u32::from_be_bytes([255, r, g, b])).collect()
}

fn with_alpha(rgba: &[u8]) -> Vec<u32> {
    rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])).collect()
}

fn broken(e: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, e)
}

fn webp(bytes: Vec<u8>) -> io::Result<Image> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(broken)?;
    let (w, h) = decoder.dimensions();
    let (w, h) = (w as usize, h as usize);
    let size = decoder.output_buffer_size().filter(|_| w <= SIDE_MAX && h <= SIDE_MAX);
    let mut buffer = vec![0; size.ok_or(ErrorKind::FileTooLarge)?];
    decoder.read_image(&mut buffer).map_err(broken)?;
    Ok(Image::new(w, h, if decoder.has_alpha() { with_alpha(&buffer) } else { opaque(&buffer) }))
}

/// Its first picture.
fn gif(bytes: &[u8]) -> io::Result<Image> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(bytes).map_err(broken)?;
    let frame = decoder.read_next_frame().map_err(broken)?.ok_or(ErrorKind::InvalidData)?;
    Ok(Image::new(frame.width.into(), frame.height.into(), with_alpha(&frame.buffer)))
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
        [b'G', b'I', b'F', b'8', ..] => gif(&bytes)?,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => webp(bytes)?,
        [b'B', b'M', ..] => bmp::read(&bytes).ok_or(ErrorKind::InvalidData)?,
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
        for broken in
            [&b""[..], b"text", b"<svg", b"\xff\xd8\xff\xe0junk", b"\x89PNG", b"GIF89a", b"BM", b"RIFF\0\0\0\0WEBPVP8 "]
        {
            std::fs::write(&path, broken).unwrap();
            assert!(load(&path, (40, 40)).is_err(), "{broken:?}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn gif_and_webp() {
        let red = Image::new(1, 1, vec![0xffff_0000]);
        let gif = b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        let path = file("a.gif", gif);
        assert_eq!(load(&path, (1, 1)).unwrap(), red);
        let mut webp = Vec::new();
        image_webp::WebPEncoder::new(&mut webp).encode(&[255, 0, 0], 1, 1, image_webp::ColorType::Rgb8).unwrap();
        std::fs::write(&path, webp).unwrap();
        assert_eq!(load(&path, (1, 1)).unwrap(), red);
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
