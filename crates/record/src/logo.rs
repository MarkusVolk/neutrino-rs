//! The private channels hide their logo during commercials: where it is missing for some time, there is a break. The
//! logo is learnt from the recording itself, as what stays in a corner while the picture moves, and is kept for the
//! next recording of the channel.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// A pixel belongs to the logo if it is an edge in this share of the pictures.
const LOGO_SHARE: f32 = 0.45;
const MIN_LOGO_PIXELS: usize = 30;
/// Both directions of the Sobel operator together, from which on a pixel is an edge.
const EDGE: i32 = 80;
/// The share of the edges of the logo that are seen, less that of the edges around it, so that a busy picture does not
/// count as the logo: it is there above HIGH and gone below LOW. The median of so many pictures on both sides counts,
/// as single ones fail at cuts and in dark scenes.
const HIGH: f32 = 0.15;
const LOW: f32 = 0.08;
const MEDIAN: usize = 10;
/// How far the surroundings of the logo reach.
const AROUND: usize = 6;
/// At the end of a break some channels shrink the last commercial into a frame of their own, with the logo and a
/// countdown: two borders that meet stand still, in colour, while the picture moves.
const BORDER: usize = 7;
const STILL: u8 = 6;
const STILL_SHARE: f32 = 0.85;
/// Darker ones are bars, no frame.
const DARK: u64 = 40;
/// Such a frame begins this close to where the logo is back, in seconds, and goes on without longer gaps.
const FRAME_BEFORE: u32 = 15;
const FRAME_AFTER: u32 = 5;
const FRAME_GAP: u32 = 3;
/// A logo for less than this is a trailer of the channel in a break, a shorter gap in it a dark scene.
const MIN_ON: u32 = 10;
const MIN_OFF: u32 = 20;
/// Gaps of at least this length are one break if they are close together.
const MIN_PIECE: u32 = 30;
const MERGE_GAP: u32 = 90;
/// Of a break as a whole.
const MIN_BREAK: u32 = 90;
const MAX_BREAK: u32 = 15 * 60;

/// In seconds from the start of the recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Break {
    pub start: u32,
    pub length: u32,
}

/// The brightness of a picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Luma {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Luma {
    /// In the format PGM, as it stands in a file; None at the end.
    fn read(from: &mut impl BufRead) -> io::Result<Option<(Self, String)>> {
        let mut comment = String::new();
        let mut fields = Vec::new();
        while fields.len() < 4 {
            let mut line = String::new();
            if from.take(200).read_line(&mut line)? == 0 {
                return if fields.is_empty() { Ok(None) } else { Err(ErrorKind::UnexpectedEof.into()) };
            }
            match line.strip_prefix('#') {
                Some(text) => comment = text.trim().to_owned(),
                None => fields.extend(line.split_whitespace().map(str::to_owned)),
            }
        }
        let number = |i: usize| fields.get(i).and_then(|field| field.parse::<usize>().ok());
        let size = number(1).zip(number(2)).filter(|(w, h)| (1..=4096).contains(w) && (1..=4096).contains(h));
        let (Some((width, height)), Some(255), "P5", 4) = (size, number(3), fields[0].as_str(), fields.len()) else {
            return Err(ErrorKind::InvalidData.into());
        };
        let mut pixels = vec![0; width * height];
        from.read_exact(&mut pixels)?;
        Ok(Some((Self { width, height, pixels }, comment)))
    }

    fn row(&self, y: usize) -> &[u8] {
        &self.pixels[y * self.width..][..self.width]
    }

    /// The size of a corner.
    fn corner_size(&self) -> (usize, usize) {
        (self.width / 4, self.height / 5)
    }

    /// The pixels of a corner that are edges. The corners count from the left and from the top.
    fn edges(&self, corner: usize) -> Bits {
        let (width, height) = self.corner_size();
        let left = if corner & 1 != 0 { self.width - width } else { 0 };
        let top = if corner & 2 != 0 { self.height - height } else { 0 };
        let mut edges = Bits::new(width * height);
        for y in top.max(1)..(top + height).min(self.height.saturating_sub(1)) {
            let [a, b, c] = [y - 1, y, y + 1].map(|y| self.row(y));
            for x in left.max(1)..(left + width).min(self.width - 1) {
                let at = |row: &[u8], x: usize| i32::from(row[x]);
                let across =
                    at(a, x + 1) + 2 * at(b, x + 1) + at(c, x + 1) - at(a, x - 1) - 2 * at(b, x - 1) - at(c, x - 1);
                let down = at(c, x - 1) + 2 * at(c, x) + at(c, x + 1) - at(a, x - 1) - 2 * at(a, x) - at(a, x + 1);
                if across.abs() + down.abs() > EDGE {
                    edges.set((y - top) * width + x - left);
                }
            }
        }
        edges
    }

    /// Whether the bottom and one side stand still against the picture before, and are no black bars.
    fn is_framed(&self, before: &Self) -> bool {
        if (before.width, before.height) != (self.width, self.height) || self.width.min(self.height) < BORDER {
            return false;
        }
        let (side, bottom) = (self.width / BORDER, self.height - self.height / BORDER);
        let stands = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
            let (mut same, mut sum) = (0_usize, 0_u64);
            let count = xs.len() * ys.len();
            for y in ys {
                for (now, old) in self.row(y)[xs.clone()].iter().zip(&before.row(y)[xs.clone()]) {
                    same += usize::from(now.abs_diff(*old) < STILL);
                    sum += u64::from(*now);
                }
            }
            count > 0 && same as f32 / count as f32 >= STILL_SHARE && sum / count as u64 >= DARK
        };
        stands(0..self.width, bottom..self.height)
            && (stands(0..side, 0..bottom) || stands(self.width - side..self.width, 0..bottom))
    }
}

