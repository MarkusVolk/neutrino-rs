//! The bar at the bottom of a film: its title, where it is, and what the keys do.

use crate::bar::Bar;
use crate::window::{Button, Metrics, Scale};
use crate::{Action, Canvas, Corners, Face, Image, Paint, Rect, Reply, Screen, Skin, Text};
use std::rc::Rc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerData {
    /// The name of an icon: plays, stands, goes back or forward.
    pub icon: &'static str,
    pub title: String,
    /// The speed, or the jump the viewer is just making.
    pub right: String,
    pub at: String,
    pub length: String,
    /// How much is over, in thousandths.
    pub progress: u16,
}

/// The picture of the place a jump leads to.
#[derive(Clone)]
pub enum Still {
    Awaited,
    There(Rc<Image>),
}

impl Still {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Awaited, Self::Awaited) => true,
            (Self::There(one), Self::There(other)) => Rc::ptr_eq(one, other),
            _ => false,
        }
    }
}

struct Layout {
    all: Rect,
    title: Rect,
    times: Rect,
    bar: Rect,
    foot: Rect,
    m: Metrics,
}

pub struct PlayerBar {
    skin: Rc<Skin>,
    title: Rc<Face>,
    text: Rc<Face>,
    small: Rc<Face>,
    layout: Layout,
    bar: Option<Bar>,
    hints: Vec<Button>,
    data: PlayerData,
    still: Option<Still>,
    /// Where one is on the screen.
    drawn: Option<Rect>,
    /// All of it, or only what the data says.
    stale: (bool, bool),
}

impl PlayerBar {
    /// `hints` are icons of keys with what they do.
    pub fn new(
        skin: Rc<Skin>,
        (width, height): (i32, i32),
        hints: Vec<(&'static str, String)>,
        data: PlayerData,
    ) -> Self {
        let s = Scale(height);
        let m = Metrics::new(s, &skin.theme);
        let face = |text, bold| skin.face(s.0, text, bold);
        let (title, text, small) = (face(Text::BarName, true), face(Text::BarInfo, false), face(Text::BarSmall, false));
        let margin = s.px(16) + m.gap;
        let foot_h = (small.height() + s.px(6)).max(m.icon + s.px(4));
        let (title_h, text_h) = (title.height() + m.small_gap, text.height() + m.small_gap);
        let h = title_h + text_h + foot_h + m.small_gap;
        let all = Rect::new(margin, height - margin - h, width - 2 * margin, h);
        // clear of the round corners
        let side = m.gap.max(m.radius);
        let inner = |y, h| Rect::new(all.x + side, y, all.w - 2 * side, h);
        let times = inner(all.y + title_h, text_h);
        let time_w = text.width("00:00:00") + m.gap;
        let bar_h = (text_h / 3).max(2);
        let bar = Rect::new(times.x + time_w, times.y + (times.h - bar_h) / 2, times.w - 2 * time_w, bar_h);
        let layout = Layout {
            all,
            title: inner(all.y, title_h),
            times,
            bar,
            foot: Rect::new(all.x, all.bottom() - foot_h, all.w, foot_h),
            m,
        };
        let bar = Bar::new(&skin.theme, skin.theme.bar, bar.w, bar.h);
        let hints = hints.into_iter().map(|(icon, label)| Button { label, icon: Some(icon) }).collect();
        Self { skin, title, text, small, layout, bar, hints, data, still: None, drawn: None, stale: (true, true) }
    }

    /// Whether it has to be drawn again.
    pub fn set(&mut self, data: PlayerData) -> bool {
        let changed = data != self.data;
        self.stale.1 |= changed;
        self.data = data;
        changed
    }

    /// How large the pictures of places have to be.
    pub fn still_size((width, height): (i32, i32)) -> (i32, i32) {
        (width / 4, height / 4)
    }

    /// Whether it has to be drawn again.
    pub fn set_still(&mut self, still: Option<Still>) -> bool {
        let same = match (&self.still, &still) {
            (Some(old), Some(new)) => old.is(new),
            (old, new) => old.is_none() && new.is_none(),
        };
        self.stale.1 |= !same;
        self.still = still;
        !same
    }

    pub fn data(&self) -> &PlayerData {
        &self.data
    }

    fn draw_ground(&self, canvas: &mut Canvas) {
        let (l, t) = (&self.layout, &self.skin.theme);
        let m = &l.m;
        canvas.fill(Rect { w: l.all.w + m.shadow, h: l.all.h + m.shadow, ..l.all }, 0);
        canvas.fill_round(l.all.moved(m.shadow, m.shadow), m.radius, Corners::ALL, t.shadow[0]);
        canvas.fill_round(l.all, m.radius, Corners::ALL, t.infobar[0]);
        let lines = t.foot_gradient.lines(t.foot[0], t.infobar[0], l.foot.h);
        canvas.fill_round(l.foot, m.radius, Corners::BOTTOM, Paint::Lines(&lines));
        // evenly spread
        let part = l.foot.w / self.hints.len().max(1) as i32;
        let base = self.small.baseline(l.foot.y, l.foot.h);
        for (i, hint) in self.hints.iter().enumerate() {
            let mut x = l.foot.x + i as i32 * part + m.gap;
            let right = l.foot.x + (i as i32 + 1) * part;
            if let Some(icon) = hint.icon.and_then(|name| self.skin.icons.get(name, m.icon)) {
                canvas.blit(&icon, x, l.foot.y + (l.foot.h - icon.height()) / 2);
                x += icon.width() + m.small_gap;
            }
            self.small.draw(canvas, x, base, right - x, &hint.label, t.infobar_text);
        }
    }

    fn draw_data(&self, canvas: &mut Canvas) {
        let (l, t, d) = (&self.layout, &self.skin.theme, &self.data);
        let color = t.infobar_text;
        let r = l.title;
        canvas.fill(r, t.infobar[0]);
        let base = self.title.baseline(r.y, r.h);
        let mut x = r.x;
        let icon_h = r.h - 2 * l.m.small_gap;
        if let Some(icon) = self.skin.icons.get(d.icon, icon_h) {
            canvas.blit(&icon, x, r.y + (r.h - icon.height()) / 2);
            x += icon.width() + l.m.gap;
        }
        let right = self.title.width(&d.right);
        let right_x = r.right() - right;
        self.title.draw(canvas, right_x, base, right, &d.right, color);
        self.title.draw(canvas, x, base, right_x - l.m.gap - x, &d.title, color);

        let r = l.times;
        canvas.fill(r, t.infobar[0]);
        let base = self.text.baseline(r.y, r.h);
        let length = self.text.width(&d.length);
        self.text.draw(canvas, r.x, base, r.w, &d.at, color);
        self.text.draw(canvas, r.right() - length, base, length, &d.length, color);
        if let Some(bar) = &self.bar {
            bar.draw(canvas, l.bar.x, l.bar.y, d.progress.min(1000));
        }
    }
}

/// The picture stands above its place in the bar.
impl PlayerBar {
    fn draw_still(&mut self, canvas: &mut Canvas) {
        if let Some(old) = self.drawn.take() {
            canvas.fill(old, 0);
        }
        let Some(still) = &self.still else { return };
        let (l, t) = (&self.layout, &self.skin.theme);
        let edge = l.m.small_gap;
        let (w, h) = Self::still_size((canvas.width() as i32, canvas.height() as i32));
        let (all_w, all_h) = (w + 2 * edge, h + 2 * edge);
        let place = l.bar.x + l.bar.w * i32::from(self.data.progress.min(1000)) / 1000;
        let x = (place - all_w / 2).clamp(l.all.x, l.all.right() - all_w);
        let frame = Rect::new(x, l.all.y - l.m.gap - all_h, all_w, all_h);
        canvas.fill_round(frame, l.m.radius.min(edge), Corners::ALL, t.infobar[0]);
        match still {
            Still::Awaited => canvas.fill(Rect::new(x + edge, frame.y + edge, w, h), 0xff00_0000),
            Still::There(image) => canvas.blit(image, x + edge, frame.y + edge),
        }
        self.drawn = Some(frame);
    }
}

impl Screen for PlayerBar {
    fn on_action(&mut self, _: Action) -> Reply {
        Reply::Ignored
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let (all, data) = std::mem::take(&mut self.stale);
        if all {
            self.draw_ground(canvas);
        }
        if all || data {
            self.draw_data(canvas);
            self.draw_still(canvas);
        }
    }

