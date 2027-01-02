//! What comes from the tuner and the decoder while the infobar shows it.

use super::*;
use nn_dvb::psi::AudioCodec;
use nn_ui::{Fact, InfoData};
use std::borrow::Cow;

/// How often it is looked at.
const EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reception {
    /// Of the picture. None before the first one.
    pub size: Option<(i32, i32)>,
    /// 16:9 or wider.
    pub is_wide: bool,
    /// Strength and quality in percent.
    pub signal: Option<[u8; 2]>,
    /// How full the system and the drive with the recordings are, in percent.
    pub used: Option<[Option<u8>; 2]>,
}

pub fn percent(value: u16) -> u8 {
    ((u32::from(value) * 100 + 0x7fff) / 0xffff) as u8
}

#[derive(Default)]
pub(super) struct Seen {
    on: Reception,
    /// The zap it belongs to.
    zap: u64,
    again: Option<Instant>,
    /// The symbol of a recording blinks.
    dark: bool,
    /// What was on at the last look, and where.
    programme: Option<(ChannelId, i64)>,
}

/// The number of an encryption system, its icon where it is used, and where not.
const SYSTEMS: [(u16, &str, &str); 13] = [
    (0x5600, "vmx_yellow", "vmx_white"),
    (0x0900, "nds_yellow", "nds_white"),
    (0x0d00, "cw_yellow", "cw_white"),
    (0x0b00, "conax_yellow", "conax_white"),
    (0x1800, "nagra_yellow", "nagra_white"),
    (0x0500, "via_yellow", "via_white"),
    (0x0100, "seca_yellow", "seca_white"),
    (0x1700, "bc_yellow", "bc_white"),
    (0x0600, "ird_yellow", "ird_white"),
    (0x4a00, "d_yellow", "d_white"),
    (0x2600, "biss_yellow", "biss_white"),
    (0x1000, "tan_yellow", "tan_white"),
    (0x0e00, "powervu_yellow", "powervu_white"),
];

/// The icon of a picture with so many lines.
fn lines(height: Option<i32>, simple: bool) -> &'static str {
    match (height, simple) {
        (None, _) => "res_000",
        (Some(1089..), true) => "res_uhd",
        (Some(577..), true) => "res_hd",
        (Some(_), true) => "res_sd",
        (Some(1080 | 1088), _) => "res_1080",
        (Some(2160), _) => "res_2160",
        (Some(1440), _) => "res_1440",
        (Some(720), _) => "res_720",
        (Some(576), _) => "res_576",
        (Some(544), _) => "res_544",
        (Some(480), _) => "res_480",
        (Some(288), _) => "res_288",
        _ => "res_000",
    }
}

/// The icon of its shape, an empty one until there is a picture.
fn shape(on: &Reception) -> &'static str {
    match on.size {
        None => "aspect_000",
        Some(_) if on.is_wide => "16_9",
        Some(_) => "16_9_gray",
    }
}

impl State {
    /// When to look the next time, as long as somebody sees it.
    pub fn wants_reception(&self) -> Option<Instant> {
        let now = Instant::now;
        let shows = self.info_shown() || self.shows_facts();
        shows.then(|| self.seen.again.filter(|_| self.seen.zap == self.zaps).unwrap_or_else(now))
    }

