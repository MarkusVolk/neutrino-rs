//! Plays PIDs without tuning (HAL_TSDMX_FILE gives the stream), draws a bar over the picture and
//! saves what the screen shows: live <video pid> <mpeg2|h264|hevc> <audio pid> <out.ppm>
use nn_hal::{AudioCodec, Hal, Live, Rect, VideoCodec};
use std::io::Write;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().collect();
    let codec = match a[2].as_str() {
        "mpeg2" => VideoCodec::Mpeg2,
        "hevc" => VideoCodec::Hevc,
        _ => VideoCodec::H264,
    };
    let pid = a[1].parse()?;
    let mut hal = Hal::open()?;
    hal.set_volume(0);
    let (w, h);
    {
        let (pixels, width, height, stride) = hal.osd();
        (w, h) = (width, height);
        pixels.fill(0);
        for row in pixels.chunks_mut(stride).skip(height * 4 / 5).take(height / 10) {
            row[width / 10..width * 9 / 10].fill(0xc0204080);
        }
    }
    hal.blit(Rect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 });
    let start = Instant::now();
    let audio = Some((a[3].parse()?, AudioCodec::Mpeg));
    hal.live_start(&Live { frontend: 0, pcr: pid, video: Some((pid, codec)), audio });
    while hal.video_size().is_none() && start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("osd {w}x{h}, video {:?} after {} ms", hal.video_size(), start.elapsed().as_millis());
    std::thread::sleep(Duration::from_secs(2));
    if let Some((bgra, w, h)) = hal.screenshot() {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&a[4])?);
        writeln!(out, "P6 {w} {h} 255")?;
        for p in bgra.as_chunks::<4>().0 {
            out.write_all(&[p[2], p[1], p[0]])?;
        }
    }
    Ok(())
}
