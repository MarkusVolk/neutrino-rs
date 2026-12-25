//! Drawings, by nanosvg.

use nn_ui::{Image, Inks};
use std::ffi::{c_char, c_int, c_void};
use std::io::{self, ErrorKind};

unsafe extern "C" {
    fn nn_svg_open(text: *mut c_char, w: *mut f32, h: *mut f32) -> *mut c_void;
    fn nn_svg_draw(image: *mut c_void, scale: f32, to: *mut u8, w: c_int, h: c_int) -> c_int;
    fn nn_svg_close(image: *mut c_void);
}

/// The icons are drawn in the first two colours, and set off against what is behind them by the third.
const TEXT: &[u8; 7] = b"#e8eaee";
const INACTIVE: &[u8; 7] = b"#8f96a1";
const HALO: &[u8; 7] = b"#010203";
const SWITCH: &[u8; 7] = b"#6ea57c";
const INACTIVE_SWITCH: &[u8; 7] = b"#4d6b56";

/// A drawing in none of these colours stays as it is.
pub fn coloured(mut text: Vec<u8>, inks: Inks, is_switch: bool) -> Vec<u8> {
    if !is_switch && !text.windows(7).any(|part| part == TEXT || part == INACTIVE) {
        return text;
    }
    let [_, r, g, b] = inks.text.to_be_bytes().map(u32::from);
    let halo = if (r * 299 + g * 587 + b * 114) / 1000 > 128 { 0 } else { 0xff_ffff };
    let to = |rgb: u32| format!("#{:06x}", rgb & 0xff_ffff).into_bytes();
    let mut changes = vec![(TEXT, to(inks.text)), (INACTIVE, to(inks.inactive)), (HALO, to(halo))];
    if is_switch {
        changes.extend([(SWITCH, to(inks.switch)), (INACTIVE_SWITCH, to(inks.inactive_switch))]);
    }
    let mut at = 0;
    while let Some(part) = text.get_mut(at..at + 7) {
        match changes.iter().find(|(from, _)| part == *from) {
            Some((_, to)) => {
                part.copy_from_slice(to);
                at += 7;
            }
            None => at += 1,
        }
    }
    text
}

struct Drawing(*mut c_void);

impl Drop for Drawing {
    fn drop(&mut self) {
        // SAFETY: made by nn_svg_open
        unsafe { nn_svg_close(self.0) }
    }
}

/// `fit` says how large it is to be. The edges of nanosvg are coarse, so small ones are drawn larger first.
pub fn draw(mut text: Vec<u8>, fit: impl FnOnce((f32, f32)) -> (usize, usize)) -> io::Result<Image> {
    if !text.windows(4).any(|part| part == b"<svg") {
        return Err(ErrorKind::Unsupported.into());
    }
    text.push(0);
    let (mut w, mut h) = (0.0, 0.0);
    // SAFETY: the text ends with a zero and is ours to be written to
    let drawing = Drawing(unsafe { nn_svg_open(text.as_mut_ptr().cast(), &mut w, &mut h) });
    if drawing.0.is_null() || !(w >= 1.0 && h >= 1.0 && w.is_finite() && h.is_finite()) {
        return Err(ErrorKind::InvalidData.into());
    }
    let (to_w, to_h) = fit((w, h));
    let finer = match to_w * to_h {
        ..=0x4000 => 4,
        0x4001..=0x4_0000 => 2,
        _ => 1,
    };
    let (big_w, big_h) = (to_w * finer, to_h * finer);
    let mut rgba = vec![0; big_w * big_h * 4];
    let scale = (big_w as f32 / w).min(big_h as f32 / h);
    // SAFETY: the buffer holds as many pixels as are said
    if unsafe { nn_svg_draw(drawing.0, scale, rgba.as_mut_ptr(), big_w as c_int, big_h as c_int) } == 0 {
        return Err(ErrorKind::OutOfMemory.into());
    }
    let pixels = rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])).collect();
    Ok(Image::new(big_w, big_h, pixels).scaled(to_w, to_h))
}
