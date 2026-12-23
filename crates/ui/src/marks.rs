//! What stands on the picture by itself: how loud it is, that it is mute, and the time.

use crate::bar::Bar;
use crate::window::{Metrics, Scale};
use crate::{Canvas, Corners, Rect, Skin};
use std::rc::Rc;

/// Where the volume is shown. Of the old settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumePlace {
    TopRight,
    TopLeft,
    BottomLeft,
    BottomRight,
    TopCentre,
    #[default]
    BottomCentre,
    HigherCentre,
}

impl VolumePlace {
    pub fn from_number(number: i64) -> Self {
        match number {
            0 => Self::TopRight,
            1 => Self::TopLeft,
            2 => Self::BottomLeft,
            3 => Self::BottomRight,
            4 => Self::TopCentre,
            6 => Self::HigherCentre,
            _ => Self::BottomCentre,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeMark {
    pub percent: u8,
    pub place: VolumePlace,
    /// On a screen of 720 lines.
    pub height: i32,
    pub digits: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockMark {
    pub text: String,
    /// On a screen of 720 lines.
    pub height: i32,
    /// In a box, not on the bare picture.
    pub boxed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub volume: Option<VolumeMark>,
    pub muted: bool,
    pub clock: Option<ClockMark>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Draws them and says where they are. `below` is the first free line at the top.
    pub fn draw(&self, canvas: &mut Canvas, skin: &Rc<Skin>, below: i32) -> Vec<Rect> {
        let (width, height) = (canvas.width() as i32, canvas.height() as i32);
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let edge = s.px(16);
        let (top, right) = (below.max(edge), width - edge);
        let mut drawn = Vec::new();
        // the clock is in the corner, the sign for no sound beside it, and the volume goes out of their way
        let mut free = right;
        let mut lowest = top;
        if let Some(clock) = &self.clock {
            let all = clock.draw(canvas, skin, &m, s, (free, top));
            free = all.x - m.gap;
            lowest = all.bottom() + m.small_gap;
            drawn.push(all);
        }
        if self.muted
            && let Some(icon) = skin.icons.get("muted", s.px(40))
        {
            let all = Rect::new(free - icon.width(), top, icon.width(), icon.height());
            canvas.blit(&icon, all.x, all.y);
            lowest = lowest.max(all.bottom() + m.small_gap);
            drawn.push(all);
        }
        if let Some(volume) = &self.volume {
            let size = volume.size(skin, &m, s);
            let (left, middle) = (edge, (width - size.0) / 2);
            let bottom = height - edge - size.1;
            let (x, y) = match volume.place {
                VolumePlace::TopRight => (right - size.0, lowest),
                VolumePlace::TopLeft => (left, top),
                VolumePlace::TopCentre => (middle, top),
                VolumePlace::BottomLeft => (left, bottom),
                VolumePlace::BottomRight => (right - size.0, bottom),
                VolumePlace::BottomCentre => (middle, bottom),
                VolumePlace::HigherCentre => (middle, height - height / 10 - size.1),
            };
            let all = Rect::new(x, y, size.0, size.1);
            volume.draw(canvas, skin, &m, s, all);
            drawn.push(Rect { w: all.w + m.shadow, h: all.h + m.shadow, ..all });
        }
        drawn
    }
}

impl ClockMark {
    /// Ends at the right and begins at the top.
    fn draw(&self, canvas: &mut Canvas, skin: &Skin, m: &Metrics, s: Scale, (right, top): (i32, i32)) -> Rect {
        let t = &skin.theme;
        let face = skin.fonts.face(s.px(self.height), true);
        // all digits alike, so that it does not move
        let widest: String = self.text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        let side = if self.boxed { m.gap } else { 0 };
        let (w, h) = (face.width(&widest).max(face.width(&self.text)) + 2 * side, face.height());
        let shadow = if self.boxed { m.shadow } else { 0 };
        let all = Rect::new(right - w - shadow, top, w, h);
        if self.boxed {
            canvas.fill_round(all.moved(shadow, shadow), m.small_radius, Corners::ALL, t.shadow[0]);
            canvas.fill_round(all, m.small_radius, Corners::ALL, t.content[0]);
        }
        let colour = if self.boxed { t.content_text } else { t.clock_text };
        face.draw(canvas, all.x + side, face.baseline(all.y, all.h), w - 2 * side, &self.text, colour);
        Rect { w: all.w + shadow, h: all.h + shadow, ..all }
    }
}

impl VolumeMark {
    /// Of the sign and the digits.
    fn parts(&self, skin: &Skin, m: &Metrics, s: Scale) -> (i32, i32, i32) {
        let h = s.px(self.height).max(m.small_gap * 2 + 2);
        let inner = h - 2 * m.small_gap;
        let icon = skin.icons.get("volume", inner).map_or(0, |icon| icon.width() + m.gap);
        let digits = if self.digits { skin.fonts.face(inner, false).width("100") + m.gap } else { 0 };
        (h, icon, digits)
    }

    fn size(&self, skin: &Skin, m: &Metrics, s: Scale) -> (i32, i32) {
        let (h, icon, digits) = self.parts(skin, m, s);
        (2 * m.gap + icon + s.px(200) + digits, h)
    }

    fn draw(&self, canvas: &mut Canvas, skin: &Skin, m: &Metrics, s: Scale, all: Rect) {
        let t = &skin.theme;
        let (h, icon_w, _) = self.parts(skin, m, s);
        let inner = h - 2 * m.small_gap;
        let radius = m.small_radius.min(h / 2);
        canvas.fill_round(all.moved(m.shadow, m.shadow), radius, Corners::ALL, t.shadow[0]);
        canvas.fill_round(all, radius, Corners::ALL, t.content[0]);
        let mut x = all.x + m.gap;
        if let Some(icon) = skin.icons.get("volume", inner) {
            canvas.blit(&icon, x, all.y + (h - icon.height()) / 2);
        }
        x += icon_w;
        let bar_w = s.px(200);
        if let Some(bar) = Bar::of_volume(t, bar_w, inner) {
            bar.draw(canvas, x, all.y + m.small_gap, u16::from(self.percent.min(100)) * 10);
        }
        if self.digits {
            let face = skin.fonts.face(inner, false);
            let text = self.percent.to_string();
            let w = face.width(&text);
            face.draw(canvas, all.right() - m.gap - w, face.baseline(all.y, h), w, &text, t.content_text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::skins;

    fn drawn(marks: &Marks, skin: &Rc<Skin>, below: i32) -> (Vec<Rect>, Option<Rect>) {
        let mut pixels = vec![0; 1280 * 720];
        let mut canvas = Canvas::new(&mut pixels, 1280, 720, 1280);
        let places = marks.draw(&mut canvas, skin, below);
        (places, canvas.take_damage())
    }

    fn holds(places: &[Rect], damage: Rect) -> bool {
        let (x, y) = (places.iter().map(|r| r.x).min().unwrap(), places.iter().map(|r| r.y).min().unwrap());
        let right = places.iter().map(|r| r.right()).max().unwrap();
        let bottom = places.iter().map(|r| r.bottom()).max().unwrap();
        damage.x >= x && damage.y >= y && damage.right() <= right && damage.bottom() <= bottom
    }

    #[test]
    fn nothing_is_drawn_outside_of_what_is_said() {
        for skin in skins() {
            for place in 0..7 {
                let volume =
                    VolumeMark { percent: 40, place: VolumePlace::from_number(place), height: 26, digits: true };
                for boxed in [false, true] {
                    let clock = ClockMark { text: "20:15:07".into(), height: 40, boxed };
                    let marks = Marks { volume: Some(volume), muted: true, clock: Some(clock) };
                    let (places, damage) = drawn(&marks, &skin, 0);
                    assert!(holds(&places, damage.unwrap()), "{place} {boxed}: {places:?} {damage:?}");
                    assert!(places.iter().all(|r| r.x >= 16 && r.right() < 1280 && r.bottom() <= 720));
                }
            }
        }
    }

    #[test]
    fn the_volume_goes_out_of_the_way() {
        for skin in skins() {
            let volume = VolumeMark { percent: 40, place: VolumePlace::TopRight, height: 26, digits: false };
            let clock = ClockMark { text: "20:15".into(), height: 60, boxed: true };
            let marks = Marks { volume: Some(volume), muted: false, clock: Some(clock) };
            let (places, _) = drawn(&marks, &skin, 50);
            assert_eq!(places.len(), 2);
            assert!(places[0].y == 50 && places[1].y > places[0].bottom());
            assert!(Marks::default().is_empty() && drawn(&Marks::default(), &skin, 0).1.is_none());
        }
    }
}
