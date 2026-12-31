//! Standby, and what switches the box off.

use super::over::Asks;
use super::quick::Order;
use super::{Effect, Later, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_script::Integration;
use nn_timer::{Power, PowerRules, Status, Step};
use nn_ui::{Action, MenuItem};
use std::time::{Duration, Instant};

/// The sleep timer can be skipped this many seconds before it is due.
const SLEEP_NOTICE: i64 = 60;
/// Minutes the menu offers for it.
const SLEEP_CHOICES: [i64; 8] = [15, 30, 45, 60, 90, 120, 150, 180];
/// Programmes end later than they say.
const SLEEP_AFTER: i64 = 150;

/// How the program ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Only itself.
    Quit,
    PowerOff,
    Reboot,
    Restart,
}

pub(super) struct Rest {
    power: Power,
    begun: Instant,
    pub(super) is_standby: bool,
    /// `shutdown_real_rcdelay`: holding the power key switches the box off.
    hold_is_off: bool,
    /// Somebody has pressed a key.
    touched: bool,
}

impl Rest {
    pub(super) fn new() -> Self {
        Self {
            power: Power::new(PowerRules::default(), 0),
            begun: Instant::now(),
            is_standby: false,
            hold_is_off: false,
            touched: false,
        }
    }

    fn seconds(&self) -> i64 {
        self.begun.elapsed().as_secs() as i64
    }
}

/// As the setting power_off_selected counts them.
fn power_number(order: &Order) -> Option<i64> {
    match order {
        Order::Standby => Some(0),
        Order::ShutDown => Some(1),
        Order::Exit(Exit::Reboot, _) => Some(2),
        _ => None,
    }
}

impl State {
    pub fn set_can_shutdown(&mut self, can_shutdown: bool) {
        self.rest.power.rules.can_shutdown = can_shutdown;
    }

    pub(super) fn take_power_options(&mut self) {
        let settings = &self.settings;
        let can_shutdown = self.rest.power.rules.can_shutdown;
        self.rest.hold_is_off = settings.get(table::SHUTDOWN_REAL_RCDELAY);
        self.rest.power.rules = PowerRules {
            can_shutdown,
            real_shutdown: settings.get(table::SHUTDOWN_REAL),
            wait_for_recordings: settings.get(table::SHUTDOWN_BLOCK_WHILE_RECORDING),
            standby_minutes: settings.get(table::SHUTDOWN_COUNT),
            idle_minutes: settings.get(table::SHUTDOWN_MIN),
        };
    }

    pub fn is_in_standby(&self) -> bool {
        self.rest.is_standby
    }

    pub fn set_streaming(&mut self, on: bool) {
        self.is_streaming = on;
    }

    fn power_status(&self) -> Status {
        let ahead = self.schedule.as_ref().filter(|_| self.moment.right);
        Status {
            standby: self.rest.is_standby,
            recording: self.schedule.as_ref().is_some_and(|s| !s.recorded_now().is_empty())
                || !self.media.loading.is_empty()
                || !self.media.taping.is_empty(),
            recording_ahead: ahead.is_some_and(|s| s.is_recording_ahead(self.moment.now)),
            scanning: self.scanning.is_some() || self.is_writing() || self.rest.is_standby && self.reads_guide,
            streaming: self.is_streaming,
        }
    }

    // --- standby ---

    /// Without `cec` the TV set stays as it is.
    pub fn go_to_standby(&mut self, cec: bool) -> Vec<Effect> {
        if self.rest.is_standby || self.is_writing() {
            return Vec::new();
        }
        if let Some(effects) = self.after_program(Later::Standby { cec }) {
            return effects;
        }
        let mut effects = self.drop_page("standby or shutdown");
        effects.extend(self.end_plugins());
        effects.extend(self.end_film());
        effects.extend(self.end_shift());
        // a question for the viewer counts as answered with no
        self.over.clear();
        while !self.layers.is_empty() {
            effects.extend(self.pop());
        }
        effects.extend(self.forget_playing());
        // whoever waits for a channel need not wait any longer
        self.zaps += 1;
        self.rest.is_standby = true;
        self.stop_listening();
        effects.retain(|effect| !matches!(effect, Effect::Draw | Effect::Clear));
        effects.push(Effect::Standby { on: true, cec });
        effects
    }

    pub fn wake(&mut self, cec: bool) -> Vec<Effect> {
        if !std::mem::take(&mut self.rest.is_standby) {
            return Vec::new();
        }
        self.rest.power.left_standby();
        let mut effects = vec![Effect::Standby { on: false, cec }];
        // messages may have come meanwhile
        self.rearranged = true;
        effects.extend(self.refresh());
        effects.extend(self.tune_in_again());
        effects
    }

