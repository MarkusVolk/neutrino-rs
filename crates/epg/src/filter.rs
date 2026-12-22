//! Which channels take part: `epgfilter.xml` for the guide, `dvbtimefilter.xml` for the clock.

use crate::eit::{PRESENT, PRESENT_OTHER};
use crate::xml::{self, Element, Item};
use nn_dvb::ChannelId;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

/// Network, stream and service; 0 stands for any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pattern([u16; 3]);

impl Pattern {
    fn read(element: &Element) -> Self {
        Self(["onid", "tsid", "serviceID"].map(|name| element.hex(name) as u16))
    }

    fn matches(self, channel: ChannelId) -> bool {
        let ids = [channel.network_id(), channel.stream_id(), channel.service_id()];
        self.0.iter().zip(ids).all(|(&want, id)| want == 0 || want == id)
    }
}

/// Calls back for the root (true) and its children; None without a readable file.
fn read(path: &Path, mut each: impl FnMut(bool, &Element)) -> Option<()> {
    let result = File::open(path).and_then(|file| {
        xml::read(file, |item| {
            if let Item::Open(element) = item
                && element.depth <= 2
            {
                each(element.depth == 1, &element);
            }
            true
        })
    });
    match result {
        Ok(()) => Some(()),
        Err(e) => {
            if e.kind() != ErrorKind::NotFound {
                eprintln!("{}: {e}", path.display());
            }
            None
        }
    }
}

/// Whose programmes are kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    listed: Vec<Pattern>,
    /// Only the listed channels are kept, instead of all others.
    only_listed: bool,
    /// Current and next programme are kept for all.
    except_present: bool,
    /// The guide of these is not even read.
    ignored: Vec<Pattern>,
}

impl Filter {
    /// A file that is missing or broken filters nothing.
    pub fn load(path: &Path) -> Self {
        let mut filter = Self::default();
        let loaded = read(path, |root, element| {
            if root {
                filter.only_listed = element.decimal("is_whitelist") == 1;
                filter.except_present = element.decimal("except_current_next") == 1;
            } else if element.decimal("blacklist") == 1 {
                filter.ignored.push(Pattern::read(element));
            } else {
                filter.listed.push(Pattern::read(element));
            }
        });
        if loaded.is_some() { filter } else { Self::default() }
    }

    /// Keeps the guide of the favourites only, besides current and next. A file of the user that lists channels
    /// goes before that, so the call belongs to what `load` gave.
    pub fn with_favourites(mut self, channels: impl IntoIterator<Item = ChannelId>) -> Self {
        if self.listed.is_empty() {
            let pattern = |id: ChannelId| Pattern([id.network_id(), id.stream_id(), id.service_id()]);
            self.listed = channels.into_iter().map(pattern).collect();
            self.listed.sort_by_key(|pattern| pattern.0);
            self.listed.dedup();
            self.only_listed = !self.listed.is_empty();
            self.except_present |= self.only_listed;
        }
        self
    }

    pub fn ignores(&self, channel: ChannelId) -> bool {
        self.ignored.iter().any(|pattern| pattern.matches(channel))
    }

    pub(crate) fn keeps(&self, channel: ChannelId, table: u8) -> bool {
        // 0xff is a saved programme of an unknown table
        let always = table == 0xff || self.except_present && matches!(table, PRESENT | PRESENT_OTHER);
        always || self.listed.iter().any(|pattern| pattern.matches(channel)) == self.only_listed
    }
}

/// Whose clock is not trusted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeFilter(Option<Vec<Pattern>>);

impl TimeFilter {
    pub fn load(path: &Path) -> Self {
        let mut listed = Vec::new();
        let loaded = read(path, |root, element| {
            if !root {
                listed.push(Pattern::read(element));
            }
        });
        Self(loaded.map(|()| listed))
    }

    /// With a list the clock waits until the channel is known.
    pub fn trusts(&self, channel: Option<ChannelId>) -> bool {
        match (&self.0, channel) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(listed), Some(channel)) => !listed.iter().any(|pattern| pattern.matches(channel)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = "../../tests/data/files/epg";
    const ONE: ChannelId = ChannelId(0xb458_03f0_0001_283d);
    const OTHER: ChannelId = ChannelId(0x03f0_0001_283e);

    #[test]
    fn guide_filter() {
        let filter = Filter::load(&Path::new(DATA).join("epgfilter.xml"));
        assert!(filter.keeps(ONE, 0x50) && !filter.keeps(OTHER, 0x50));
        assert!(filter.keeps(OTHER, 0x4e) && filter.keeps(OTHER, 0x4f) && filter.keeps(OTHER, 0xff));
        assert!(!filter.keeps(OTHER, 0xce));
        assert!(filter.ignores(ChannelId(0x0004_0085_0001)) && !filter.ignores(ONE));
        // the file of the user goes before the favourites
        assert_eq!(filter.clone().with_favourites([OTHER]), filter);
        let none = Filter::load(Path::new("none.xml"));
        assert_eq!(none, Filter::default());
        assert!(none.keeps(ONE, 0x50) && !none.ignores(ONE));
    }

    #[test]
    fn listed_channels_are_left_out_without_a_whitelist() {
        let dir = crate::saved::tests::dir("filter");
        let path = dir.join("epgfilter.xml");
        std::fs::write(&path, "<filter><a onid='1' serviceID='283d'/></filter>").unwrap();
        let filter = Filter::load(&path);
        assert!(!filter.keeps(ONE, 0x50) && !filter.keeps(ONE, 0x4e) && filter.keeps(OTHER, 0x50));
        std::fs::write(&path, "<filter is_whitelist='1'><a onid='1'/>").unwrap();
        assert_eq!(Filter::load(&path), Filter::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn favourites() {
        let filter = Filter::default().with_favourites([ONE, ONE]);
        assert!(filter.keeps(ONE, 0x60) && !filter.keeps(OTHER, 0x60) && filter.keeps(OTHER, 0x4f));
        assert_eq!(filter.listed.len(), 1);
        // no favourites yet: nothing is thrown away
        assert_eq!(Filter::default().with_favourites([]), Filter::default());
    }

    #[test]
    fn clock_filter() {
        let filter = TimeFilter::load(&Path::new(DATA).join("dvbtimefilter.xml"));
        assert!(!filter.trusts(None) && !filter.trusts(Some(ONE)) && !filter.trusts(Some(OTHER)));
        assert!(filter.trusts(Some(ChannelId(0x0400_0001_283d))));
        assert!(TimeFilter::load(Path::new("none.xml")).trusts(None));
    }
}
