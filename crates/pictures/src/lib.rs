//! Picture files, each at the size it is shown in, and a thread that reads them.

mod bmp;
mod svg;
mod turn;

use nn_ui::pictures::Wanted;
use nn_ui::{Image, Inks, Tint};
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
    load_with(path, most, None)
}

/// The same in other colours.
pub fn load_tinted(path: &Path, most: (i32, i32), tint: Option<Tint>) -> io::Result<Image> {
    let image = load(path, most)?;
    Ok(match tint {
        Some(tint) => tint.image(&image),
        None => image,
    })
}

/// The same for an icon, whose drawing takes the colours of the theme.
pub fn load_icon(path: &Path, most: (i32, i32), inks: Inks) -> io::Result<Image> {
    load_with(path, most, Some(inks))
}

/// Green means something in the other icons.
fn is_switch(path: &Path) -> bool {
    path.file_stem().is_some_and(|name| name.as_encoded_bytes().starts_with(b"btn_option_on"))
}

fn load_with(path: &Path, most: (i32, i32), inks: Option<Inks>) -> io::Result<Image> {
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
        _ => {
            let text = if let Some(inks) = inks { svg::coloured(bytes, inks, is_switch(path)) } else { bytes };
            return svg::draw(&text, |size| fitted(size, most));
        }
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
                let image = load_tinted(&wanted.path, wanted.size, wanted.tint);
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
    fn icons_take_the_colours_of_the_theme() {
        let text = br##"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"><path fill="#e8eaee" d="M0 0h10v10H0z"/><path fill="#8f96a1" d="M10 0h10v10H10z"/><path fill="#010203" d="M20 0h10v10H20z"/></svg>"##;
        let path = file("icon.svg", text);
        let colours = |image: Image| [5, 15, 25].map(|x| image.pixels()[150 + x]);
        assert_eq!(colours(load(&path, (30, 10)).unwrap()), [0xffe8_eaee, 0xff8f_96a1, 0xff01_0203]);
        let light = Inks { text: 0xff10_2030, inactive: 0xff40_5060, ..Inks::default() };
        assert_eq!(colours(load_icon(&path, (30, 10), light).unwrap()), [0xff10_2030, 0xff40_5060, 0xffff_ffff]);
        let dark = Inks { text: 0xfff0_f0f0, ..light };
        assert_eq!(colours(load_icon(&path, (30, 10), dark).unwrap())[2], 0xff00_0000);
        std::fs::remove_file(path).unwrap();

        let green = br##"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"><path fill="#e8eaee" d="M0 0h10v10H0z"/><path fill="#6ea57c" d="M10 0h20v10H10z"/></svg>"##;
        let blue = Inks { switch: 0xff00_00ff, ..light };
        for (name, colour) in [("btn_option_on_active.svg", 0xff00_00ff), ("btn_checked.svg", 0xff6e_a57c)] {
            let dir = std::env::temp_dir().join(format!("nn-inks-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(name), green).unwrap();
            assert_eq!(colours(load_icon(&dir.join(name), (30, 10), blue).unwrap())[1], colour);
            std::fs::remove_dir_all(dir).unwrap();
        }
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
    fn drawings_open_no_other_files() {
        let square = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><path fill="#f00" d="M0 0h8v8H0z"/></svg>"##;
        let other = file("other.svg", square.as_bytes());
        let text = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image href="{}" width="8" height="8"/></svg>"##,
            other.display()
        );
        let path = file("names.svg", text.as_bytes());
        assert_eq!(load(&path, (8, 8)).unwrap(), Image::new(8, 8, vec![0; 64]));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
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
        let wanted = Wanted { path: "/none".into(), size: (1, 1), tint: None };
        reader.read(wanted.clone());
        assert_eq!(told.recv().unwrap(), (wanted, None));
    }
}