/// One for each pixel of a corner. A long recording has thousands of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(count: usize) -> Self {
        Self(vec![0; count.div_ceil(64)])
    }

    fn set(&mut self, at: usize) {
        self.0[at / 64] |= 1 << (at % 64);
    }

    fn has(&self, at: usize) -> bool {
        self.0[at / 64] >> (at % 64) & 1 != 0
    }

    fn count(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    /// The share of these that are in the other ones, too.
    fn share_in(&self, other: &Self) -> f32 {
        let both: usize = self.0.iter().zip(&other.0).map(|(a, b)| (a & b).count_ones() as usize).sum();
        both as f32 / self.count().max(1) as f32
    }
}

/// What is kept of a picture.
struct Sample {
    second: u32,
    size: (usize, usize),
    corners: [Bits; 4],
    is_framed: bool,
}

struct Logo {
    corner: usize,
    /// Of the pictures.
    size: (usize, usize),
    /// Of the corner.
    width: usize,
    height: usize,
    pixels: Bits,
    around: Bits,
}

impl Logo {
    fn new(corner: usize, size: (usize, usize), (width, height): (usize, usize), pixels: Bits) -> Option<Self> {
        if pixels.count() < MIN_LOGO_PIXELS {
            return None;
        }
        let set = || (0..width * height).filter(|at| pixels.has(*at)).map(|at| (at % width, at / width));
        let (left, right) = (set().map(|(x, _)| x).min()?, set().map(|(x, _)| x).max()?);
        let (top, bottom) = (set().map(|(_, y)| y).min()?, set().map(|(_, y)| y).max()?);
        let mut around = Bits::new(width * height);
        for y in top.saturating_sub(AROUND)..=(bottom + AROUND).min(height - 1) {
            for x in left.saturating_sub(AROUND)..=(right + AROUND).min(width - 1) {
                if !pixels.has(y * width + x) {
                    around.set(y * width + x);
                }
            }
        }
        Some(Self { corner, size, width, height, pixels, around })
    }