    /// The channel that was on last, or one that is recorded if that leaves no other choice.
    pub(super) fn tune_in_again(&mut self) -> Vec<Effect> {
        let channel = self.current().filter(|channel| self.can_zap(*channel));
        let Some(channel) = channel.or_else(|| self.recorded_channel()) else { return Vec::new() };
        let at = self.place_of(channel);
        at.into_iter().for_each(|at| self.mark(at));
        self.tune_in(channel)
    }

    /// The first recorded one that can be watched.
    fn recorded_channel(&self) -> Option<ChannelId> {
        let recorded = self.schedule.as_ref()?.recorded_now();
        recorded.into_iter().find(|id| self.is_known(*id))
    }

    /// Somebody is there.
    pub(super) fn stay_awake(&mut self) {
        let now = self.rest.seconds();
        self.rest.power.key(now);
        if !std::mem::replace(&mut self.rest.touched, true)
            && let Some(schedule) = &mut self.schedule
        {
            schedule.stay_on();
        }
    }

    /// None if the key has nothing to do with it.
    pub(super) fn act_on_power(&mut self, action: &Action) -> Option<Vec<Effect>> {
        self.stay_awake();
        match action {
            Action::Standby | Action::PowerMenu | Action::Confirm if self.rest.is_standby => Some(self.wake(true)),
            _ if self.rest.is_standby => Some(Vec::new()),
            Action::Standby => Some(self.go_to_standby(true)),
            Action::PowerMenu if self.rest.hold_is_off => Some(self.shut_down()),
            // the menu would lie on the screens of a plugin
            Action::PowerMenu if self.depth > 0 || self.is_away() => Some(Vec::new()),
            Action::PowerMenu => Some(self.show_power()),
            _ => None,
        }
    }

    // --- off ---

    pub fn shut_down(&mut self) -> Vec<Effect> {
        let step = self.rest.power.shutdown(self.rest.seconds(), &self.power_status());
        self.take_step(step)
    }

    /// Asks first if a recording runs, unless the viewer is sure.
    pub fn exit(&mut self, exit: Exit, sure: bool) -> Vec<Effect> {
        if self.is_writing() {
            return Vec::new();
        }
        // a question could not be seen over a program
        if sure || self.is_away() || !self.power_status().recording {
            return self.leave_as(exit);
        }
        let text = self.text("shutdown.recording_query").to_owned();
        self.ask(&text, false, Order::Exit(exit, true))
    }

    fn leave_as(&mut self, exit: Exit) -> Vec<Effect> {
        self.after_program(Later::Exit(exit)).unwrap_or_else(|| vec![Effect::Exit(exit)])
    }

    fn off(&self) -> Exit {
        if self.rest.power.rules.can_shutdown { Exit::PowerOff } else { Exit::Quit }
    }

    pub(super) fn take_step(&mut self, step: Step) -> Vec<Effect> {
        let real = self.rest.power.rules.real_shutdown;
        let sleep = if real { "shutdowntimer.announce" } else { "sleeptimerbox.announce" };
        match step {
            Step::Nothing => Vec::new(),
            Step::Standby => self.go_to_standby(true),
            Step::ShutDown if self.is_writing() => Vec::new(),
            Step::ShutDown => self.leave_as(self.off()),
            // nobody would see it
            Step::AskAboutRecording if self.rest.is_standby => Vec::new(),
            Step::AskAboutRecording => self.exit(self.off(), false),
            Step::AskToSkipSleep => self.ask_over(sleep, Asks::SkipSleep, Duration::from_secs(30)),
            Step::AskToSkipShutdown => {
                self.ask_over("shutdowntimer.announce", Asks::SkipShutdown, Duration::from_secs(30))
            }
            Step::Idle { ask } => {
                let mut effects = vec![Effect::Script("inactivity.on")];
                if ask {
                    effects.extend(self.ask_over(sleep, Asks::Idle, Duration::from_secs(60)));
                }
                effects
            }
        }
    }

