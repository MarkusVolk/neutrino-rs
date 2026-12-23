//! The windows about the box and about the software.

use super::{Content, Effect, State};
use crate::sysinfo::{BoxInfo, ImageInfo, Load, Share};
use nn_ui::{Fact, FactsScreen};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Box,
    /// The running channel, its signal and its streams.
    Channel,
}

pub(crate) struct Told {
    pub screen: FactsScreen,
    pub kind: Kind,
    /// When the numbers are asked for again.
    again: Option<Instant>,
}

/// The numbers of the box are new after this.
const AGAIN: Duration = Duration::from_secs(5);

/// A number with a unit, with two places while it is small.
fn bytes(number: u64, point: &str) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let (mut value, mut unit) = (number as f64, 0);
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let places = if unit > 0 && value < 100.0 { 2 } else { 0 };
    format!("{value:.places$} {}", UNITS[unit]).replace('.', point)
}

fn share(name: String, share: &Share, mark: Option<&'static str>, point: &str) -> Fact {
    let used = (share.used as f64 / share.total.max(1) as f64 * 1000.0).round() as u16;
    let percent = format!("{} %", (used + 5) / 10);
    let sizes = [share.total, share.used, share.total.saturating_sub(share.used)];
    let cells = sizes.map(|size| bytes(size, point)).into_iter().chain([percent]).collect();
    Fact::Share { name, cells, used, mark }
}

/// Days, hours and minutes.
fn duration(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if days > 0 { format!("{days} d {hours} h {minutes} min") } else { format!("{hours} h {minutes} min") }
}

impl State {
    /// The name of a line, without the colon some have in the old texts.
    pub(super) fn label(&self, key: &str) -> String {
        self.text(key).trim_end_matches([':', ' ']).to_owned()
    }

    pub(super) fn show_facts(&mut self, kind: Kind, title: &str, facts: Vec<Fact>) -> Vec<Effect> {
        let clock = self.clock();
        let again = (kind == Kind::Box).then(|| Instant::now() + AGAIN);
        if let Some(Content::Facts(told)) = self.layers.last_mut().map(|layer| &mut layer.content)
            && told.kind == kind
        {
            told.again = again;
            told.screen.set(facts);
            return vec![Effect::Draw];
        }
        let title = self.label(title);
        let mut screen = FactsScreen::new(self.skin.clone(), self.profile.clone(), self.size, title);
        screen.set_clock(clock);
        screen.set(facts);
        self.push(Content::Facts(Box::new(Told { screen, kind, again })))
    }

