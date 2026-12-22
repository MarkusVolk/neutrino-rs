//! Which entry of a list is selected, and what of the list is on the screen.

use crate::Action;
use std::ops::Range;

pub(crate) struct Cursor {
    len: usize,
    /// Entries shown at a time.
    page: usize,
    selected: usize,
    all_stale: bool,
    stale: Vec<usize>,
}

impl Cursor {
    pub fn new(page: usize) -> Self {
        Self { len: 0, page: page.max(1), selected: 0, all_stale: true, stale: Vec::new() }
    }

    /// The entries are others now; the selection stays where it can.
    pub fn set_len(&mut self, len: usize) {
        self.len = len;
        self.selected = self.selected.min(len.saturating_sub(1));
        self.all_stale = true;
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn page_size(&self) -> usize {
        self.page
    }

    pub fn first(&self) -> usize {
        self.selected / self.page * self.page
    }

    /// The entries on the screen.
    pub fn shown(&self) -> Range<usize> {
        let first = self.first();
        first..self.len.min(first + self.page)
    }

    /// How many pages there are, and which one is shown.
    pub fn pages(&self) -> (usize, usize) {
        (self.len.div_ceil(self.page), self.selected / self.page)
    }

    pub fn select(&mut self, index: usize) {
        let index = index.min(self.len.saturating_sub(1));
        if index == self.selected {
            return;
        }
        if index / self.page == self.selected / self.page {
            self.stale.extend([self.selected, index]);
        } else {
            self.all_stale = true;
        }
        self.selected = index;
    }

    /// Up and down go around the ends, a page further stops there.
    pub fn follow(&mut self, action: &Action) -> bool {
        let last = self.len.saturating_sub(1);
        let to = match action {
            Action::Up => self.selected.checked_sub(1).unwrap_or(last),
            Action::Down if self.selected == last => 0,
            Action::Down => self.selected + 1,
            // many remotes have one rocker for both
            Action::PageUp | Action::ChannelUp => self.selected.saturating_sub(self.page),
            Action::PageDown | Action::ChannelDown => self.selected + self.page,
            _ => return false,
        };
        self.select(to);
        true
    }

    /// This entry has to be drawn again.
    pub fn touch(&mut self, index: usize) {
        self.stale.push(index);
    }

    pub fn touch_all(&mut self) {
        self.all_stale = true;
    }

    /// Whether to draw the whole page; else the entries to draw.
    pub fn take_stale(&mut self) -> (bool, Vec<usize>) {
        let mut rows = std::mem::take(&mut self.stale);
        // several moves between two drawings name an entry more than once
        rows.sort_unstable();
        rows.dedup();
        let shown = self.shown();
        rows.retain(|i| shown.contains(i));
        (std::mem::take(&mut self.all_stale), rows)
    }
}
