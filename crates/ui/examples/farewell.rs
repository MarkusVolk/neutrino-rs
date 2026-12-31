//! Writes the pictures of the shutdown to stdout, as they come 50 times a second: `farewell <raw RGB, 1920x1080>`.

use nn_ui::farewell::Farewell;
use nn_ui::{Canvas, Image};
use std::io::Write;
use std::time::Duration;

fn main() -> std::io::Result<()> {
    let raw = std::fs::read(std::env::args().nth(1).expect("a file"))?;
    let pixels = raw.as_chunks::<3>().0.iter().map(|[r, g, b]| u32::from_be_bytes([255, *r, *g, *b])).collect();
    let mut farewell = Farewell::new(Image::new(1920, 1080, pixels), None);
    let mut screen = vec![0_u32; 1920 * 1080];
    for i in 0.. {
        let goes_on = farewell.draw(&mut Canvas::new(&mut screen, 1920, 1080, 1920), Duration::from_millis(20) * i);
        std::io::stdout().write_all(&screen.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>())?;
        if !goes_on {
            break;
        }
    }
    Ok(())
}