    pub fn image_known(&mut self, info: &ImageInfo) -> Vec<Effect> {
        let line = |(key, value): &(&'static str, String)| Fact::Line(self.label(key), value.clone());
        let mut facts: Vec<_> = info.software.iter().map(line).collect();
        facts.extend([Fact::Gap, Fact::Heading(self.label("buildinfo.menu"), Vec::new())]);
        facts.extend(info.build.iter().map(line));
        for (key, text) in [("imageinfo.policy", &info.policy), ("imageinfo.license", &info.license)] {
            if !text.is_empty() {
                facts.extend([Fact::Gap, Fact::Heading(self.label(key), Vec::new()), Fact::Text(text.clone())]);
            }
        }
        self.show_facts(Kind::Image, "imageinfo.head", facts)
    }

    pub fn box_known(&mut self, info: &BoxInfo) -> Vec<Effect> {
        let label = |key: &str| self.label(key);
        let when = |at: i64| {
            let time = nn_hal::local_time(at);
            let day = format!("{}, {} {}", self.day(at).trim(), self.date(at), time.year);
            format!("{day}, {:02}:{:02}:{:02}", time.hour, time.minute, time.second)
        };
        let now = nn_hal::now();
        let point = self.text("unit.decimal");
        let load = info.load.map_or(String::new(), |load| format!("{}{point}{} %", load / 10, load % 10));
        let mut facts = vec![Fact::Line(label("service.model"), info.model.clone())];
        for (at, tuner) in info.tuners.iter().enumerate() {
            let name = if at == 0 { label("extra.dboxinfo_frontend") } else { String::new() };
            facts.push(Fact::Line(name, tuner.clone()));
        }
        facts.extend([
            Fact::Gap,
            Fact::Line(label("extra.dboxinfo_boottime"), when(now - info.up.as_secs() as i64)),
            Fact::Line(label("extra.dboxinfo_time"), when(now)),
            Fact::Line(label("extra.dboxinfo_uptime"), duration(info.up)),
            Fact::Line(label("service.running"), duration(info.running)),
            Fact::Line(label("extra.dboxinfo_load"), load),
            Fact::Line(label("service.events"), self.programmes.store.read().len().to_string()),
        ]);
        if !info.loads.is_empty() {
            // the newest is at the right end, however short the program runs
            let mut loads = vec![0; Load::KEPT.saturating_sub(info.loads.len())];
            loads.extend(&info.loads);
            facts.push(Fact::Curve(label("service.loads"), loads));
        }
        let columns = ["size", "used", "available", "use"].map(|name| label(&format!("extra.dboxinfo_{name}")));
        facts.extend([Fact::Gap, Fact::Heading(label("extra.dboxinfo_memory"), columns.to_vec())]);
        facts.push(share(label("extra.dboxinfo_ram"), &info.memory, None, point));
        if info.swap.total > 0 {
            facts.push(share(label("extra.dboxinfo_swap"), &info.swap, None, point));
        }
        facts.extend([Fact::Gap, Fact::Heading(label("extra.dboxinfo_filesystem"), columns.to_vec())]);
        let mark = if self.is_recording() { "marker_record" } else { "marker_record_gray" };
        facts.extend(info.disks.iter().map(|disk| {
            share(disk.point.display().to_string(), &disk.space, disk.is_for_recordings.then_some(mark), point)
        }));
        self.show_facts(Kind::Box, "extra.dboxinfo", facts)
    }

    /// When the numbers on the screen are to be new.
    pub(super) fn ask_again_at(&self) -> Option<Instant> {
        match &self.layers.last()?.content {
            Content::Facts(told) => told.again,
            _ => None,
        }
    }

    pub(super) fn ask_again(&mut self, now: Instant) -> Option<Effect> {
        let Some(Content::Facts(told)) = self.layers.last_mut().map(|layer| &mut layer.content) else { return None };
        told.again.take_if(|at| *at <= now)?;
        Some(Effect::Inquire(told.kind))
    }

    /// The first time for all of them the viewer is asked.
    pub(super) fn delete_channels(&mut self, gone_only: bool, sure: bool) -> Vec<Effect> {
        if self.is_taken() {
            return self.tell_of("service.recording_runs");
        }
        if !sure {
            let text = format!("{}\n{}", self.text("reset_channels"), self.text("reset_confirm"));
            return self.ask(&text, false, super::quick::Order::DeleteChannels(gone_only, true));
        }
        vec![Effect::DeleteChannels { gone_only }]
    }

    pub fn favourite_added(&mut self, added: bool) -> Vec<Effect> {
        let text = self.text(if added { "favorites.chadded" } else { "favorites.chalreadyinbq" }).trim().to_owned();
        self.tell(&text)
    }

    pub fn added_to_bouquet(&mut self, added: bool) -> Vec<Effect> {
        self.tell_of(if added { "bouquet.channel_added" } else { "bouquet.channel_there" })
    }

    /// How reading the channel lists went, for the viewer.
    pub fn lists_read(&mut self, done: bool) -> Vec<Effect> {
        if !done {
            return self.tell_of("service.lists_unreadable");
        }
        let text = self.text("service.lists_read").replace("%s", &self.channels.len().to_string());
        self.tell(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_words() {
        assert_eq!(
            [0, 1023, 1024, 200 << 20, 5 << 40].map(|n| bytes(n, ",")),
            ["0 B", "1023 B", "1,00 KiB", "200 MiB", "5,00 TiB"]
        );
        assert_eq!(
            [59, 3661, 90061].map(|s| duration(Duration::from_secs(s))),
            ["0 h 0 min", "1 h 1 min", "1 d 1 h 1 min"]
        );
        let Fact::Share { cells, used, .. } = share("x".into(), &Share { total: 1000, used: 996 }, None, ",") else {
            panic!()
        };
        assert_eq!((used, cells[3].as_str()), (996, "100 %"));
    }
}
