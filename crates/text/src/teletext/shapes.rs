//! The smooth graphics of level 2.5, drawn as the old program does it.

/// Which pixels of a cell belong to the character, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mask {
    w: usize,
    h: usize,
    on: Vec<bool>,
}

impl Mask {
    fn new(w: usize, h: usize) -> Self {
        Self { w, h, on: vec![false; w * h] }
    }

    fn rect(mut self, x: usize, y: usize, w: usize, h: usize) -> Self {
        for row in self.on.chunks_mut(self.w).skip(y).take(h) {
            row.iter_mut().skip(x).take(w).for_each(|on| *on = true);
        }
        self
    }

    /// Lines from the left edge that grow or shrink evenly between two heights.
    fn slope(mut self, (y0, w0): (usize, usize), (y1, w1): (usize, usize), set: bool) -> Self {
        let height = y1.saturating_sub(y0).max(1);
        for (at, row) in self.on.chunks_mut(self.w).skip(y0).take(y1.saturating_sub(y0)).enumerate() {
            let length = (w0 * (height - at) + w1 * at + height / 2) / height;
            row.iter_mut().take(length).for_each(|on| *on = set);
        }
        self
    }

    fn mirrored(mut self) -> Self {
        self.on.chunks_mut(self.w).for_each(<[bool]>::reverse);
        self
    }

    fn upside_down(self) -> Self {
        let on = self.on.chunks(self.w).rev().flatten().copied().collect();
        Self { on, ..self }
    }

    fn inverted(mut self) -> Self {
        self.on.iter_mut().for_each(|on| *on = !*on);
        self
    }

    fn and(mut self, other: Self) -> Self {
        self.on.iter_mut().zip(other.on).for_each(|(on, other)| *on |= other);
        self
    }
}

pub(super) fn smooth(code: u8, w: usize, h: usize) -> Vec<bool> {
    if w == 0 || h == 0 { Vec::new() } else { mask(code, w, h).on }
}

fn mask(code: u8, w: usize, h: usize) -> Mask {
    let new = || Mask::new(w, h);
    let shape = |code| mask(code, w, h);
    // half of a line
    let thin = (h / 14).max(1);
    let (middle, center) = (w / 2, h / 2);
    let bar = |mask: Mask| mask.rect(0, h / 3, w, h / 3);
    let stripe = || new().slope((0, w * 2 / 3), (h * 2 / 3, 0), true).slope((0, w / 3), (h / 3, 0), false);
    let quarter = || new().slope((0, 1), (center, middle), true);
    match code {
        0x20..=0x25 => {
            let top = [h * 2 / 3, center, 0][usize::from(code - 0x20) / 2];
            new().slope((top, 1), (h, if code & 1 == 0 { middle } else { w }), true)
        }
        0x26..=0x2d | 0x36..=0x3d => shape(code + 0x40).inverted(),
        0x2e => new().rect(thin, 0, thin * 3 / 2, h),
        0x2f => {
            let on = (0..h).flat_map(|y| (0..w).map(move |x| (x + y) % 2 == 0)).collect();
            Mask { w, h, on }
        }
        0x30..=0x35 | 0x3e => shape(code - 0x10).mirrored(),
        0x3f => new().inverted(),
        0x40 => bar(shape(0x7e)),
        0x41 => shape(0x40).upside_down(),
        0x42 => shape(0x50).rect(middle, h / 3, w - middle, h / 3),
        0x43 => shape(0x50).rect(0, h / 3, middle, h / 3),
        0x44 => stripe().upside_down().and(stripe()),
        0x45 => shape(0x44).mirrored(),
        0x46 => shape(0x47).upside_down(),
        0x47 => stripe().mirrored().and(stripe()),
        0x48 => stripe(),
        0x49 => stripe().mirrored(),
        0x4a => stripe().upside_down(),
        0x4b => stripe().mirrored().upside_down(),
        0x4c => bar(shape(0x50)),
        0x50 => new().rect(middle.saturating_sub(thin), 0, 2 * thin, h),
        0x51 => new().rect(0, center.saturating_sub(thin), w, 2 * thin),
        0x52 => shape(0x55).mirrored().upside_down(),
        0x53 => shape(0x55).upside_down(),
        0x54 => shape(0x55).mirrored(),
        0x55 => shape(0x7e).rect(0, center.saturating_sub(thin), middle + thin, 2 * thin),
        0x56 => shape(0x57).mirrored(),
        0x57 => shape(0x55).and(shape(0x50)),
        0x58 => shape(0x59).upside_down(),
        0x59 => shape(0x7e).and(shape(0x51)),
        0x5a => shape(0x50).and(shape(0x51)),
        0x60..=0x65 | 0x70..=0x75 => shape(code - 0x40).inverted(),
        0x66..=0x6a => shape(code - 0x46).upside_down(),
        0x6b => new().rect(0, 0, w, h / 3).slope((h / 3, w), (h * 2 / 3, 1), true),
        0x6c => quarter().upside_down().and(quarter()).rect(0, center, middle, 1),
        0x6d => {
            // from both sides to the middle
            let on = (0..h).flat_map(|y| {
                let gap = if y < center { w * y / (2 * center) } else { w };
                (0..w).map(move |x| x >= gap && x + gap < w)
            });
            Mask { w, h, on: on.collect() }
        }
        0x76..=0x7c => shape(code - 0x10).mirrored(),
        0x7d => shape(0x6d).upside_down(),
        // the upper half of the line, only used by others
        0x7e => new().rect(middle.saturating_sub(thin), 0, 2 * thin, center),
        _ => new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(code: u8) -> String {
        let on = smooth(code, 6, 6);
        on.chunks(6).map(|row| row.iter().map(|on| if *on { '#' } else { '.' }).collect::<String>() + "\n").collect()
    }

    #[test]
    fn some() {
        assert_eq!(picture(0x50), "..##..\n".repeat(6));
        assert_eq!(picture(0x55), "..##..\n..##..\n####..\n####..\n......\n......\n");
        assert_eq!(picture(0x52), "......\n......\n..####\n..####\n..##..\n..##..\n");
        assert_eq!(picture(0x25), "#.....\n##....\n###...\n####..\n####..\n#####.\n");
        assert_eq!(picture(0x6d), "######\n.####.\n..##..\n......\n......\n......\n");
        assert_eq!(picture(0x3f), "######\n".repeat(6));
    }

    #[test]
    fn all_at_any_size() {
        for (w, h) in [(0, 5), (1, 1), (2, 3), (24, 28), (36, 43), (72, 86)] {
            assert!((0..=255).all(|code| smooth(code, w, h).len() == w * h));
        }
        for code in (0x20..=0x4c).chain(0x50..=0x5a).chain(0x60..=0x6d).chain(0x70..=0x7d) {
            assert!(smooth(code, 24, 28).contains(&true), "{code:x}");
        }
    }
}
