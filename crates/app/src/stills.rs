//! Single pictures of a film, to see where a jump leads. The player goes on meanwhile.

use nn_ui::Image;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// In a scrambled or broken film it would be looked for to the end.
const PATIENCE: Duration = Duration::from_secs(4);
/// How often it is seen that another one is wanted.
const LOOK: Duration = Duration::from_millis(30);

/// The picture of which film and which place, and how large it may be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub film: u64,
    pub path: PathBuf,
    pub at: Duration,
    pub size: (i32, i32),
}

fn start(path: &Path, at: Duration, (w, h): (i32, i32)) -> io::Result<Child> {
    let mut command = Command::new("ffmpeg");
    // the next whole picture will do, and all that costs time is left out
    command.args(["-nostdin", "-loglevel", "quiet", "-threads", "1", "-skip_frame", "nokey"]);
    command.args(["-skip_loop_filter", "all", "-probesize", "1000000", "-analyzeduration", "500000"]);
    command.args(["-fflags", "nobuffer", "-noaccurate_seek", "-ss", &at.as_secs().to_string(), "-i"]);
    command.arg(format!("file:{}", path.display())).args(["-map", "0:v:0", "-frames:v", "1", "-vf"]);
    command.arg(format!(
        "scale=w='min({w},{h}*dar)':h='min({h},{w}/dar)':flags=fast_bilinear,format=bgra,\
         pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black"
    ));
    command.args(["-f", "rawvideo", "-"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
}

fn read(path: &Path, at: Duration, size: (i32, i32), given_up: &AtomicBool) -> io::Result<Image> {
    let mut child = start(path, at, size)?;
    let mut out = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (sender, bytes) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = sender.send(out.read_to_end(&mut bytes).map(|_| bytes));
    });
    let begun = Instant::now();
    let bytes = loop {
        match bytes.recv_timeout(LOOK) {
            Err(RecvTimeoutError::Timeout) if begun.elapsed() < PATIENCE && !given_up.load(Ordering::Relaxed) => {}
            answer => break answer,
        }
    };
    // it has ended, or it is to
    let _ = child.kill();
    child.wait()?;
    let _ = reader.join();
    let bytes = bytes.map_err(|_| io::ErrorKind::TimedOut)??;
    let (w, h) = (size.0 as usize, size.1 as usize);
    if bytes.len() != w * h * 4 {
        return Err(io::Error::other("there is no picture"));
    }
    let pixels = bytes.as_chunks().0.iter().map(|&[b, g, r, _]| u32::from_le_bytes([b, g, r, 0xff])).collect();
    Ok(Image::new(w, h, pixels))
}

/// Looks for one at a time.
#[derive(Default)]
pub struct Finder(Arc<AtomicBool>);

impl Finder {
    /// Gives up the last one if it is still looked for. Without a picture there is none at that place.
    pub fn find(
        &mut self,
        wanted: Wanted,
        tell: impl FnOnce(Wanted, Option<Image>) + Send + 'static,
    ) -> io::Result<()> {
        let given_up = Arc::default();
        std::mem::replace(&mut self.0, Arc::clone(&given_up)).store(true, Ordering::Relaxed);
        let find = move || {
            let image = read(&wanted.path, wanted.at, wanted.size, &given_up).ok();
            if !given_up.load(Ordering::Relaxed) {
                tell(wanted, image);
            }
        };
        std::thread::Builder::new().name("still".into()).spawn(find).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_a_place() {
        let path = std::env::temp_dir().join(format!("nn-still-{}.mkv", std::process::id()));
        // red, and blue from the third second on, higher than wide
        let source = "color=red:s=64x128:d=3[a];color=blue:s=64x128:d=3[b];[a][b]concat";
        let mut command = Command::new("ffmpeg");
        command.args(["-loglevel", "quiet", "-y", "-filter_complex", source, "-c:v", "mjpeg"]).arg(&path);
        if !command.status().is_ok_and(|status| status.success()) {
            return;
        }
        let read = |at| read(&path, Duration::from_secs(at), (160, 90), &AtomicBool::new(false));
        let middle = |at| {
            let image = read(at).unwrap();
            assert_eq!((image.width(), image.height(), image.pixels()[0]), (160, 90, 0xff00_0000));
            image.pixels()[45 * 160 + 80]
        };
        let (red, blue) = (middle(1), middle(4));
        assert!(red >> 16 & 0xff > 200 && red & 0xff < 50, "{red:x}");
        assert!(blue & 0xff > 200 && blue >> 16 & 0xff < 50, "{blue:x}");
        std::fs::remove_file(&path).unwrap();
        assert!(read(0).is_err());
    }
}
