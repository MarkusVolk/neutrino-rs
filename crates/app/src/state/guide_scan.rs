//! When the guide of other transponders may be read, and which.

use super::State;
use nn_config::table;
use nn_dvb::ChannelId;
use nn_dvb::lists::Bouquet;
use std::time::Duration;

// the values of epg_scan
const OPEN: i64 = 1;
pub(super) const MARKED: i64 = 3;
// the bits of epg_scan_mode
const LIVE: i64 = 1;
const STANDBY: i64 = 2;

impl State {
    /// With so many tuners switched on.
    pub fn may_scan_guide(&self, tuners: usize) -> bool {
        let standby = self.is_in_standby();
        let mode = self.settings.get(table::EPG_SCAN_MODE);
        let is_wanted = mode & if standby { STANDBY } else { LIVE } != 0;
        let is_free = standby || tuners > 1 || self.current().is_some_and(|id| self.is_web(id));
        let is_busy =
            self.is_recording() || self.is_streaming || self.scanning.is_some() || self.is_away() || self.is_writing();
        // before that no guide can be read
        is_wanted && is_free && !is_busy && self.moment.right && self.wizard.is_none()
    }

    /// The channels whose guide is wanted.
    pub fn scanned_channels(&self) -> Vec<ChannelId> {
        let all = || self.lists.tv.iter().chain(&self.lists.radio);
        let of = |wanted: &dyn Fn(&Bouquet) -> bool| {
            all().filter(|bouquet| wanted(bouquet)).flat_map(|bouquet| bouquet.channels.iter().copied()).collect()
        };
        match self.settings.get(table::EPG_SCAN) {
            OPEN => self.shelf.channels().iter().filter_map(|at| self.channels.get(*at).copied()).collect(),
            MARKED => of(&|bouquet| bouquet.scanned),
            _ => of(&Bouquet::is_favourites),
        }
    }

    pub fn scan_guide_again(&self) -> Duration {
        Duration::from_secs(self.settings.get(table::EPG_SCAN_RESCAN).max(1) as u64 * 3600)
    }

    /// The box is not switched off by itself meanwhile.
    pub fn set_guide_scan(&mut self, on: bool) {
        self.reads_guide = on;
    }
}