    /// What stays an edge in a corner while the picture changes.
    fn learn(samples: &[Sample]) -> Option<Self> {
        let size = samples.first()?.size;
        let (width, height) = (size.0 / 4, size.1 / 5);
        let fits: Vec<&Sample> = samples.iter().filter(|sample| sample.size == size).collect();
        let logos = (0..4).filter_map(|corner| {
            let mut counts = vec![0_u32; width * height];
            for sample in &fits {
                let edges = &sample.corners[corner];
                counts.iter_mut().enumerate().for_each(|(at, count)| *count += u32::from(edges.has(at)));
            }
            let mut is_logo: Vec<bool> =
                counts.iter().map(|count| *count as f32 >= LOGO_SHARE * fits.len() as f32).collect();
            // a line through the whole corner is the border of a narrow picture
            for x in 0..width {
                if (0..height).filter(|y| is_logo[y * width + x]).count() > height * 8 / 10 {
                    (0..height).for_each(|y| is_logo[y * width + x] = false);
                }
            }
            for row in is_logo.chunks_mut(width) {
                if row.iter().filter(|is| **is).count() > width * 8 / 10 {
                    row.fill(false);
                }
            }
            let mut pixels = Bits::new(width * height);
            is_logo.iter().enumerate().filter(|(_, is)| **is).for_each(|(at, _)| pixels.set(at));
            Self::new(corner, size, (width, height), pixels)
        });
        logos.max_by_key(|logo| logo.pixels.count())
    }

    /// How much of it is seen.
    fn score(&self, sample: &Sample) -> f32 {
        if sample.size != self.size {
            return 0.0;
        }
        let edges = &sample.corners[self.corner];
        self.pixels.share_in(edges) - self.around.share_in(edges)
    }

    /// Of an earlier recording, as the old program keeps it, too.
    fn load(file: &Path) -> Option<Self> {
        let (picture, comment) = Luma::read(&mut BufReader::new(File::open(file).ok()?)).ok()??;
        let (corner, size) = comment.strip_prefix("corner ")?.split_once(" frame ")?;
        let (width, height) = size.split_once('x')?;
        let corner = corner.parse().ok().filter(|corner| *corner < 4)?;
        let size: (usize, usize) = (width.parse().ok()?, height.parse().ok()?);
        if (picture.width, picture.height) != (size.0 / 4, size.1 / 5) {
            return None;
        }
        let mut pixels = Bits::new(picture.pixels.len());
        picture.pixels.iter().enumerate().filter(|(_, value)| **value > 127).for_each(|(at, _)| pixels.set(at));
        Self::new(corner, size, (picture.width, picture.height), pixels)
    }

    fn save(&self, file: &Path) -> io::Result<()> {
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
        let part = file.with_extension("part");
        let mut out = File::create(&part)?;
        let (frame_width, frame_height) = self.size;
        let (corner, width, height) = (self.corner, self.width, self.height);
        write!(out, "P5\n# corner {corner} frame {frame_width}x{frame_height}\n{width} {height}\n255\n")?;
        let pixels: Vec<u8> = (0..width * height).map(|at| if self.pixels.has(at) { 255 } else { 0 }).collect();
        out.write_all(&pixels)?;
        fs::rename(part, file)
    }
}

/// A time with or without the logo.
#[derive(Clone, Copy, Debug)]
struct Run {
    on: bool,
    from: u32,
    to: u32,
}

fn runs(times: &[(u32, f32)]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut on = true;
    for (at, (second, _)) in times.iter().enumerate() {
        let near = &times[at.saturating_sub(MEDIAN)..(at + MEDIAN + 1).min(times.len())];
        let mut near: Vec<f32> = near.iter().map(|(_, score)| *score).collect();
        near.sort_by(f32::total_cmp);
        let score = near[near.len() / 2];
        on = if on { score >= LOW } else { score > HIGH };
        if let Some(run) = runs.last_mut() {
            run.to = *second;
        }
        if runs.last().is_none_or(|run| run.on != on) {
            runs.push(Run { on, from: *second, to: *second });
        }
    }
    runs
}

/// Those that are too short become what is around them.
fn smooth(runs: &[Run], on: bool, shortest: u32) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for (at, run) in runs.iter().enumerate() {
        let is_inside = at > 0 && at + 1 < runs.len();
        let is_short = run.on == on && run.to - run.from < shortest && is_inside;
        let on = run.on != is_short;
        match out.last_mut().filter(|last| last.on == on) {
            Some(last) => last.to = run.to,
            None => out.push(Run { on, ..*run }),
        }
    }
    out
}

