//! Drawings, by resvg.

use nn_ui::{Image, Inks};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Resolvers, Tree};
use std::io::{self, ErrorKind};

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

/// `fit` says how large it is to be. Other files a drawing names are not opened.
pub fn draw(text: &[u8], fit: impl FnOnce((f32, f32)) -> (usize, usize)) -> io::Result<Image> {
    if !text.windows(4).any(|part| part == b"<svg") {
        return Err(ErrorKind::Unsupported.into());
    }
    let image_href = ImageHrefResolver { resolve_string: Box::new(|_, _, _| None), ..Default::default() };
    let resolvers = Resolvers { image_href };
    let tree = Tree::from_data(text, &Options::default(), &resolvers).map_err(crate::broken)?;
    let size = tree.size();
    let (w, h) = fit((size.width(), size.height()));
    let mut to = Pixmap::new(w as u32, h as u32).ok_or(ErrorKind::OutOfMemory)?;
    let scale = (w as f32 / size.width()).min(h as f32 / size.height());
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut to.as_mut());
    let straight = to.pixels().iter().map(|pixel| pixel.demultiply());
    let pixels = straight.map(|p| u32::from_be_bytes([p.alpha(), p.red(), p.green(), p.blue()])).collect();
    Ok(Image::new(w, h, pixels))
}
