//! The drives of the box: mounting, formatting, checking, and which one holds the recordings.

use super::busy::With;
use super::over::Then;
use super::quick::Order;
use super::setup::{Does, Form, Line, Place, Takes, Words};
use super::*;
use crate::drives::{Job, News, RECORDS, Rest};
use nn_config::Settings;
use nn_drives::{Device, Drives, FILE_SYSTEMS, FileSystem, Kind, RECORD, Record};
use nn_ui::{Fact, MenuItem, Shortcut};

const SEEN: Duration = Duration::from_secs(3);

pub(super) struct DriveState {
    list: Drives,
    /// Every name there was; the pages and orders know a drive by its place here.
    names: Vec<String>,
    label: String,
    /// By its place in the list of all.
    file_system: usize,
    /// One thing at a time.
    under_way: bool,
    /// What the tool has said last.
    says: String,
}

impl DriveState {
    pub(super) fn new() -> Self {
        Self {
            list: Drives::default(),
            names: Vec::new(),
            label: RECORDS.into(),
            file_system: 0,
            under_way: false,
            says: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DriveOrder {
    /// Mounts or unmounts it.
    Turn(usize),
    Check(usize),
    Format(usize),
    /// The viewer was asked.
    FormatNow(usize),
    Record(usize),
}

pub fn rest(settings: &Settings) -> Rest {
    Rest { sleep: settings.get(table::HDD_SLEEP), noise: settings.get(table::HDD_NOISE) }
}

pub fn record(settings: &Settings) -> Record {
    Record { uuid: settings.get(table::HDD_RECORD_UUID), auto: settings.get(table::HDD_RECORD_AUTO) }
}

impl State {
    pub fn drives(&self) -> &Drives {
        &self.drives.list
    }

    fn drive(&self, at: usize) -> Option<&Device> {
        self.drives.list.find(self.drives.names.get(at)?)
    }

    fn drive_number(&self, name: &str) -> usize {
        self.drives.names.iter().position(|known| known == name).unwrap_or(usize::MAX)
    }

    /// Recordings go there now.
    fn is_written_to(&self, device: &Device) -> bool {
        let dir = self.settings.get(table::NETWORK_NFS_RECORDINGDIR);
        self.is_recording() && device.holds(dir.as_ref())
    }

    // --- pages ---

    pub(super) fn drives_lines(&self) -> Vec<Line> {
        let choices = |setting: &'static nn_config::Setting| match &setting.kind {
            nn_config::Kind::Choice { values, .. } => self.one_of(values),
            _ => Takes::One(Vec::new()),
        };
        let heading = |key| (MenuItem { name: self.text(key).to_owned(), ..MenuItem::separator() }, Does::Nothing);
        let sleep = table::HDD_SLEEP.info();
        let mut lines = vec![self.setting_line(sleep, "menu.hint_hdd_sleep", choices(sleep))];
        if nn_drives::own_noise() {
            let noise = table::HDD_NOISE.info();
            lines.push(self.setting_line(noise, "menu.hint_hdd_noise", choices(noise)));
        }
        lines.push(heading("hdd_manage"));
        let list = &self.drives.list;
        let disks: Vec<_> = list.0.iter().filter(|d| d.is_disk() && !list.is_of_system(&d.disk)).collect();
        for disk in &disks {
            let item = MenuItem {
                value: disk.title(),
                hint: self.text("menu.hint_hdd_tools").to_owned(),
                disabled: self.is_recording() || disk.kind == Kind::Rom || !nn_hal::is_root(),
                ..MenuItem::entry(disk.name.as_str())
            };
            lines.push((item, Does::Open(Form::Drive(self.drive_number(&disk.name)))));
        }
        if disks.is_empty() {
            let item = MenuItem { disabled: true, ..MenuItem::entry(self.text("hdd_not_found")) };
            lines.push((item, Does::Nothing));
        }
        // what else lies on the disk of the system is not for the viewer
        let is_ours = |part: &&Device| {
            part.has_files() && (!list.is_of_system(&part.disk) || (part.is_mounted() && !part.is_of_system()))
        };
        let parts: Vec<_> = list.0.iter().filter(is_ours).collect();
        if !parts.is_empty() {
            lines.push(heading("hdd_mount_umount"));
        }
        for part in parts {
            let state = self.text(if part.is_mounted() { "hdd_umount" } else { "hdd_mount" });
            let is_record = part.points.iter().any(|point| point.as_os_str() == RECORD);
            let record = if is_record { format!("{}, ", self.text("drives.record")) } else { String::new() };
            let item = MenuItem {
                value: format!("{record}{state}"),
                disabled: self.is_written_to(part) || !part.can_mount() || !nn_hal::is_root(),
                ..MenuItem::entry(part.describe())
            };
            lines.push((item, Does::Do(Order::Drive(DriveOrder::Turn(self.drive_number(&part.name))))));
        }
        lines
    }

    pub(super) fn drive_title(&self, at: usize) -> String {
        self.drive(at).map_or_else(|| self.text("hdd_umounted").to_owned(), Device::title)
    }

    /// Nothing for one that was pulled out.
    pub(super) fn drive_lines(&self, at: usize) -> Vec<Line> {
        let Some(disk) = self.drive(at) else { return Vec::new() };
        let mut lines = Vec::new();
        for part in self.drives.list.parts_of(&disk.disk) {
            if FileSystem::of(&part.fs).is_some_and(FileSystem::can_be_checked) {
                let item = MenuItem { value: part.describe(), ..self.named("hdd_check", "menu.hint_hdd_check") };
                lines.push((item, Does::Do(Order::Drive(DriveOrder::Check(self.drive_number(&part.name))))));
            }
        }
        let known = FILE_SYSTEMS.iter().enumerate().filter(|(_, fs)| fs.can_be_made());
        let known: Vec<(i64, String)> = known.map(|(at, fs)| (at as i64, fs.name.to_owned())).collect();
        if known.is_empty() || !nn_drives::can_partition() {
            return lines;
        }
        if !lines.is_empty() {
            lines.push((MenuItem::separator(), Does::Nothing));
        }
        let name = self.named("hdd_fs", "menu.hint_hdd_fmt");
        lines.push(self.value_line(name, Place::FileSystem, Takes::One(known)));
        let label = MenuItem { value: self.drives.label.clone(), ..self.named("hdd_label", "menu.hint_hdd_label") };
        lines.push((label, Does::Write(Words::DriveLabel)));
        let format =
            MenuItem { key: Some(Shortcut::Colour(Colour::Red)), ..self.named("hdd_format", "menu.hint_hdd_format") };
        lines.push((format, Does::Do(Order::Drive(DriveOrder::Format(at)))));
        lines
    }

    pub(super) fn file_system_number(&self) -> i64 {
        self.drives.file_system as i64
    }

    pub(super) fn set_file_system(&mut self, number: i64) {
        self.drives.file_system = usize::try_from(number).unwrap_or(0).min(FILE_SYSTEMS.len() - 1);
    }

    pub(super) fn drive_label(&self) -> String {
        self.drives.label.clone()
    }

    pub(super) fn set_drive_label(&mut self, text: &str) -> Vec<Effect> {
        let clean = text.chars().filter(|c| !c.is_control() && *c != '/').collect::<String>();
        clean.trim().clone_into(&mut self.drives.label);
        self.renew_forms(false);
        vec![Effect::Draw]
    }

    // --- orders ---

    pub(super) fn drive_order(&mut self, order: DriveOrder) -> Vec<Effect> {
        let (DriveOrder::Turn(at)
        | DriveOrder::Check(at)
        | DriveOrder::Format(at)
        | DriveOrder::FormatNow(at)
        | DriveOrder::Record(at)) = order;
        let Some(device) = self.drive(at).cloned() else { return Vec::new() };
        if self.drives.under_way {
            return Vec::new();
        }
        let is_busy = self.drives.list.parts_of(&device.disk).any(|part| self.is_written_to(part));
        if is_busy || (self.is_recording() && matches!(order, DriveOrder::Record(_))) {
            return self.tell_of("hdd_umount_warn");
        }
        let name = device.name.clone();
        let (job, title) = match order {
            DriveOrder::Format(_) => {
                let text = format!("{name}: {}\n{}", device.title(), self.text("hdd_format_warn"));
                let yes = Order::Drive(DriveOrder::FormatNow(at));
                return self.ask_only_viewer(&text, Then { yes, no: None, late: None });
            }
            DriveOrder::Turn(_) if device.is_mounted() => (Job::Unmount(name), None),
            DriveOrder::Turn(_) => (Job::Mount(name), None),
            DriveOrder::Check(_) => (Job::Check(name), Some("hdd_check")),
            DriveOrder::Record(_) => (Job::Record(name), None),
            DriveOrder::FormatNow(_) => {
                let Some(fs) = FILE_SYSTEMS.get(self.drives.file_system) else { return Vec::new() };
                (Job::Format { disk: name, fs, label: self.drives.label.clone() }, Some("hdd_format"))
            }
        };
        // it writes to a drive all the time
        let mut effects = if matches!(job, Job::Mount(_)) { Vec::new() } else { self.stop_shift() };
        self.drives.under_way = true;
        effects.extend(title.map(|title| self.show_busy(With::Drives, title, Vec::new())).unwrap_or_default());
        effects.extend([Effect::Drives(job), Effect::Draw]);
        effects
    }

    /// For a client. False if it cannot be done now.
    pub fn turn_drive(&mut self, name: &str, on: bool) -> (bool, Vec<Effect>) {
        let at = self.drive_number(name);
        let Some(device) = self.drive(at) else { return (false, Vec::new()) };
        if device.is_mounted() == on {
            return (true, Vec::new());
        }
        if self.drives.under_way || device.is_of_system() || self.is_written_to(device) || !device.can_mount() {
            return (false, Vec::new());
        }
        (true, self.drive_order(DriveOrder::Turn(at)))
    }

    // --- news ---

    fn note_drive(&mut self, text: &str) -> Vec<Effect> {
        let title = self.text("hdd_settings").to_owned();
        let note = DialogScreen::hint(self.skin.clone(), self.size, title, text);
        self.note(note, SEEN)
    }

    /// Whether the recordings are to go there.
    fn offer_drive(&mut self, device: &Device) -> Vec<Effect> {
        if self.is_recording() || self.is_away() || self.has_page() {
            return Vec::new();
        }
        let label = if device.label.is_empty() { String::new() } else { format!(" ({})", device.label) };
        let text = format!("{}{label}\n{}", device.title(), self.text("hdd_set_recdir"));
        let yes = Order::Drive(DriveOrder::Record(self.drive_number(&device.name)));
        self.ask_only_viewer(&text, Then { yes, no: None, late: None })
    }

    fn know_drives(&mut self, list: Drives) -> Vec<Effect> {
        for device in &list.0 {
            if !self.drives.names.contains(&device.name) {
                self.drives.names.push(device.name.clone());
            }
        }
        self.drives.list = list;
        self.renew_forms(false);
        self.refresh()
    }

    fn keep_record(&mut self, record: &Record) -> Vec<Effect> {
        self.settings.set(table::HDD_RECORD_UUID, record.uuid.clone());
        self.settings.set(table::HDD_RECORD_AUTO, record.auto);
        vec![Effect::SaveSettings]
    }

    pub fn drive_news(&mut self, news: News) -> Vec<Effect> {
        let failed = |state: &mut Self, key, is_done| {
            state.drives.under_way = false;
            if is_done { Vec::new() } else { state.tell_of(key) }
        };
        match news {
            News::Drives(list) => self.know_drives(list),
            News::NewRecord(record) => self.keep_record(&record),
            News::Came(device, is_for_recordings) => {
                self.know_name(&device.name);
                let text = format!("{}: {}", device.name, self.text("hdd_mount_ok"));
                let mut effects = self.note_drive(&text);
                if is_for_recordings {
                    effects.extend(self.offer_drive(&device));
                }
                effects
            }
            News::Useless(device) => {
                let text = format!("{}: {}", device.disk, self.text("hdd_not_mountable"));
                self.note_drive(&text)
            }
            News::Gone(name) => {
                let text = format!("{name}: {}", self.text("hdd_umounted"));
                self.note_drive(&text)
            }
            News::Mounted(None) => failed(self, "drives.not_mounted", false),
            News::Mounted(Some((device, is_for_recordings))) => {
                self.drives.under_way = false;
                self.know_name(&device.name);
                // it is the only way back to the one before
                if is_for_recordings { self.offer_drive(&device) } else { Vec::new() }
            }
            News::Unmounted(done) => failed(self, "drives.in_use", done),
            News::Step(step) => {
                if !step.says.is_empty() {
                    self.drives.says = step.says;
                }
                let mut facts = vec![Fact::Text(self.drives.says.clone())];
                if let Some(percent) = step.whole {
                    facts.push(Fact::Level(String::new(), format!("{percent} %"), u16::from(percent) * 10));
                }
                facts.extend([Fact::Gap, Fact::Text(self.text("drives.stays_on").to_owned())]);
                self.say_busy(With::Drives, facts)
            }
            News::Formatted(made) => {
                self.drives.under_way = false;
                let mut effects = self.close_busy(With::Drives);
                effects.extend(match made {
                    None => self.tell_of("hdd_format_failed"),
                    Some((device, true)) => {
                        self.know_name(&device.name);
                        self.offer_drive(&device)
                    }
                    Some((device, false)) => {
                        let text = format!("{}: {}", device.name, self.text("hdd_mount_ok"));
                        self.note_drive(&text)
                    }
                });
                effects
            }
            News::Checked(errors) => {
                self.drives.under_way = false;
                let mut effects = self.close_busy(With::Drives);
                effects.extend(self.tell_of(match errors {
                    None => "hdd_check_failed",
                    Some(true) => "hdd_check_repaired",
                    Some(false) => "hdd_check_ok",
                }));
                effects
            }
            News::Chosen(None) => failed(self, "drives.in_use", false),
            News::Chosen(Some(record)) => {
                self.drives.under_way = false;
                let mut effects = self.keep_record(&record);
                let dir = format!("{RECORD}/movies");
                effects.extend(self.set_text(table::NETWORK_NFS_RECORDINGDIR.info().key, &dir));
                effects
            }
        }
    }

    /// The news of a drive may come before the list it is in.
    fn know_name(&mut self, name: &str) {
        if !self.drives.names.iter().any(|known| known == name) {
            self.drives.names.push(name.to_owned());
        }
    }
}
