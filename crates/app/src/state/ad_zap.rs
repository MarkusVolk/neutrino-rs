//! Back to a channel once its advertisements are over.

use super::quick::Order;
use super::{Effect, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_ui::{Colour, MenuItem, Shortcut};
use std::time::{Duration, Instant};

/// So long before the change it is announced.
const NOTICE: Duration = Duration::from_secs(15);
/// The choices of minutes.
const MINUTES: [i64; 17] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 20, 30, 45, 60, 90, 120];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdOrder {
    Open,
    /// With true each time the channel is left, until its programme ends.
    Start(bool),
    End,
    AskTime,
    Time(i64),
    AskZap,
    Zap(i64),
    TurnFile,
}

/// The channel to go back to.
#[derive(Clone, Debug)]
pub(super) struct AdZap {
    channel: ChannelId,
    /// When its programme ends, if it is watched until then.
    ends: Option<i64>,
    /// When to go back. None while the channel is on.
    back: Option<Instant>,
    told: bool,
    /// When the file was written.
    written: i64,
}

impl AdZap {
    fn due(&self) -> Option<Instant> {
        let back = self.back?;
        Some(if self.told { back } else { back.checked_sub(NOTICE).unwrap_or(back) })
    }
}

impl State {
    pub(super) fn ad_order(&mut self, order: AdOrder) -> Vec<Effect> {
        match order {
            AdOrder::Open => self.show_ads(),
            AdOrder::Start(lasting) => self.start_ads(lasting),
            AdOrder::End => {
                self.ads = None;
                let mut effects = self.tell_of("adzap.cancel");
                effects.extend(self.ad_file());
                effects
            }
            AdOrder::AskTime => {
                let now = self.settings.get(table::ADZAP_ZAP_BACK_PERIOD) / 60;
                let entry =
                    |minutes| (MenuItem::entry(self.minutes(minutes)), Some(Order::Ads(AdOrder::Time(minutes))));
                let selected = MINUTES.iter().position(|minutes| *minutes >= now).unwrap_or(0);
                self.show_list("adzap.switchback", MINUTES.map(entry).into(), "", selected)
            }
            AdOrder::AskZap => {
                let names = ["adzap.zap_off", "adzap.zap_to_last_channel", "adzap.zap_to_start_channel"];
                let entry = |(at, name)| (MenuItem::entry(self.text(name)), Some(Order::Ads(AdOrder::Zap(at))));
                let entries = (0..).zip(names).map(entry).collect();
                let selected = self.settings.get(table::ADZAP_ZAP_ON_ACTIVATION).clamp(0, 2) as usize;
                self.show_list("adzap.zap", entries, "", selected)
            }
            AdOrder::Time(minutes) => {
                self.settings.set(table::ADZAP_ZAP_BACK_PERIOD, minutes * 60);
                self.ads_set(true)
            }
            AdOrder::Zap(number) => {
                self.settings.set(table::ADZAP_ZAP_ON_ACTIVATION, number);
                self.ads_set(true)
            }
            AdOrder::TurnFile => {
                let writes = self.settings.get(table::ADZAP_WRITE_DATA);
                self.settings.set(table::ADZAP_WRITE_DATA, !writes);
                self.ads_set(false)
            }
        }
    }

    fn minutes(&self, minutes: i64) -> String {
        format!("{minutes} {}", self.text(if minutes == 1 { "adzap.minute" } else { "adzap.minutes" }))
    }

    /// The menu shows what was chosen, `below` the list it came from.
    fn ads_set(&mut self, below: bool) -> Vec<Effect> {
        let mut effects = if below { self.pop() } else { Vec::new() };
        effects.extend(self.pop());
        effects.push(Effect::SaveSettings);
        effects.extend(self.show_ads());
        effects
    }

