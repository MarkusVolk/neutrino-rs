//! Pictures in the output of a program: https://vt100.net/docs/vt3xx-gp/chapter14.html

/// ARGB; what nobody has drawn is 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Data,
    Colour,
    Repeat,
    Raster,
}

const COLOURS: usize = 1024;

pub struct Sixel {
    command: Command,
    numbers: Vec<usize>,
    palette: Vec<u32>,
    colour: usize,
    repeat: usize,
    x: usize,
    y: usize,
    /// The size as far as anything was drawn, and as the picture gave it.
    drawn: (usize, usize),
    given: (usize, usize),
    most: (usize, usize),
    /// How long the lines of `pixels` are.
    stride: usize,
    pixels: Vec<u32>,
    transparent: bool,
}

/// In percent.
fn rgb(r: usize, g: usize, b: usize) -> u32 {
    let part = |p: usize| (p.min(100) * 255 / 100) as u32;
    0xff00_0000 | part(r) << 16 | part(g) << 8 | part(b)
}

/// Hue 0 is blue, 120 red and 240 green.
fn hls(h: usize, l: usize, s: usize) -> u32 {
    let hue = ((h + 240) % 360) as f32 / 60.0;
    let light = l.min(100) as f32 / 100.0;
    let c = (1.0 - (2.0 * light - 1.0).abs()) * s.min(100) as f32 / 100.0;
    let x = c * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let percent = |v: f32| ((v + light - c / 2.0) * 100.0).round() as usize;
    rgb(percent(r), percent(g), percent(b))
}

impl Sixel {
    /// `head` is what comes before the `q`; the picture ends at `most`.
    pub fn new(head: &[u8], most: (usize, usize)) -> Self {
        const VT340: [(usize, usize, usize); 16] = [
            (0, 0, 0),
            (20, 20, 80),
            (80, 13, 13),
            (20, 80, 20),
            (80, 20, 80),
            (20, 80, 80),
            (80, 80, 20),
            (53, 53, 53),
            (26, 26, 26),
            (33, 33, 60),
            (60, 26, 26),
            (33, 60, 33),
            (60, 33, 60),
            (33, 60, 60),
            (60, 60, 33),
            (80, 80, 80),
        ];
        let mut palette: Vec<u32> = VT340.iter().map(|&(r, g, b)| rgb(r, g, b)).collect();
        palette.resize(COLOURS, rgb(0, 0, 0));
        Self {
            command: Command::Data,
            numbers: Vec::new(),
            palette,
            colour: 0,
            repeat: 1,
            x: 0,
            y: 0,
            drawn: (0, 0),
            given: (0, 0),
            most,
            stride: 0,
            pixels: Vec::new(),
            transparent: head.split(|b| *b == b';').nth(1) == Some(b"1"),
        }
    }

    /// Room for a picture of this size.
    fn reserve(&mut self, width: usize, height: usize) {
        if width > self.stride {
            // without a given size it grows step by step
            let stride = width.max(self.stride * 3 / 2).min(self.most.0);
            let mut wider = Vec::with_capacity(stride * height);
            for line in self.pixels.chunks_exact(self.stride.max(1)) {
                wider.extend_from_slice(line);
                wider.resize(wider.len() + stride - self.stride, 0);
            }
            (self.pixels, self.stride) = (wider, stride);
        }
        if self.pixels.len() < self.stride * height {
            self.pixels.resize(self.stride * height, 0);
        }
    }

    fn end_command(&mut self) {
        let command = std::mem::replace(&mut self.command, Command::Data);
        let number = |at: usize| self.numbers.get(at).copied().unwrap_or(0);
        match command {
            Command::Data => {}
            Command::Repeat => self.repeat = number(0).max(1),
            Command::Colour => {
                let at = number(0) % COLOURS;
                let of = (number(2), number(3), number(4));
                match number(1) {
                    1 if self.numbers.len() > 4 => self.palette[at] = hls(of.0, of.1, of.2),
                    2 if self.numbers.len() > 4 => self.palette[at] = rgb(of.0, of.1, of.2),
                    _ => {}
                }
                self.colour = at;
            }
            Command::Raster if self.numbers.len() > 3 => {
                self.given = (number(2).min(self.most.0), number(3).min(self.most.1));
                self.reserve(self.given.0, self.given.1);
            }
            Command::Raster => {}
        }
    }