    pub fn receive(&mut self, on: Reception) -> Vec<Effect> {
        self.seen = Seen {
            on,
            zap: self.zaps,
            again: Some(Instant::now() + EVERY),
            dark: !self.seen.dark,
            programme: self.seen.programme,
        };
        if self.shows_facts() {
            return self.show_reception();
        }
        let data = self.info();
        match self.layers.last_mut().map(|l| &mut l.content) {
            Some(Content::Info(bar)) => bar.set(data).then_some(Effect::Draw).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The page with the running channel is on top.
    fn shows_facts(&self) -> bool {
        matches!(self.layers.last().map(|l| &l.content), Some(Content::Facts(told)) if told.kind == about::Kind::Channel)
    }

    pub fn show_reception(&mut self) -> Vec<Effect> {
        let facts = self.reception_facts();
        self.show_facts(about::Kind::Channel, "streaminfo.head", facts)
    }

    fn reception_facts(&self) -> Vec<Fact> {
        let line = |key: &str, value: String| Fact::Line(self.label(key), value);
        let Some(channel) = self.current().and_then(|id| self.lists.channel(id)) else { return Vec::new() };
        let id = channel.id;
        let source = self.lists.sources.get(&channel.position).cloned().unwrap_or_default();
        let mut facts = vec![line("reception.channel", format!("{}  {}", channel.number, channel.display_name()))];
        if let Some(url) = &channel.url {
            facts.push(line("sources.address", url.clone()));
        } else {
            let transponder = channel.transponder.and_then(|id| self.lists.transponders.get(&id));
            let place = transponder.map(|transponder| scan::describe(&transponder.tuning)).unwrap_or_default();
            facts.extend([
                line("reception.source", source),
                line("scants.transponders", place),
                line(
                    "reception.ids",
                    format!("{:04x}  {:04x}  {:04x}", id.service_id(), id.network_id(), id.stream_id()),
                ),
            ]);
        }
        let on = if self.seen.zap == self.zaps { &self.seen.on } else { &Reception::default() };
        if let Some([strength, quality]) = on.signal {
            let level = |key: &str, percent: u8| {
                // not every driver measures the strength
                let text = if percent == 0 { "-".to_owned() } else { format!("{percent} %") };
                Fact::Level(self.label(key), text, u16::from(percent) * 10)
            };
            facts.push(Fact::Gap);
            facts.extend(self.tuner_number_of().map(|tuner| line("streaminfo.signal", self.tuner_text(tuner))));
            facts.extend([level("scan.strength", strength), level("scan.quality", quality)]);
        }
        facts.push(Fact::Gap);
        let streams = self.streams();
        let pid = |pid: u16| if pid == 0 { String::new() } else { format!("PID {pid:04x}") };
        if let Some((width, height)) = on.size {
            let shape = if on.is_wide { "16:9" } else { "4:3" };
            facts.push(line("streaminfo.resolution", format!("{width} × {height}  {shape}")));
        }
        facts.push(line("mainsettings.video", format!("{}  {}", streams.video, pid(streams.video_pid))));
        for (at, sound) in streams.audio.iter().enumerate() {
            let name = if at == 0 { self.label("mainsettings.audio") } else { String::new() };
            let mark = if sound.selected { "» " } else { "" };
            facts.push(Fact::Line(name, format!("{mark}{}  {}  {}", sound.description, sound.codec, pid(sound.pid))));
        }
        let Some(playing) = &self.playing else { return facts };
        if let Some(teletext) = playing.pmt.teletext {
            facts.push(line("usermenu.item_vtxt", pid(teletext)));
        }
        let subtitles: Vec<_> = playing.pmt.subtitles.iter().map(|subtitle| subtitle.language()).collect();
        if !subtitles.is_empty() {
            facts.push(line("subtitles.head", subtitles.join(", ")));
        }
        let systems: Vec<_> = self.encryption().iter().map(|system| format!("{system:04x}")).collect();
        if !systems.is_empty() {
            facts.push(line("streaminfo.casystems", systems.join(", ")));
        }
        facts
    }

    pub fn shows_used(&self) -> bool {
        self.settings.get(table::INFOBAR_SHOW_SYSFS_HDD)
    }

    /// Whether the drives may be asked again; one that sleeps wakes up by that.
    pub fn may_ask_drives(&self) -> bool {
        match self.settings.get(table::HDD_STATFS_MODE) {
            0 => false,
            1 => true,
            _ => self.is_recording(),
        }
    }

    /// The numbers of the encryption systems of the running channel.
    pub fn encryption(&self) -> &[u16] {
        self.playing.as_ref().map_or(&[], |playing| &playing.pmt.systems)
    }

    /// The number of the tuner of the running channel, counted from 1, and how many there are.
    fn tuner_number_of(&self) -> Option<(usize, usize)> {
        let (id, tuners) = (self.tuner()?, self.schedule.as_ref()?.reach().tuners());
        Some((tuners.iter().position(|tuner| *tuner == id)? + 1, tuners.len()))
    }

    /// With several, the number alone reads as if there were only one.
    pub(super) fn tuner_text(&self, tuner: (usize, usize)) -> String {
        match tuner {
            (number, count @ 2..) => self.with("reception.tuner_of", &[("number", &number), ("count", &count)]),
            (number, _) => number.to_string(),
        }
    }

    /// The signal, the symbols and the keys.
    pub(super) fn say_reception(&self, data: &mut InfoData) {
        let default = Reception::default();
        let on = if self.seen.zap == self.zaps { &self.seen.on } else { &default };
        data.signal = on.signal;
        data.used = on.used;
        let pmt = self.playing.as_ref().map(|playing| &playing.pmt);
        let mut symbols: Vec<Cow<'static, str>> = Vec::new();
        let mut either = |on: bool, yes: &'static str, no: &'static str| symbols.push(if on { yes } else { no }.into());
        either(pmt.is_some_and(|pmt| !pmt.subtitles.is_empty()), "subt", "subt_gray");
        either(pmt.is_some_and(|pmt| pmt.teletext.is_some()), "vtxt", "vtxt_gray");
        if self.settings.get(table::INFOBAR_SHOW_DD_AVAILABLE) {
            let dolby = |codec| matches!(codec, AudioCodec::Ac3 | AudioCodec::Eac3);
            let track = self.playing.as_ref().and_then(|playing| playing.audio);
            let audio = pmt.map_or(&[][..], |pmt| &pmt.audio);
            let runs = audio.iter().any(|audio| Some(audio.pid) == track && dolby(audio.codec));
            either(runs, "dd", if audio.iter().any(|audio| dolby(audio.codec)) { "dd_avail" } else { "dd_gray" });
        }
        if self.is_radio() {
            either(self.has_radio_text(), "radiotext", "radiotext_off");
        } else {
            symbols.push(shape(on).into());
            let kind = self.settings.get(table::INFOBAR_SHOW_RES);
            if kind != 2 {
                symbols.push(lines(on.size.map(|(_, height)| height), kind == 1).into());
            }
        }
        let systems = self.encryption();
        let has = |id: u16| systems.iter().any(|system| system & 0xff00 == id);
        match self.settings.get(table::INFOBAR_CASYSTEM_DISPLAY) {
            0 => data.systems = SYSTEMS.iter().rev().map(|(id, yes, no)| if has(*id) { *yes } else { *no }).collect(),
            1 => data.systems = SYSTEMS.iter().filter(|(id, ..)| has(*id)).map(|(_, yes, _)| *yes).collect(),
            2 => symbols.push(if systems.is_empty() { "ca_gray" } else { "ca" }.into()),
            _ => {}
        }
        if let Some((number, 2..)) = self.tuner_number_of()
            && self.settings.get(table::INFOBAR_SHOW_TUNER)
        {
            symbols.push(format!("tuner_{number:02}").into());
        }
        if self.is_recording() {
            symbols.push(if self.seen.dark { "marker_record_gray" } else { "marker_record" }.into());
        }
        data.symbols = symbols;
        data.radio = self.radio_lines();
        let label = |colour| self.key_label(colour).filter(|_| self.profile.has_colours).map(|label| (colour, label));
        data.keys = [Colour::Red, Colour::Green, Colour::Yellow, Colour::Blue].into_iter().filter_map(label).collect();
    }

    /// Another programme has begun on the running channel.
    pub(super) fn programme_changed(&mut self) -> Vec<Effect> {
        let Some(channel) = self.current() else { return Vec::new() };
        let on = self.programmes.now_next(channel, self.moment.now).current.map(|entry| (channel, entry.start));
        let before = std::mem::replace(&mut self.seen.programme, on);
        let is_other = on.is_some() && before.is_some_and(|(at, _)| at == channel) && on != before;
        if is_other && self.viewing.at_change { self.offer_info() } else { Vec::new() }
    }
}