    fn show_ads(&mut self) -> Vec<Effect> {
        let entry = |key: &str, order| {
            let hint = self.text("menu.hint_adzap").to_owned();
            (MenuItem { hint, ..MenuItem::entry(self.text(key)) }, Some(Order::Ads(order)))
        };
        let coloured = |key, order, colour| {
            let (item, order) = entry(key, order);
            (MenuItem { key: Some(Shortcut::Colour(colour)), ..item }, order)
        };
        let set = |key, value: String, hint: &str, order| {
            let (item, order) = entry(key, order);
            (MenuItem { value, hint: self.text(hint).to_owned(), ..item }, order)
        };
        let mut lasting = coloured("adzap.monitor", AdOrder::Start(true), Colour::Blue);
        lasting.1.take_if(|_| self.end_of_programme().is_none());
        let mut entries = vec![coloured("adzap.enable", AdOrder::Start(false), Colour::Green), lasting];
        if self.ads.is_some() {
            entries.insert(0, coloured("adzap.disable", AdOrder::End, Colour::Red));
        }
        let time = self.minutes(self.settings.get(table::ADZAP_ZAP_BACK_PERIOD) / 60);
        let zap = match self.settings.get(table::ADZAP_ZAP_ON_ACTIVATION) {
            1 => "adzap.zap_to_last_channel",
            2 => "adzap.zap_to_start_channel",
            _ => "adzap.zap_off",
        };
        let writes = if self.settings.get(table::ADZAP_WRITE_DATA) { "options.on" } else { "options.off" };
        entries.push(set("adzap.switchback", time, "menu.hint_adzap", AdOrder::AskTime));
        entries.push(set("adzap.zap", self.text(zap).to_owned(), "menu.hint_adzap_zap", AdOrder::AskZap));
        let file = "menu.hint_adzap_writedata";
        entries.push(set("adzap.writedata", self.text(writes).to_owned(), file, AdOrder::TurnFile));
        let title = self.text("adzap").to_owned();
        self.show_choice(&title, entries, 0)
    }

    fn end_of_programme(&self) -> Option<i64> {
        let now = self.moment.now;
        let current = self.programmes.now_next(self.current()?, now).current?;
        Some(current.end()).filter(|end| self.moment.right && *end > now)
    }

    fn ad_time(&self) -> Instant {
        let seconds = self.settings.get(table::ADZAP_ZAP_BACK_PERIOD).max(60);
        Instant::now() + Duration::from_secs(seconds as u64)
    }

    fn start_ads(&mut self, lasting: bool) -> Vec<Effect> {
        let Some(channel) = self.current() else { return Vec::new() };
        let ends = self.end_of_programme().filter(|_| lasting);
        let back = ends.is_none().then(|| self.ad_time());
        self.ads = Some(AdZap { channel, ends, back, told: false, written: self.moment.now });
        let mut effects = self.ad_file();
        let start = self.settings.number_of(Self::starts_with(self.is_radio())).unwrap_or(0);
        let start = self.lists.find_moved(ChannelId(start as u64)).filter(|start| *start != channel);
        effects.extend(match (self.settings.get(table::ADZAP_ZAP_ON_ACTIVATION), start) {
            (2, Some(start)) => self.zap_to_channel(start),
            (1 | 2, _) => self.zap_back(),
            _ => Vec::new(),
        });
        effects
    }

    pub(super) fn ads_due(&self) -> Option<Instant> {
        self.ads.as_ref()?.due()
    }

    /// Looks whether the channel was left or is there again; to be called when the clock or the channel changes.
    pub(super) fn follow_ads(&mut self) -> Vec<Effect> {
        let (on, back) = (self.current(), self.ad_time());
        let Some(ads) = &mut self.ads else { return Vec::new() };
        let was_away = ads.back.is_some();
        if let Some(ends) = ads.ends {
            if ends <= self.moment.now {
                self.ads = None;
                return self.ad_file();
            }
            if on == Some(ads.channel) {
                (ads.back, ads.told) = (None, false);
            } else if !was_away {
                ads.back = Some(back);
            }
        }
        let counts = ads.back.is_some() && std::mem::replace(&mut ads.written, self.moment.now) != self.moment.now;
        if ads.back.is_some() != was_away || counts { self.ad_file() } else { Vec::new() }
    }

    /// The time for the notice or for going back has come.
    pub(super) fn ad_time_over(&mut self) -> Vec<Effect> {
        let on = self.current();
        let elsewhere = self.film.is_some() || self.is_away() || self.is_in_standby() || self.has_page();
        let Some(ads) = &mut self.ads else { return Vec::new() };
        let channel = ads.channel;
        let is_there = on == Some(channel);
        if !ads.told && !elsewhere {
            ads.told = true;
            if is_there {
                return Vec::new();
            }
            let name = self.lists.channel(channel).map_or("", |channel| channel.display_name());
            let text = self.text("adzap.announce").replace("%d", &NOTICE.as_secs().to_string()).replace("%s", name);
            let screen = self.dialog(self.text("adzap"), &text, Vec::new(), 0);
            return self.note(screen, NOTICE);
        }
        if ads.ends.is_some() && !elsewhere {
            (ads.back, ads.told) = (None, false);
        } else {
            self.ads = None;
        }
        let mut effects = self.ad_file();
        if !is_there && !elsewhere {
            effects.extend(self.zap_to_channel(channel));
        }
        effects
    }