    fn paint(&mut self, bits: u8) {
        let wanted = std::mem::replace(&mut self.repeat, 1);
        let count = wanted.min(self.most.0.saturating_sub(self.x));
        if self.y < self.most.1 && count > 0 {
            if bits != 0 {
                let height = (self.y + 8 - bits.leading_zeros() as usize).min(self.most.1);
                self.reserve(self.x + count, height);
                for y in (self.y..height).filter(|y| bits >> (y - self.y) & 1 == 1) {
                    let from = y * self.stride + self.x;
                    self.pixels[from..from + count].fill(self.palette[self.colour]);
                }
                self.drawn.1 = self.drawn.1.max(height);
            }
            self.drawn.0 = self.drawn.0.max(self.x + count);
        }
        self.x = self.x.saturating_add(wanted);
    }

    pub fn feed(&mut self, byte: u8) {
        if self.command != Command::Data {
            match byte {
                b'0'..=b'9' => {
                    let digit = usize::from(byte - b'0');
                    match self.numbers.last_mut() {
                        Some(number) => *number = (*number * 10 + digit).min(99_999),
                        None => self.numbers.push(digit),
                    }
                    return;
                }
                b';' => {
                    if self.numbers.is_empty() {
                        self.numbers.push(0);
                    }
                    if self.numbers.len() < 5 {
                        self.numbers.push(0);
                    }
                    return;
                }
                _ => self.end_command(),
            }
        }
        let command = match byte {
            b'#' => Command::Colour,
            b'!' => Command::Repeat,
            b'"' => Command::Raster,
            b'$' => return self.x = 0,
            b'-' => {
                self.x = 0;
                self.y = self.y.saturating_add(6);
                return;
            }
            b'?'..=b'~' => return self.paint(byte - b'?'),
            _ => return,
        };
        self.command = command;
        self.numbers.clear();
    }

    /// Cut to its size. What nobody has drawn gets the colour of the ground, unless it is to be transparent.
    pub fn finish(mut self, ground: u32) -> Option<Picture> {
        self.end_command();
        let (width, height) = (self.drawn.0.max(self.given.0), self.drawn.1.max(self.given.1));
        if width == 0 || height == 0 {
            return None;
        }
        self.reserve(width, height);
        let fill = if self.transparent { 0 } else { ground };
        let lines = self.pixels.chunks_exact(self.stride).take(height);
        let pixels = lines.flat_map(|line| &line[..width]).map(|p| if *p == 0 { fill } else { *p }).collect();
        Some(Picture { width, height, pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xffff_0000;

    fn read(head: &str, data: &str) -> Option<Picture> {
        let mut sixel = Sixel::new(head.as_bytes(), (20, 20));
        data.bytes().for_each(|byte| sixel.feed(byte));
        sixel.finish(1)
    }

    #[test]
    fn colours_and_repeats() {
        // the first and the third line, then a line of the next band
        let picture = read("", "#1;2;100;0;0!3D$-#1@").unwrap();
        assert_eq!((picture.width, picture.height), (3, 7));
        assert_eq!(picture.pixels[..3], [RED; 3]);
        assert_eq!(picture.pixels[3..6], [1; 3]);
        assert_eq!(picture.pixels[6..9], [RED; 3]);
        assert_eq!(picture.pixels[18..], [RED, 1, 1]);
    }

    #[test]
    fn given_size_and_transparent() {
        let picture = read("0;1", "\"1;1;5;4#1;1;120;50;100@").unwrap();
        assert_eq!((picture.width, picture.height), (5, 4));
        assert_eq!(picture.pixels[..2], [RED, 0]);
    }

    #[test]
    fn never_larger_than_allowed() {
        let picture = read("", "#1;2;100;0;0!99999~-~-~-~-~-~-!7~").unwrap();
        assert_eq!((picture.width, picture.height), (20, 20));
        assert_eq!(picture.pixels.len(), 400);
        assert_eq!(read("", "\"1;1;0;0"), None);
        assert_eq!(read("", "#1"), None);
    }
}