    fn invalidate(&mut self) {
        self.stale = (true, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Stage, skins};

    #[test]
    fn a_change_leaves_nothing_behind() {
        for skin in skins() {
            let data = |at: &str, right: &str| PlayerData {
                icon: "mp_play",
                title: "A film with a title".into(),
                right: right.into(),
                at: at.into(),
                length: "1:30:00".into(),
                progress: 300,
            };
            let hints = vec![("up", "About".into()), ("left", "Back".into())];
            let mut bar = PlayerBar::new(skin, (1280, 720), hints, data("0:27:00", "+10:00"));
            let mut stage = Stage::new();
            let drawn = stage.draw(&mut bar).unwrap();
            assert!(drawn.x >= 16 && drawn.right() <= 1280 - 16 && drawn.bottom() <= 720 - 16);
            assert!(!bar.set(data("0:27:00", "+10:00")) && stage.draw(&mut bar).is_none());
            assert!(bar.set(PlayerData { icon: "mp_pause", progress: 900, ..data("1:21:00", "") }));
            assert!(stage.draw(&mut bar).unwrap().bottom() <= bar.layout.foot.y);
            stage.assert_fresh(&mut bar);
            // the picture of a place comes, moves and goes
            let (w, h) = PlayerBar::still_size((1280, 720));
            let image = Rc::new(Image::new(w as usize, h as usize, vec![0xff12_3456; (w * h) as usize]));
            for (still, progress) in
                [(Still::Awaited, 0), (Still::There(image.clone()), 400), (Still::There(image), 1000)]
            {
                bar.set(PlayerData { progress, ..data("1:21:00", "") });
                assert!(bar.set_still(Some(still.clone())) || progress == 1000);
                assert!(!bar.set_still(Some(still)));
                let drawn = stage.draw(&mut bar).unwrap();
                assert!(drawn.x >= 0 && drawn.right() <= 1280 && drawn.y < bar.layout.all.y - h);
                stage.assert_fresh(&mut bar);
            }
            assert!(bar.set_still(None));
            stage.draw(&mut bar);
            stage.assert_fresh(&mut bar);
        }
    }
}