    /// The viewer has answered, or the time for it is over.
    pub(super) fn power_answer(&mut self, asked: Asks, answer: Option<bool>) -> Vec<Effect> {
        match (asked, answer) {
            (Asks::SkipSleep, Some(true)) => self.rest.power.skip_sleep(),
            (Asks::SkipShutdown, Some(true)) => self.rest.power.skip_shutdown(),
            (Asks::Idle, None) => {
                let step = self.rest.power.idle_confirmed(self.rest.seconds(), &self.power_status());
                return self.take_step(step);
            }
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn power_timer(&mut self, event: &nn_timer::Event) -> Vec<Effect> {
        let (now, status) = (self.rest.seconds(), self.power_status());
        let power = &mut self.rest.power;
        let step = match event {
            nn_timer::Event::SleepAnnounced => power.sleep_announced(&status),
            nn_timer::Event::Sleep => power.sleep(now, &status),
            nn_timer::Event::ShutdownAnnounced => power.shutdown_announced(&status),
            nn_timer::Event::Shutdown => power.shutdown_due(now, &status),
            nn_timer::Event::Standby(true) => return self.go_to_standby(true),
            nn_timer::Event::Standby(false) => return self.wake(true),
            _ => return Vec::new(),
        };
        self.take_step(step)
    }

    /// Goes off by itself after a time in standby or without a key.
    pub(super) fn run_power(&mut self) -> Vec<Effect> {
        let step = self.rest.power.tick(self.rest.seconds(), &self.power_status());
        self.take_step(step)
    }

    pub(super) fn power_deadline(&self) -> Option<Instant> {
        let next = self.rest.power.next(&self.power_status())?;
        Some(self.rest.begun + Duration::from_secs(next.max(0) as u64))
    }

    // --- menus ---

    pub(super) fn show_power(&mut self) -> Vec<Effect> {
        let entry = |key: &str, order| (MenuItem::entry(self.text(key)), Some(order));
        let mut sleep = entry("mainmenu.sleeptimer", Order::SleepTimer);
        sleep.0.value = self.sleep_text(self.sleep_left());
        sleep.1.take_if(|_| !self.moment.right);
        let mut entries = vec![entry("mainmenu.standby", Order::Standby), sleep];
        if self.rest.power.rules.can_shutdown {
            entries.push(entry("mainmenu.shutdown", Order::ShutDown));
            entries.push(entry("mainmenu.reboot", Order::Exit(Exit::Reboot, false)));
        }
        entries.push(entry("servicemenu.restart", Order::Exit(Exit::Restart, false)));
        entries.push(entry("rclock.title", Order::Lock(false)));
        entries.extend(self.plugins_of(Integration::Power).map(super::quick::plugin_entry));
        let title = self.text("mainmenu.poweroff_menu").to_owned();
        let last = self.settings.get(table::POWER_OFF_SELECTED);
        let is_last = |(_, order): &(_, Option<Order>)| order.as_ref().and_then(power_number) == Some(last);
        let selected = entries.iter().position(is_last).unwrap_or(0);
        self.show_choice(&title, entries, selected)
    }

    /// It is the one that is chosen in the menu the next time.
    pub(super) fn keep_power_choice(&mut self, order: &Order) {
        if let Some(number) = power_number(order) {
            self.settings.set(table::POWER_OFF_SELECTED, number);
        }
    }

    /// Minutes until the sleep timer.
    fn sleep_left(&self) -> Option<i64> {
        self.schedule.as_ref()?.sleep_minutes(self.moment.now)
    }

    fn sleep_text(&self, minutes: Option<i64>) -> String {
        match minutes {
            Some(minutes) => format!("{minutes} {}", self.text("unit.short.minute")),
            None => self.text("options.off").to_owned(),
        }
    }

    pub(super) fn show_sleep(&mut self) -> Vec<Effect> {
        let entry = |minutes| (MenuItem::entry(self.sleep_text(minutes)), Some(Order::Sleep(minutes)));
        let mut entries = vec![entry(None)];
        let now = self.moment.now;
        let current = self.current().and_then(|id| self.programmes.now_next(id, now).current);
        let left = current.map(|current| (current.start + i64::from(current.duration) + SLEEP_AFTER - now) / 60);
        let has_end = left.is_some_and(|left| self.moment.right && (1..1000).contains(&left));
        if has_end {
            let mut item = entry(left);
            item.0.value = self.text("sleeptimerbox.programme").to_owned();
            entries.push(item);
        }
        entries.extend(SLEEP_CHOICES.map(|minutes| entry(Some(minutes))));
        // what is usual is marked, or what is set
        let usual = match self.settings.get(table::SLEEPTIMER_MIN) {
            _ if self.sleep_left().is_some() => 0,
            0 => usize::from(has_end),
            minutes => {
                SLEEP_CHOICES.iter().position(|choice| *choice == minutes).map_or(0, |at| at + 1 + usize::from(has_end))
            }
        };
        let title = self.text("sleeptimerbox.title").to_owned();
        self.show_choice(&title, entries, usual)
    }

    pub(super) fn set_sleep(&mut self, minutes: Option<i64>) -> Vec<Effect> {
        let now = self.moment.now;
        self.with_timers(|timers, world| match minutes {
            Some(minutes) => {
                let alarm = now + minutes * 60;
                timers.set_sleep(alarm - SLEEP_NOTICE, alarm, world);
            }
            None => {
                if let Some(id) = timers.sleep_timer().map(|timer| timer.id) {
                    timers.remove(id);
                }
            }
        });
        Vec::new()
    }
}
