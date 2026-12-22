//! Parts of a video nobody wants to see, as the plugin that found it says.

use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Skips {
    parts: Vec<(Duration, Duration)>,
    last: Option<Duration>,
}

impl Skips {
    pub fn new(parts: Vec<(Duration, Duration)>) -> Self {
        Self { parts, last: None }
    }

    /// Somebody has gone there. Who goes to the middle of a part wants to see it.
    pub fn jumped(&mut self, to: Duration) {
        self.parts.retain(|(from, end)| to <= *from || to >= *end);
        self.last = Some(to);
    }

    /// Where to go on, if a part begins here.
    pub fn at(&mut self, at: Duration) -> Option<Duration> {
        let last = self.last;
        let begins = |from: Duration| last.is_none_or(|last| last < from);
        let end = self.parts.iter().find(|(from, end)| begins(*from) && (*from..*end).contains(&at)).map(|part| part.1);
        self.last = Some(end.unwrap_or(at));
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_begins() {
        let s = Duration::from_secs;
        let mut skips = Skips::new(vec![(s(0), s(10)), (s(60), s(90))]);
        assert_eq!(skips.at(s(0)), Some(s(10)));
        // the player may still tell of the old place
        assert_eq!(skips.at(s(1)), None);
        assert_eq!(skips.at(s(59)), None);
        assert_eq!(skips.at(s(61)), Some(s(90)));
        skips.jumped(s(30));
        assert_eq!(skips.at(s(60)), Some(s(90)));
        skips.jumped(s(70));
        assert_eq!((skips.at(s(30)), skips.at(s(70))), (None, None));
    }
}