    /// What other programs may show of it.
    fn ad_file(&self) -> Vec<Effect> {
        let text = self.ads.as_ref().filter(|_| self.settings.get(table::ADZAP_WRITE_DATA)).map(|ads| {
            let period = self.settings.get(table::ADZAP_ZAP_BACK_PERIOD);
            let left = ads.back.map_or(0, |back| back.saturating_duration_since(Instant::now()).as_secs());
            let name = self.lists.channel(ads.channel).map_or("", |channel| channel.display_name());
            format!(
                "{:x}\n{name}\n{period}\n{}:{:02}\n{left}\n{}:{:02}\n",
                ads.channel.0,
                period / 60,
                period % 60,
                left / 60,
                left % 60
            )
        });
        vec![Effect::AdFile(text)]
    }

    /// The time that is left goes into the file every second.
    pub(super) fn ad_file_due(&self) -> Option<Instant> {
        let counts = self.ads.as_ref().is_some_and(|ads| ads.back.is_some());
        (counts && self.settings.get(table::ADZAP_WRITE_DATA)).then(|| Instant::now() + Duration::from_secs(1))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{state, with_programmes, zapped};
    use super::*;
    use nn_ui::Action;

    #[test]
    fn back_after_the_time() {
        let Some(mut s) = state("adzap-once") else { return };
        s.start();
        let channel = s.current();
        s.settings.set(table::ADZAP_ZAP_BACK_PERIOD, 120);
        s.follow(Order::Ads(AdOrder::Start(false)), 0);
        s.act(Action::ChannelUp);
        assert_ne!(s.current(), channel);
        let begin = Instant::now();
        assert!(s.ads_due().unwrap() < begin + Duration::from_secs(106));
        s.timeout(begin + Duration::from_secs(107));
        assert_eq!(s.over.len(), 1);
        assert!(s.ads_due().unwrap() > begin + Duration::from_secs(107));
        assert_eq!(zapped(&s.timeout(begin + Duration::from_secs(121))), channel);
        assert!(s.ads.is_none());
    }

    #[test]
    fn as_long_as_the_programme_lasts() {
        let Some(mut s) = state("adzap-lasting") else { return };
        s.start();
        let channel = s.current();
        with_programmes(&mut s, 0, &[(1000, 600, "Film")]);
        s.tick(super::super::Moment { now: 1100, right: true });
        s.follow(Order::Ads(AdOrder::Start(true)), 0);
        assert_eq!(s.ads_due(), None);
        for _ in 0..2 {
            s.act(Action::ChannelUp);
            s.tick(super::super::Moment { now: 1101, right: true });
            let due = s.ads_due().unwrap();
            s.timeout(due);
            let back = s.ads_due().unwrap();
            assert_eq!(zapped(&s.timeout(back)), channel);
            assert_eq!(s.ads_due(), None);
        }
        s.tick(super::super::Moment { now: 1601, right: true });
        assert!(s.ads.is_none());
    }

    #[test]
    fn its_menu() {
        let Some(mut s) = state("adzap-menu") else { return };
        s.start();
        s.obey(Order::Ads(AdOrder::Open), 0);
        s.obey(Order::Ads(AdOrder::AskTime), 0);
        let effects = s.obey(Order::Ads(AdOrder::Time(5)), 0);
        assert!(effects.contains(&Effect::SaveSettings));
        assert_eq!((s.settings.get(table::ADZAP_ZAP_BACK_PERIOD), s.layers.len()), (300, 1));
        s.obey(Order::Ads(AdOrder::TurnFile), 0);
        let effects = s.follow(Order::Ads(AdOrder::Start(false)), 0);
        let file =
            effects.iter().find_map(|effect| if let Effect::AdFile(text) = effect { text.as_ref() } else { None });
        assert!(file.unwrap().contains("\n300\n5:00\n"));
        assert!(s.follow(Order::Ads(AdOrder::End), 0).contains(&Effect::AdFile(None)));
    }
}
