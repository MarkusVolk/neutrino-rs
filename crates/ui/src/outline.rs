//! Turns the outline of a glyph into the share of each pixel it covers.

use crate::canvas::Mask;

#[derive(Clone, Copy, Default)]
struct Point {
    x: f32,
    y: f32,
}

/// Collects an outline as straight lines in pixels, y downwards from the baseline.
pub(crate) struct Outline {
    /// Across and up.
    scale: (f32, f32),
    start: Point,
    pen: Point,
    lines: Vec<(Point, Point)>,
}

impl Outline {
    pub fn new(scale: (f32, f32)) -> Self {
        Self { scale, start: Point::default(), pen: Point::default(), lines: Vec::new() }
    }

    fn point(&self, x: f32, y: f32) -> Point {
        Point { x: x * self.scale.0, y: -y * self.scale.1 }
    }

    fn line(&mut self, to: Point) {
        self.lines.push((self.pen, to));
        self.pen = to;
    }

    /// Follows a curve in steps short enough for its size.
    fn curve(&mut self, length: f32, at: impl Fn(f32) -> Point) {
        let steps = (length.sqrt() * 2.0).ceil().clamp(2.0, 32.0) as usize;
        for i in 1..=steps {
            self.line(at(i as f32 / steps as f32));
        }
    }

    /// The covered pixels, with the column and line of the first one.
    pub fn mask(self) -> (Mask, i32, i32) {
        let ends = || self.lines.iter().flat_map(|l| [l.0, l.1]);
        let min = |f: fn(Point) -> f32| ends().map(f).fold(f32::MAX, f32::min).floor();
        let max = |f: fn(Point) -> f32| ends().map(f).fold(f32::MIN, f32::max).ceil();
        if self.lines.is_empty() {
            return (Mask::default(), 0, 0);
        }
        let (left, top) = (min(|p| p.x), min(|p| p.y));
        let w = (max(|p| p.x) - left) as usize;
        let h = (max(|p| p.y) - top) as usize;

        // Each line leaves in the pixels it crosses how much the cover changes
        // there from left to right; the running sum is the cover itself. One
        // more pixel per row takes the change right of the last one.
        let row = w + 2;
        let mut change = vec![0f32; row * h];
        let shift = |p: Point| Point { x: p.x - left, y: p.y - top };
        for &(a, b) in &self.lines {
            add_line(&mut change, row, shift(a), shift(b));
        }
        let mut cover = Vec::with_capacity(w * h);
        for line in change.chunks_exact(row) {
            let mut sum = 0.0;
            cover.extend(line[..w].iter().map(|c| {
                sum += c;
                (sum.abs().min(1.0) * 255.0 + 0.5) as u8
            }));
        }
        let mask = Mask { w: w as i32, h: h as i32, cover: cover.into() };
        (mask, left as i32, top as i32)
    }
}

