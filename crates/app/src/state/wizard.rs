//! What a box is asked at its very first start: the pages of the settings that matter, one after the other.

use super::quick::Order;
use super::*;
use nn_ui::pictures::Known;

const STEPS: usize = 9;

impl State {
    /// `initial` has channel lists that came with the program.
    pub fn begin_wizard(&mut self, picture: PathBuf, initial: Option<PathBuf>) {
        self.wizard = Some(Wizard { step: 0, picture, initial });
        self.settings.set_wizard(true);
        self.rearranged = true;
    }

    pub(super) fn has_wizard(&self) -> bool {
        self.wizard.is_some()
    }

    /// The viewer wants none of the rest.
    pub(super) fn end_wizard(&mut self) -> Vec<Effect> {
        if self.wizard.take().is_none() {
            return Vec::new();
        }
        println!("[wizard] over");
        self.settings.set_wizard(false);
        self.rearranged = true;
        vec![Effect::SaveSettings]
    }

    /// Ends its pages, for somebody who does not know the keys yet.
    pub(super) fn way_on(&self) -> Option<[MenuItem; 2]> {
        self.has_wizard().then(|| [MenuItem::separator(), MenuItem::entry(self.text("menu.next"))])
    }

    /// Opens the next page once the one before is closed.
    pub(super) fn run_wizard(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        while self.layers.is_empty() && self.over.is_empty() && !self.is_in_standby() {
            let Some(wizard) = &mut self.wizard else { break };
            let step = wizard.step;
            wizard.step += 1;
            if step >= STEPS {
                effects.extend(self.end_wizard());
                effects.extend(self.refresh());
                break;
            }
            println!("[wizard] step {} of {STEPS}", step + 1);
            let has_tuners = self.schedule.as_ref().is_some_and(|s| !s.reach().setup().list.is_empty());
            effects.extend(match step {
                0 => self.show_page(&pages::LANGUAGE),
                1 => self.show_page(&pages::REMOTE),
                2 => self.show_page(&pages::KNOWN),
                3 => self.show_page(&pages::PICTURE),
                4 => self.show_page(&pages::OSD),
                5 => self.show_page(&pages::NETWORK),
                6 if self.initial_channels().is_some() => {
                    let text = self.text("wizard.install_settings").to_owned();
                    self.ask(&text, true, Order::InitialChannels)
                }
                7 if has_tuners => self.show_tuners(),
                8 if has_tuners => self.show_scan(),
                _ => Vec::new(),
            });
        }
        effects
    }

    /// Those are for a satellite.
    fn initial_channels(&self) -> Option<&PathBuf> {
        let setup = self.schedule.as_ref()?.reach().setup();
        let has_satellite = setup.list.iter().any(|tuner| tuner.deliveries.satellite());
        self.wizard.as_ref()?.initial.as_ref().filter(|_| has_satellite)
    }

    pub(super) fn take_initial_channels(&mut self) -> Vec<Effect> {
        self.initial_channels().map(|dir| Effect::InitialChannels(dir.clone())).into_iter().collect()
    }

    /// A menu clears its place, and television may be on already below it.
    pub(super) fn draw_behind_wizard(&self, canvas: &mut Canvas) {
        let Some(wizard) = &self.wizard else { return };
        if let Known::There(image) = self.skin.pictures.get(&wizard.picture, self.size) {
            canvas.blit_under(&image, (self.size.0 - image.width()) / 2, (self.size.1 - image.height()) / 2);
        }
    }

    /// The picture behind everything while there is no video.
    pub(super) fn backdrop(&self) -> Option<&PathBuf> {
        match &self.wizard {
            Some(wizard) => Some(&wizard.picture),
            None => self.radio_picture.as_ref().filter(|_| self.has_radio_picture()),
        }
    }
}

pub(super) struct Wizard {
    step: usize,
    picture: PathBuf,
    initial: Option<PathBuf>,
}
