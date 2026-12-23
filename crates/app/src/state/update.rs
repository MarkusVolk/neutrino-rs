//! The update of the software: images from the net or from a disk, the slots they go into, and the slot that starts.

use super::browse::Aim;
use super::live::Moment;
use super::over::Then;
use super::quick::Order;
use super::{Content, Effect, State};
use crate::update::{Image, Job, LoadFault, News, Slot, SlotState, Step, Version, Written, Zip};
use nn_config::table;
use nn_ui::{Action, Fact, FactsScreen, MenuItem};
use std::path::PathBuf;

/// Seconds from one look for a new image to the next.
const LOOK: i64 = 6 * 3600;

#[derive(Default)]
pub(super) struct Update {
    /// The box can write images.
    has_slots: bool,
    /// Somebody waits for what is done now.
    under_way: bool,
    /// It must not be stopped.
    writes: bool,
    /// There is a newer image than the one that runs.
    pub(super) is_newer: bool,
    looked: Option<i64>,
}

fn kind_text(kind: char) -> &'static str {
    match kind {
        '0' => "flashupdate.type_release",
        '1' => "flashupdate.type_beta",
        '2' => "flashupdate.type_nightly",
        '9' => "flashupdate.type_selfmade",
        'L' => "flashupdate.type_locale",
        'S' => "flashupdate.type_settings",
        'A' => "flashupdate.type_addon",
        'U' => "flashupdate.type_update",
        'T' => "flashupdate.type_text",
        _ => "flashupdate.type_unknown",
    }
}

/// Puts the values into the text, one after the other.
fn filled(text: &str, values: &[&str]) -> String {
    let mut parts = text.split('%');
    let mut values = values.iter();
    let mut result = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        result.push_str(values.next().unwrap_or(&""));
        result.push_str(part.strip_prefix(['s', 'd']).unwrap_or(part));
    }
    result
}

impl State {
    pub fn set_slots(&mut self, has_slots: bool) {
        self.update.has_slots = has_slots;
    }

    pub(super) fn has_slots(&self) -> bool {
        self.update.has_slots
    }

    fn addresses(&self) -> Option<PathBuf> {
        let file = PathBuf::from(self.settings.get(table::SOFTUPDATE_URL_FILE));
        file.is_file().then_some(file)
    }

    /// Whether the entry of a page can be chosen now.
    pub(super) fn is_possible(&self, order: &Order) -> bool {
        match order {
            Order::OnlineImages => !self.is_taken() && self.addresses().is_some(),
            Order::LocalImage => !self.is_taken(),
            _ => true,
        }
    }

    /// An image is written, which nothing may disturb.
    pub fn is_writing(&self) -> bool {
        self.update.writes
    }

    fn with(&self, key: &str, values: &[&str]) -> String {
        filled(self.text(key), values)
    }

    // --- under way ---

    fn begin_update(&mut self, job: Job) -> Vec<Effect> {
        self.update.under_way = true;
        self.update.writes = matches!(job, Job::Write { .. } | Job::Start(_));
        let title = self.label("flashupdate.head");
        let mut screen = FactsScreen::new(self.skin.clone(), self.profile.clone(), self.size, title);
        screen.set_clock(self.clock());
        let mut effects = self.push(Content::Updating(Box::new(screen)));
        effects.push(Effect::Update(Some(job)));
        effects
    }

    /// The window goes, and what was under it is there again.
    fn close_update(&mut self) -> Vec<Effect> {
        (self.update.under_way, self.update.writes) = (false, false);
        self.layers.retain(|layer| !matches!(layer.content, Content::Updating(_)));
        self.rearranged = true;
        self.refresh()
    }