fn add_line(change: &mut [f32], row: usize, a: Point, b: Point) {
    if a.y == b.y {
        return;
    }
    let (sign, a, b) = if a.y < b.y { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (b.x - a.x) / (b.y - a.y);
    let rows = change.len() / row;
    for y in a.y as usize..(b.y.ceil() as usize).min(rows) {
        let from = a.y.max(y as f32);
        let to = b.y.min(y as f32 + 1.0);
        let part = (to - from) * sign;
        let x0 = a.x + (from - a.y) * slope;
        let x1 = a.x + (to - a.y) * slope;
        let (x0, x1) = (x0.min(x1).max(0.0), x0.max(x1).max(0.0));
        let line = &mut change[y * row..(y + 1) * row];
        let first = x0 as usize;
        // the area right of the line up to the right side of a pixel, so far
        let mut before = 0.0;
        let last = (x1 as usize).min(row - 2);
        for (x, change) in line.iter_mut().enumerate().take(last + 1).skip(first) {
            let right = x as f32 + 1.0;
            let covered = if x1 <= right && x == first {
                right - (x0 + x1) / 2.0
            } else {
                // of a slanted piece that goes on: a triangle, then a full pixel less its rest
                let inside = |x: f32| (x.clamp(x0, x1) - x0) / (x1 - x0);
                let (s, e) = (inside(right - 1.0), inside(right));
                let entry = x0.max(right - 1.0);
                let exit = x1.min(right);
                s + (e - s) * (right - (entry + exit) / 2.0)
            };
            *change += part * (covered - before);
            before = covered;
        }
        line[last + 1] += part * (1.0 - before);
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pen = self.point(x, y);
        self.start = self.pen;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(self.point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.pen, self.point(x1, y1), self.point(x, y));
        self.curve(distance(a, b) + distance(b, c), |t| {
            let (p, q, r) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            Point { x: p * a.x + q * b.x + r * c.x, y: p * a.y + q * b.y + r * c.y }
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b) = (self.pen, self.point(x1, y1));
        let (c, d) = (self.point(x2, y2), self.point(x, y));
        self.curve(distance(a, b) + distance(b, c) + distance(c, d), |t| {
            let u = 1.0 - t;
            let (p, q, r, s) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            Point { x: p * a.x + q * b.x + r * c.x + s * d.x, y: p * a.y + q * b.y + r * c.y + s * d.y }
        });
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttf_parser::OutlineBuilder;

    fn shape(points: &[(f32, f32)]) -> (Mask, i32, i32) {
        let mut o = Outline::new((1.0, 1.0));
        o.move_to(points[0].0, points[0].1);
        for p in &points[1..] {
            o.line_to(p.0, p.1);
        }
        o.close();
        o.mask()
    }

    fn area(m: &Mask) -> f32 {
        m.cover.iter().map(|&c| c as f32 / 255.0).sum()
    }

    #[test]
    fn boxes() {
        let (m, x, y) = shape(&[(1.0, 0.0), (3.0, 0.0), (3.0, 2.0), (1.0, 2.0)]);
        assert_eq!((m.w, m.h, x, y), (2, 2, 1, -2));
        assert_eq!(*m.cover, [255; 4]);
        let (m, ..) = shape(&[(0.5, 0.0), (1.5, 0.0), (1.5, 1.0), (0.5, 1.0)]);
        assert_eq!(*m.cover, [128, 128]);
    }

    #[test]
    fn slanted_lines_cover_the_right_area() {
        for points in [
            [(0.0, 0.0), (10.0, 0.0), (0.0, 10.0)],
            [(0.3, 0.2), (9.7, 1.1), (4.4, 2.9)],
            [(-3.2, -4.5), (17.1, 0.4), (-1.0, 8.8)],
            [(0.0, 0.0), (0.4, 9.0), (0.9, 0.1)],
        ] {
            let [a, b, c] = points;
            let exact = ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)) / 2.0;
            let (m, ..) = shape(&points);
            let got = area(&m);
            assert!((got - exact.abs()).abs() < 0.15, "{got} for {exact}");
        }
    }

    #[test]
    fn curves_and_holes() {
        // a disc of radius 8 by four quadratic curves, with a square cut out
        let mut o = Outline::new((1.0, 1.0));
        let r = 8.0;
        o.move_to(r, 0.0);
        for (cx, cy, x, y) in [(r, r, 0.0, r), (-r, r, -r, 0.0), (-r, -r, 0.0, -r), (r, -r, r, 0.0)] {
            o.quad_to(cx, cy, x, y);
        }
        o.close();
        o.move_to(-1.0, -1.0);
        o.line_to(-1.0, 1.0);
        o.line_to(1.0, 1.0);
        o.line_to(1.0, -1.0);
        o.close();
        let (m, ..) = o.mask();
        // four parabolas hold 10/3 r²
        let exact = 10.0 / 3.0 * r * r - 4.0;
        assert!((area(&m) - exact).abs() < 2.0, "{}", area(&m));
        assert_eq!(m.cover[(7 * m.w + 7) as usize], 0);
    }

    #[test]
    fn nothing() {
        assert_eq!(Outline::new((1.0, 1.0)).mask().0.w, 0);
        let (m, ..) = shape(&[(0.0, 0.0), (5.0, 0.0)]);
        assert_eq!(m.cover.len(), 0);
    }
}