fn breaks(samples: &[Sample], logo: &Logo) -> Vec<Break> {
    let times: Vec<(u32, f32)> = samples.iter().map(|sample| (sample.second, logo.score(sample))).collect();
    let runs = smooth(&smooth(&runs(&times), true, MIN_ON), false, MIN_OFF);
    let mut breaks: Vec<Break> = Vec::new();
    for run in runs.iter().filter(|run| !run.on && run.to - run.from >= MIN_PIECE) {
        match breaks.last_mut().filter(|last| run.from - (last.start + last.length) < MERGE_GAP) {
            Some(last) => last.length = run.to - last.start,
            None => breaks.push(Break { start: run.from, length: run.to - run.from }),
        }
    }
    breaks.retain(|found| (MIN_BREAK..=MAX_BREAK).contains(&found.length));
    for found in &mut breaks {
        found.length = framed_until(samples, found.start + found.length) - found.start;
    }
    breaks
}

/// The end of the frame with the countdown that follows on the end of a break, or that end.
fn framed_until(samples: &[Sample], end: u32) -> u32 {
    let mut last: Option<u32> = None;
    for sample in samples.iter().skip_while(|sample| sample.second + FRAME_BEFORE < end) {
        let is_gap = last.is_none_or(|last| sample.second - last > FRAME_GAP);
        // one that has begun in time goes on; a new one has to begin in time
        if is_gap && (sample.second > end + FRAME_AFTER || last.is_some_and(|last| last > end)) {
            break;
        }
        if sample.is_framed {
            last = Some(sample.second);
        }
    }
    last.map_or(end, |last| last.max(end))
}

/// One picture for each second. Between two whole pictures of the recording the first one comes again.
fn samples(from: &mut impl BufRead) -> io::Result<Vec<Sample>> {
    let mut samples = Vec::new();
    let mut before = Luma::default();
    let mut second = 0;
    while let Some((picture, _)) = Luma::read(from)? {
        if picture != before {
            samples.push(Sample {
                second,
                size: (picture.width, picture.height),
                corners: std::array::from_fn(|corner| picture.edges(corner)),
                is_framed: picture.is_framed(&before),
            });
            before = picture;
        }
        second += 1;
    }
    Ok(samples)
}

/// Finds the breaks in the pictures. `kept` is where the logo of the channel is, or will be.
fn find(samples: &[Sample], kept: &Path) -> Vec<Break> {
    let is_shown = |logo: &Logo| {
        let shown = samples.iter().filter(|sample| logo.score(sample) > HIGH).count();
        shown * 10 >= samples.len() * 3
    };
    let known = Logo::load(kept).filter(is_shown);
    let logo = known.or_else(|| {
        let logo = Logo::learn(samples)?;
        if let Err(e) = logo.save(kept) {
            eprintln!("[marks] {}: {e}", kept.display());
        }
        Some(logo)
    });
    logo.map_or(Vec::new(), |logo| breaks(samples, &logo))
}

/// Reads a whole recording, which takes minutes. Nobody is to notice it.
pub fn find_breaks(movie: &Path, kept: &Path) -> io::Result<Vec<Break>> {
    // as small as the old program looks at them, so that their logos fit
    const SMALL: &str = "fps=1,scale=trunc(iw/max(2\\,trunc(iw/400))):trunc(ih/max(2\\,trunc(iw/400))):flags=neighbor,\
        format=yuv420p,extractplanes=y";
    let mut command = Command::new("nice");
    command.args(["-n", "19", "ffmpeg", "-nostdin", "-loglevel", "error", "-threads", "1"]);
    command.args(["-skip_frame", "nokey", "-skip_loop_filter", "all"]).arg("-i").arg(movie);
    command.args(["-map", "0:v:0", "-vf", SMALL, "-c:v", "pgm", "-f", "image2pipe", "-"]);
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let samples =
        child.stdout.take().map_or(Ok(Vec::new()), |out| samples(&mut BufReader::with_capacity(1 << 17, out)));
    if samples.is_err() {
        let _ = child.kill();
    }
    child.wait()?;
    Ok(find(&samples?, kept))
}

#[cfg(test)]
mod tests;
