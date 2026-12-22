use std::fmt;

/// The number of a page as it is read: the first digit is the magazine, 1 to 8. Viewers see those with decimal digits,
/// 100 to 899; the others carry data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageNumber(u16);

impl PageNumber {
    pub const FIRST: Self = Self(0x100);
    pub const LAST: Self = Self(0x899);
    /// How many there are for viewers.
    pub const COUNT: usize = 800;
    /// The basic TOP table.
    pub(super) const TOP: Self = Self(0x1f0);

    /// 0x100 to 0x8ff.
    pub fn new(number: u16) -> Option<Self> {
        (0x100..0x900).contains(&number).then_some(Self(number))
    }

    /// Magazine 8 is sent as 0.
    pub fn in_magazine(magazine: u8, page: u8) -> Option<Self> {
        Self::new(u16::from(if magazine == 0 { 8 } else { magazine }) << 8 | u16::from(page))
    }

    pub fn from_digits(digits: [u8; 3]) -> Option<Self> {
        let [a, b, c] = digits.map(u16::from);
        Self::new(a << 8 | b << 4 | c).filter(|page| a < 16 && b < 10 && c < 10 && page.is_decimal())
    }

    pub fn number(self) -> u16 {
        self.0
    }

    pub fn magazine(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub fn is_decimal(self) -> bool {
        self.0 & 0xf < 0xa && self.0 & 0xf0 < 0xa0
    }

    /// The next one for viewers; 100 follows after 899.
    pub fn next(self) -> Self {
        self.step(1)
    }

    pub fn previous(self) -> Self {
        self.step(-1)
    }

    fn step(self, by: i16) -> Self {
        let mut page = self;
        loop {
            page.0 = page.0.wrapping_add_signed(by);
            if page.0 > Self::LAST.0 {
                page = Self::FIRST;
            } else if page.0 < Self::FIRST.0 {
                page = Self::LAST;
            }
            if page.is_decimal() {
                return page;
            }
        }
    }

    /// 0 for 100 up to 799 for 899.
    pub(super) fn index(self) -> Option<usize> {
        let digit = |shift: u32| usize::from(self.0 >> shift & 0xf);
        self.is_decimal().then(|| (digit(8) - 1) * 100 + digit(4) * 10 + digit(0))
    }

    /// The first page of a magazine or of ten.
    pub(super) fn is_round(self, mask: u16) -> bool {
        self.0 & mask == 0
    }
}

impl fmt::Display for PageNumber {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:03X}", self.0)
    }
}

/// One of the pages that take turns under a number; 0 if there is only one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageId {
    pub page: PageNumber,
    pub sub: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order() {
        let page = |number| PageNumber::new(number).unwrap();
        for (a, b) in [(0x100, 0x101), (0x109, 0x110), (0x199, 0x200), (0x899, 0x100)] {
            assert_eq!((page(a).next(), page(b).previous()), (page(b), page(a)));
        }
        // from a page of data to the nearest one for viewers
        assert_eq!(
            (page(0x1f0).next(), page(0x1f0).previous(), page(0x8ff).next()),
            (page(0x200), page(0x199), page(0x100))
        );
        let all = std::iter::successors(Some(page(0x100)), |page| Some(page.next()));
        assert!(all.take(PageNumber::COUNT).enumerate().all(|(index, page)| page.index() == Some(index)));
        assert_eq!((page(0x1f0).index(), page(0x899).index()), (None, Some(799)));
        assert_eq!(PageNumber::in_magazine(0, 0x12), Some(page(0x812)));
        assert_eq!([[1, 0, 0], [8, 9, 9]].map(|d| PageNumber::from_digits(d).unwrap().number()), [0x100, 0x899]);
        assert_eq!([[0, 0, 0], [9, 0, 0], [1, 10, 0], [200, 0, 0]].map(PageNumber::from_digits), [None; 4]);
        assert_eq!((PageNumber::new(0x900), page(0x1af).to_string()), (None, "1AF".into()));
    }
}