    pub(super) fn act_on_update(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Back if !self.update.writes => {
                let mut effects = vec![Effect::Update(None)];
                effects.extend(self.close_update());
                effects
            }
            action => self.act_on_sound(action),
        }
    }

    /// Looks for a new image now and then, if the viewer wants it.
    pub(super) fn look_for_update(&mut self, moment: Moment) -> Option<Effect> {
        if !self.settings.get(table::SOFTUPDATE_AUTOCHECK) || !moment.right {
            return None;
        }
        let is_due = self.update.looked.is_none_or(|at| !(at..at + LOOK).contains(&moment.now));
        if !self.has_slots() || self.update.under_way || !is_due {
            return None;
        }
        self.update.looked = Some(moment.now);
        Some(Effect::Update(Some(Job::Find { addresses: self.addresses()?, looks: true })))
    }

    pub fn update_news(&mut self, news: News) -> Vec<Effect> {
        if let News::Newer(newer) = news {
            self.update.is_newer = newer;
            return Vec::new();
        }
        // stopped meanwhile
        if !self.update.under_way {
            return Vec::new();
        }
        if let News::Step(step, percent) = news {
            return self.show_step(step, percent);
        }
        let mut effects = self.close_update();
        effects.extend(match news {
            News::Found(running, images) => self.show_images(&running, images),
            News::Loaded(Ok(zip)) => {
                let text = self.text("flashupdate.install_image").to_owned();
                self.ask(&text, true, Order::ChooseSlot(zip))
            }
            News::Loaded(Err(fault)) => self.tell_of(match fault {
                LoadFault::InMemory => "flashupdate.update_dir_ram",
                LoadFault::NotLoaded => "flashupdate.getupdatefileerror",
                LoadFault::WrongSum => "flashupdate.md5sumerror",
            }),
            News::Slots(slots, zip) => self.show_slots(&slots, zip),
            News::Written(slot, written) => {
                let slot = slot.to_string();
                let text = match written {
                    Written::Restart => self.text("flashupdate.slot_restart").to_owned(),
                    Written::Done => self.with("flashupdate.slot_written", &[&slot]),
                    Written::NoRoom => self.with("flashupdate.slot_no_room", &[&slot]),
                    Written::Failed(why) => self.with("flashupdate.slot_failed", &[&why]),
                };
                self.tell(&text)
            }
            News::Started(_, Ok(())) => Vec::new(),
            News::Started(slot, Err(why)) => {
                let text = self.with("flashupdate.slot_start_failed", &[&slot.to_string(), &why]);
                self.tell(&text)
            }
            News::Step(..) | News::Newer(_) => Vec::new(),
        });
        effects
    }

    fn show_step(&mut self, step: Step, percent: u8) -> Vec<Effect> {
        let text = self.label(match step {
            Step::Lists => "flashupdate.getinfofile",
            Step::Load => "flashupdate.getupdatefile",
            Step::Check => "flashupdate.md5check",
            Step::Slots => "flashupdate.boot_slot",
            Step::Prepare => "flashupdate.slot_step_prepare",
            Step::Unzip => "flashupdate.slot_step_unzip",
            Step::Kernel => "flashupdate.slot_step_kernel",
            Step::System => "flashupdate.slot_step_rootfs",
        });
        let level = match step {
            Step::Lists | Step::Slots => Fact::Text(text),
            _ => Fact::Level(text, format!("{percent} %"), u16::from(percent) * 10),
        };
        let mut facts = vec![level];
        if self.update.writes {
            facts.extend([Fact::Gap, Fact::Text(self.text("update.stays_on").to_owned())]);
        }
        for layer in &mut self.layers {
            if let Content::Updating(screen) = &mut layer.content {
                screen.set(facts);
                return vec![Effect::Draw];
            }
        }
        Vec::new()
    }

    // --- choosing ---

    pub(super) fn find_images(&mut self) -> Vec<Effect> {
        if self.is_taken() {
            return self.tell_of("flashupdate.recording_running");
        }
        let Some(addresses) = self.addresses() else { return self.tell_of("flashupdate.getinfofileerror") };
        self.begin_update(Job::Find { addresses, looks: false })
    }

    fn describe_image(&self, version: &Version) -> String {
        let kind = self.text(kind_text(version.kind));
        format!("{kind} {} - {}, {}", version.number, version.date(), version.time())
    }

    fn show_images(&mut self, running: &Version, images: Vec<Image>) -> Vec<Effect> {
        if images.is_empty() {
            return self.tell_of("flashupdate.getinfofileerror");
        }
        let heading = |name: &str| (MenuItem { name: name.to_owned(), ..MenuItem::separator() }, None);
        let mut entries = vec![heading(self.text("flashupdate.currentversion_sep"))];
        entries.push((MenuItem::entry(self.describe_image(running)), None));
        let (mut list, mut first) = (String::new(), None);
        for image in images {
            if image.list != list {
                entries.push(heading(&image.list));
                list.clone_from(&image.list);
            }
            let item = MenuItem { value: image.name.clone(), ..MenuItem::entry(self.describe_image(&image.version)) };
            let order = image.is_for_slot().then(|| Order::Image(Box::new(image)));
            if order.is_some() {
                first.get_or_insert(entries.len());
            }
            entries.push((item, order));
        }
        let title = self.text("flashupdate.selectimage").to_owned();
        self.show_choice(&title, entries, first.unwrap_or(0))
    }

    pub(super) fn ask_for_image(&mut self, image: Box<Image>) -> Vec<Effect> {
        let version = &image.version;
        let kind = self.text(kind_text(version.kind));
        let text = self.with("flashupdate.msgbox", &[kind, &version.number, &version.date(), &version.time()]);
        self.ask(&text, true, Order::LoadImage(image))
    }

    pub(super) fn load_image(&mut self, image: Image) -> Vec<Effect> {
        let dir = PathBuf::from(self.settings.get(table::UPDATE_DIR));
        self.begin_update(Job::Load(image, dir))
    }

    pub(super) fn choose_zip(&mut self) -> Vec<Effect> {
        let dir = PathBuf::from(self.settings.get(table::UPDATE_DIR));
        vec![Effect::Browse(Aim::Image, dir)]
    }

    pub(super) fn zip_chosen(&mut self, path: PathBuf) -> Vec<Effect> {
        let text = self.text("flashupdate.noversion").to_owned();
        self.ask(&text, true, Order::ChooseSlot(Zip { path, is_loaded: false }))
    }

    /// For an image, or only to start one.
    pub(super) fn list_slots(&mut self, zip: Option<Zip>) -> Vec<Effect> {
        if zip.is_some() && self.is_taken() {
            return self.tell_of("flashupdate.recording_running");
        }
        self.begin_update(Job::Slots(zip))
    }

    /// The date of its image, and whether it runs or starts next.
    fn slot_words(&self, slot: &Slot) -> String {
        let image = match (slot.state, slot.version.date()) {
            (SlotState::Empty, _) => self.text("flashupdate.slot_empty").to_owned(),
            (_, date) if date.is_empty() => self.text("flashupdate.slot_unknown").to_owned(),
            (_, date) => format!("{date} {}", slot.version.time()),
        };
        let runs = slot.state == SlotState::Running;
        let words = [(runs, "flashupdate.slot_running"), (slot.next && !runs, "flashupdate.slot_next")];
        let words = words.into_iter().filter(|(is_so, _)| *is_so).map(|(_, key)| self.text(key).to_owned());
        std::iter::once(image).chain(words).collect::<Vec<_>>().join(", ")
    }

    fn show_slots(&mut self, slots: &[Slot], zip: Option<Zip>) -> Vec<Effect> {
        if slots.is_empty() {
            return self.tell_of("update.no_slots");
        }
        let entry = |slot: &Slot| {
            let name = self.with("flashupdate.slot", &[&slot.number.to_string()]);
            let runs = slot.state == SlotState::Running;
            let order = match &zip {
                Some(zip) => Some(Order::WriteSlot { zip: zip.clone(), slot: slot.number, own: runs }),
                None if slot.state == SlotState::Empty || (runs && slot.next) => None,
                None => Some(Order::StartSlot { slot: slot.number, own: runs }),
            };
            (MenuItem { value: self.slot_words(slot), ..MenuItem::entry(name) }, order)
        };
        let selected = slots.iter().position(|slot| slot.next).unwrap_or(0);
        let title = if zip.is_some() { "flashupdate.choose_slot" } else { "flashupdate.boot_slot" };
        let entries = slots.iter().map(entry).collect();
        self.show_list(title, entries, "update.no_slots", selected)
    }

    /// Which image the box starts is for the viewer to decide.
    pub(super) fn ask_to_start(&mut self, slot: u32, own: bool) -> Vec<Effect> {
        let key = if own { "flashupdate.slot_keep" } else { "flashupdate.slot_start" };
        let text = self.with(key, &[&slot.to_string()]);
        self.ask_only_viewer(&text, Then { yes: Order::UpdateNow(Job::Start(slot)), no: None })
    }

    pub(super) fn ask_to_write(&mut self, zip: Zip, slot: u32, own: bool) -> Vec<Effect> {
        let key = if own { "flashupdate.slot_own" } else { "flashupdate.slot_overwrite" };
        let text = self.with(key, &[&slot.to_string()]);
        let write = Order::UpdateNow(Job::Write { zip: zip.clone(), slot, boot: false });
        let yes = if own { write } else { Order::AskToBoot(zip, slot) };
        self.ask_only_viewer(&text, Then { yes, no: None })
    }

    pub(super) fn ask_to_boot(&mut self, zip: Zip, slot: u32) -> Vec<Effect> {
        let text = self.with("flashupdate.slot_start_after", &[&slot.to_string()]);
        let write = |boot| Order::UpdateNow(Job::Write { zip: zip.clone(), slot, boot });
        self.ask_only_viewer(&text, Then { yes: write(true), no: Some(write(false)) })
    }

    pub(super) fn update_now(&mut self, job: Job) -> Vec<Effect> {
        if self.is_taken() {
            return self.tell_of("flashupdate.recording_running");
        }
        self.begin_update(job)
    }
}

#[cfg(test)]
mod tests {
    use super::filled;

    #[test]
    fn texts_with_values() {
        assert_eq!(filled("Slot %d failed:\n%s", &["2", "100% full"]), "Slot 2 failed:\n100% full");
        assert_eq!(filled("nothing", &["2"]), "nothing");
    }
}
