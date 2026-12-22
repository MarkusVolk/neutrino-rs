use super::coding::{character, nibble, triplet};
use super::{Charset, PageId, PageNumber};
use std::collections::{BTreeMap, HashMap};

/// Rows of 40 characters below the header; 24 has the coloured links.
pub(super) const ROWS: usize = 25;
pub(super) const COLUMNS: usize = 40;

/// Colours and characters for a page or a whole magazine, from the packets 28 and 29.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Extension {
    pub charset: Charset,
    pub second_charset: Charset,
    /// 0x0bgr, for the colours 16 to 31.
    pub palette: [u16; 16],
    pub screen_color: u8,
    pub row_color: u8,
    /// Black ground shows the colour of the row.
    pub no_black: bool,
    /// Which colours the plain codes stand for.
    pub remap: u8,
}

/// A page as it was received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Page {
    pub title: [u8; 24],
    /// Which of the rows 1 to 25 are there; they follow in `rows`.
    present: u32,
    /// Characters for viewers, for other pages the bytes as they were sent.
    rows: Vec<[u8; COLUMNS]>,
    /// The packets 26, by their designation.
    additions: Vec<(u8, [u8; 39])>,
    /// Global and own objects, global and own characters.
    pub linked: [Option<PageNumber>; 4],
    pub extension: Option<Box<Extension>>,
    /// Behind the coloured keys.
    pub links: [Option<PageNumber>; 4],
    pub national: u8,
    /// Only what is in a box is to be seen: subtitles and news flashes.
    pub boxed: bool,
}

impl Page {
    fn new() -> Self {
        Self {
            title: [b' '; 24],
            present: 0,
            rows: Vec::new(),
            additions: Vec::new(),
            linked: [None; 4],
            extension: None,
            links: [None; 4],
            national: 0,
            boxed: false,
        }
    }

    pub fn row(&self, row: usize) -> Option<&[u8; COLUMNS]> {
        (self.present >> row & 1 == 1).then(|| &self.rows[self.place(row)])
    }

    fn place(&self, row: usize) -> usize {
        (self.present & ((1 << row) - 1)).count_ones() as usize
    }

    fn set_row(&mut self, row: usize, bytes: [u8; COLUMNS]) {
        let place = self.place(row);
        if self.present >> row & 1 == 1 {
            self.rows[place] = bytes;
        } else {
            self.rows.insert(place, bytes);
            self.present |= 1 << row;
        }
    }

    pub fn has_additions(&self) -> bool {
        !self.additions.is_empty()
    }

    /// Object data by the number of the triplet: from row 3 on 13 in each row, then the packets 26.
    pub fn triplet(&self, number: usize) -> Option<u32> {
        let at = 3 * (number % 13);
        let bytes = match number / 13 + 3 {
            row @ ..=ROWS => &self.row(row)?[at + 1..at + 4],
            row => {
                let designation = (row - ROWS - 1) as u8;
                let (_, bytes) = self.additions.iter().find(|(known, _)| *known == designation)?;
                &bytes[at..at + 3]
            }
        };
        triplet(bytes)
    }

    fn size(&self) -> usize {
        // about what the maps around it take as well
        size_of::<Self>() + 64 + self.rows.len() * COLUMNS + self.additions.len() * 40
    }
}

/// A page that is just being received.
#[derive(Debug)]
struct Incoming {
    id: PageId,
    page: Page,
    announced: bool,
}

/// A page that came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received {
    pub id: PageId,
    /// Something in it is new.
    pub changed: bool,
    /// The sender says so himself, for those who wait for news.
    pub announced: bool,
}

/// What TOP tells about the pages.
#[derive(Debug)]
pub(super) struct Top {
    /// By the index of the page, 0 for none.
    levels: Option<Box<[u8; PageNumber::COUNT]>>,
    tables: Vec<PageNumber>,
    titles: HashMap<PageNumber, [u8; 12]>,
}

/// The pages of a teletext, with a limit for the memory: those that have not come for the longest time go first.
#[derive(Debug)]
pub struct Store {
    limit: usize,
    used: usize,
    pages: BTreeMap<PageId, (u64, Page)>,
    /// By the time of reception, which counts up.
    ages: BTreeMap<u64, PageId>,
    age: u64,
    /// The subpage that came last.
    latest: HashMap<PageNumber, u8>,
    /// By magazine.
    incoming: [Option<Incoming>; 8],
    extensions: [Option<Extension>; 8],
    pub(super) top: Top,
    clock: [u8; 8],
    header: Option<PageId>,
}

impl Store {
    /// `limit` in bytes. A large teletext with all its subpages has about 3 MB.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            used: 0,
            pages: BTreeMap::new(),
            ages: BTreeMap::new(),
            age: 0,
            latest: HashMap::new(),
            incoming: Default::default(),
            extensions: Default::default(),
            top: Top { levels: None, tables: Vec::new(), titles: HashMap::new() },
            clock: [b' '; 8],
            header: None,
        }
    }

    /// For another channel.
    pub fn clear(&mut self) {
        *self = Self::new(self.limit);
    }

    /// The data of a PES packet, EN 300 472. The answer is what came in completely with it.
    pub fn push(&mut self, data: &[u8]) -> Vec<Received> {
        let mut received = Vec::new();
        let Some((0x10..=0x1f, mut units)) = data.split_first() else { return received };
        while let [kind, length, rest @ ..] = units {
            let Some((unit, next)) = rest.split_at_checked(usize::from(*length)) else { break };
            units = next;
            if let ([2 | 3], Some((_, line))) = ([*kind], unit.split_first_chunk::<2>())
                && let Ok(line) = <[u8; 42]>::try_from(line)
            {
                self.line(line.map(u8::reverse_bits), &mut received);
            }
        }
        received
    }

    fn line(&mut self, line: [u8; 42], received: &mut Vec<Received>) {
        let [Some(low), Some(high)] = [line[0], line[1]].map(nibble) else { return };
        let (magazine, packet) = (low & 7, low >> 3 | high << 1);
        if packet == 0 {
            return self.header(magazine, &line, received);
        }
        if packet == 29 {
            if let Some(new) = extension(&line) {
                self.extensions[usize::from(magazine)] = Some(new);
            }
            return;
        }
        let Some(Incoming { id, page, .. }) = &mut self.incoming[usize::from(magazine)] else { return };
        let bytes: [u8; COLUMNS] = std::array::from_fn(|i| line[i + 2]);
        match packet {
            1..=25 => {
                let bytes = if id.page.is_decimal() { bytes.map(character) } else { bytes };
                page.set_row(packet.into(), bytes);
            }
            26 => {
                if let Some(designation) = nibble(line[2]) {
                    page.additions.retain(|(known, _)| *known != designation);
                    page.additions.push((designation, std::array::from_fn(|i| line[i + 3])));
                }
            }
            27 => match nibble(line[2]) {
                Some(0) => {
                    for (link, bytes) in page.links.iter_mut().zip(line[3..].as_chunks::<6>().0) {
                        if let Some(new) = colored_link(magazine, bytes) {
                            *link = Some(new).filter(|page| page.is_decimal());
                        }
                    }
                }
                Some(4) => {
                    for (link, bytes) in page.linked.iter_mut().zip(line[3..].as_chunks::<6>().0) {
                        if let Some(first) = triplet(&bytes[..3]) {
                            // not for a decoder of this level, or no page
                            let wanted = first & 4 != 0;
                            let number = (first >> 6 & 0xf | first >> 10 & 0xf0) as u8;
                            let page = PageNumber::in_magazine(magazine ^ (first >> 11 & 7) as u8, number);
                            *link = page.filter(|_| wanted && number != 0xff);
                        }
                    }
                }
                _ => {}
            },
            28 => {
                if let Some(new) = extension(&line) {
                    page.extension = Some(Box::new(new));
                }
            }
            _ => {}
        }
    }

    fn header(&mut self, magazine: u8, line: &[u8; 42], received: &mut Vec<Received>) {
        let control = nibble(line[9]);
        // every header ends the page before it in its own magazine, or in all if they are sent one after the other
        let serial = control.is_some_and(|bits| bits & 1 == 1);
        for other in 0..8 {
            if other == usize::from(magazine) || serial {
                if let Some(Incoming { id, page, announced }) = self.incoming[other].take() {
                    received.push(self.keep(id, page, announced));
                }
            } else if let Some(incoming) = &mut self.incoming[other]
                && incoming.page.boxed
            {
                // subtitles cannot wait until the next page of their magazine
                let (id, page) = (incoming.id, incoming.page.clone());
                let announced = std::mem::take(&mut incoming.announced);
                received.push(self.keep(id, page, announced));
            }
        }

        let [units, tens, s1, s2, s3, s4, c7] = [2, 3, 4, 5, 6, 7, 8].map(|at| nibble(line[at]));
        let (Some(units), Some(tens)) = (units, tens) else { return };
        let (Some(s1), Some(s2), Some(_), Some(s4)) = (s1, s2, s3, s4) else { return };
        let number = tens << 4 | units;
        let Some(page_number) = PageNumber::in_magazine(magazine, number).filter(|_| number != 0xff) else { return };
        let decimal = page_number.is_decimal();
        // other pages have at most 16, with bits of another meaning behind
        let id = PageId { page: page_number, sub: if decimal { (s2 & 7) << 4 | s1 } else { s1 } };

        let erase = s2 & 8 != 0;
        let mut page = self.pages.get(&id).filter(|_| !erase).map_or_else(Page::new, |(_, page)| page.clone());
        // accents of the last transmission do not fit to a text that changed
        page.additions.clear();
        page.boxed = s4 & 0xc != 0;
        if let Some(bits) = control {
            // C12 to C14, the first one has the highest value
            page.national = (bits >> 1 & 1) << 2 | (bits >> 2 & 1) << 1 | bits >> 3 & 1;
        }
        page.title = std::array::from_fn(|i| character(line[10 + i]));
        if decimal {
            self.clock = std::array::from_fn(|i| character(line[34 + i]));
        }
        let announced = c7.is_some_and(|bits| bits & 2 != 0);
        self.incoming[usize::from(magazine)] = Some(Incoming { id, page, announced });
        self.header = Some(id);
    }

    fn keep(&mut self, id: PageId, page: Page, announced: bool) -> Received {
        self.latest.insert(id.page, id.sub);
        self.age += 1;
        self.used += page.size();
        let old = self.pages.insert(id, (self.age, page));
        self.ages.insert(self.age, id);
        let page = &self.pages[&id].1;
        let mut changed = true;
        if let Some((age, old)) = &old {
            changed = old != page;
            self.used -= old.size();
            self.ages.remove(age);
        }
        self.top.learn(id, page);
        if id.page == PageNumber::TOP {
            // the tables with the names may have come before
            for table in self.top.tables.clone() {
                if let Some((_, page)) = self.latest(table).and_then(|id| self.pages.get(&id)) {
                    self.top.names(page);
                }
            }
        }
        while self.used > self.limit && self.pages.len() > 1 {
            let Some((_, oldest)) = self.ages.pop_first() else { break };
            self.used -= self.pages.remove(&oldest).map_or(0, |(_, page)| page.size());
            if self.latest.get(&oldest.page) == Some(&oldest.sub) {
                let other = self.subpages(oldest.page).next();
                match other {
                    Some(sub) => self.latest.insert(oldest.page, sub),
                    None => self.latest.remove(&oldest.page),
                };
            }
        }
        Received { id, changed, announced }
    }

    pub(super) fn page(&self, id: PageId) -> Option<&Page> {
        self.pages.get(&id).map(|(_, page)| page)
    }

    pub(super) fn extension(&self, magazine: u8) -> Option<&Extension> {
        self.extensions[usize::from(magazine & 7)].as_ref()
    }

    /// The subpage that came last.
    pub fn latest(&self, page: PageNumber) -> Option<PageId> {
        self.latest.get(&page).map(|&sub| PageId { page, sub })
    }

    pub fn subpages(&self, page: PageNumber) -> impl DoubleEndedIterator<Item = u8> + '_ {
        let id = |sub| PageId { page, sub };
        self.pages.range(id(0)..=id(0xff)).map(|(id, _)| id.sub)
    }

    /// The nearest page for viewers that is there, the page itself if there is no other.
    pub fn neighbor(&self, page: PageNumber, forward: bool) -> PageNumber {
        let step = |page: &PageNumber| Some(if forward { page.next() } else { page.previous() });
        let all = std::iter::successors(step(&page), step).take(PageNumber::COUNT);
        all.into_iter().find(|page| self.latest.contains_key(page)).unwrap_or(page)
    }

    /// Eight characters from the last header.
    pub fn clock(&self) -> [u8; 8] {
        self.clock
    }

    /// The page whose header came last, and what it says.
    pub(super) fn last_header(&self) -> Option<(PageId, &Page)> {
        let id = self.header?;
        let incoming = self.incoming.iter().flatten().find(|incoming| incoming.id == id)?;
        Some((id, &incoming.page))
    }

    /// How many pages are there, and the bytes they take.
    pub fn size(&self) -> (usize, usize) {
        (self.pages.len(), self.used)
    }

    /// The pages for viewers from the one behind `after` on, once around.
    pub(super) fn all_after(&self, after: PageId) -> impl Iterator<Item = PageId> + '_ {
        let behind = (std::ops::Bound::Excluded(after), std::ops::Bound::Unbounded);
        let ids = self.pages.range(behind).chain(self.pages.range(..=after)).map(|(id, _)| *id);
        ids.filter(|id| id.page.is_decimal())
    }
}

impl Top {
    fn learn(&mut self, id: PageId, page: &Page) {
        if id.page == PageNumber::TOP {
            self.levels(page);
        } else if self.tables.contains(&id.page) {
            self.names(page);
        }
    }

    /// The basic TOP table: a level for each page, then where the tables with the names are.
    fn levels(&mut self, page: &Page) {
        if (1..=20).any(|row| page.row(row).is_none()) {
            return;
        }
        let levels = self.levels.get_or_insert_with(|| Box::new([0; PageNumber::COUNT]));
        for (at, level) in levels.iter_mut().enumerate() {
            if let Some(new) = page.row(1 + at / COLUMNS).and_then(|row| nibble(row[at % COLUMNS])) {
                *level = new;
            }
        }
        let entries = [21, 22].into_iter().filter_map(|row| page.row(row)).flat_map(|row| row.as_chunks::<8>().0);
        let mut tables = Vec::new();
        for entry in entries {
            match nibble(entry[0]) {
                Some(0xf) => break,
                Some(0xe) => {}
                // 2 are names, 1 is about pages with subpages
                _ if nibble(entry[7]) == Some(2) => tables.extend(page_number(entry)),
                _ => {}
            }
        }
        if !tables.is_empty() {
            self.tables = tables;
        }
    }

    fn names(&mut self, page: &Page) {
        for entry in (1..=22).filter_map(|row| page.row(row)).flat_map(|row| row.as_chunks::<{ COLUMNS / 2 }>().0) {
            match nibble(entry[0]) {
                Some(0xf) => break,
                Some(0xe) => {}
                _ => {
                    if let Some(page) = page_number(entry).filter(|page| page.is_decimal()) {
                        self.titles.insert(page, std::array::from_fn(|i| character(entry[8 + i]).max(b' ')));
                    }
                }
            }
        }
    }

    /// Whether there is a table.
    pub fn is_known(&self) -> bool {
        self.levels.is_some()
    }

    pub fn level(&self, page: PageNumber) -> u8 {
        self.levels.as_ref().zip(page.index()).map_or(0, |(levels, index)| levels[index])
    }

    pub fn is_block(&self, page: PageNumber) -> bool {
        matches!(self.level(page), 2..=5)
    }

    pub fn is_group(&self, page: PageNumber) -> bool {
        matches!(self.level(page), 6 | 7)
    }

    /// Empty without one.
    pub fn title(&self, page: PageNumber, charset: Charset) -> String {
        let title = self.titles.get(&page).map_or(&[][..], |title| title);
        title.iter().map(|&code| charset.letter(code)).collect::<String>().trim().into()
    }

    /// The next block or, if wanted, group. Without TOP the next ten or hundred.
    pub fn next(&self, start: PageNumber, forward: bool, groups: bool) -> PageNumber {
        let (mut ten, mut hundred) = (None, None);
        let mut page = start;
        for _ in 0..PageNumber::COUNT {
            page = if forward { page.next() } else { page.previous() };
            if self.is_known() && self.level(page) == 0 {
                continue;
            }
            if self.is_block(page) || groups && self.is_group(page) {
                return page;
            }
            if groups && page.is_round(0xf) {
                ten = ten.or(Some(page));
            }
            if page.is_round(0xff) {
                hundred = hundred.or(Some(page));
            }
        }
        ten.or(hundred).unwrap_or(start)
    }
}

/// Three digits.
fn page_number(bytes: &[u8]) -> Option<PageNumber> {
    let [a, b, c] = [bytes[0], bytes[1], bytes[2]].map(nibble);
    PageNumber::new(u16::from(a?) << 8 | u16::from(b?) << 4 | u16::from(c?))
}

/// A link of packet 27; the magazine is sent as the difference to the own one.
fn colored_link(magazine: u8, bytes: &[u8]) -> Option<PageNumber> {
    let [units, tens, _, s2, _, s4] = [0, 1, 2, 3, 4, 5].map(|at| nibble(bytes[at]));
    PageNumber::in_magazine(magazine ^ (s2? >> 3 | s4? >> 1 & 6), tens? << 4 | units?)
}

/// The packets 28/0 and 29/0.
fn extension(line: &[u8; 42]) -> Option<Extension> {
    if nibble(line[2]) != Some(0) {
        return None;
    }
    let mut triplets = [0; 13];
    for (value, bytes) in triplets.iter_mut().zip(line[3..].as_chunks::<3>().0) {
        *value = triplet(bytes)?;
    }
    let mut at = 0;
    let mut take = |count: usize| {
        let value = (0..count).fold(0, |value, i| value | (triplets[(at + i) / 18] >> ((at + i) % 18) & 1) << i);
        at += count;
        value as u16
    };
    // the function of the page: this form is for those with text
    if take(4) != 0 {
        return None;
    }
    take(3);
    let (charset, second_charset) = (take(7) as u8, take(7) as u8);
    // side panels
    take(7);
    Some(Extension {
        charset: Charset::of_designation(charset),
        second_charset: Charset::of_designation(second_charset),
        palette: std::array::from_fn(|_| take(12)),
        screen_color: take(5) as u8,
        row_color: take(5) as u8,
        no_black: take(1) == 1,
        remap: take(3) as u8,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::coding::tests::hamming;
    use super::super::testing::*;
    use super::*;

    fn page(number: u16) -> PageNumber {
        PageNumber::new(number).unwrap()
    }

    #[test]
    fn pages_and_subpages() {
        let mut store = Store::new(1 << 20);
        let pages =
            [Sent::new(0x100, 0).text(1, b"start"), Sent::new(0x111, 1), Sent::new(0x111, 0x12), Sent::new(0x899, 0)];
        let received = send(&mut store, &pages);
        assert_eq!(
            received.iter().map(|r| r.id).collect::<Vec<_>>(),
            [id(0x100, 0), id(0x111, 1), id(0x111, 0x12), id(0x899, 0)]
        );
        assert!(received.iter().all(|received| received.changed && !received.announced));
        assert_eq!(store.subpages(page(0x111)).collect::<Vec<_>>(), [1, 0x12]);
        assert_eq!((store.latest(page(0x111)), store.latest(page(0x112))), (Some(id(0x111, 0x12)), None));
        assert_eq!(store.page(id(0x100, 0)).unwrap().row(1).unwrap()[..6], *b"start ");
        assert_eq!(
            [(0x100, true), (0x111, true), (0x100, false), (0x899, true)]
                .map(|(p, f)| store.neighbor(page(p), f).number()),
            [0x111, 0x899, 0x899, 0x100]
        );
        assert_eq!(&store.clock(), b"12:34:56");
        assert_eq!(store.size().0, 4);
        // the same again is nothing new
        assert_eq!(send(&mut store, &pages[..1]), [Received { id: id(0x100, 0), changed: false, announced: false }]);
        store.clear();
        assert_eq!((store.size(), store.neighbor(page(0x100), true)), ((0, 0), page(0x100)));
    }

    #[test]
    fn lines_add_up_until_the_page_is_erased() {
        let mut store = store(&[Sent::new(0x100, 0).text(1, b"one").text(2, b"two")]);
        let update = Sent { erase: false, announced: true, ..Sent::new(0x100, 0).text(2, b"new") };
        assert_eq!(send(&mut store, &[update]), [Received { id: id(0x100, 0), changed: true, announced: true }]);
        let row = |store: &Store, row| store.page(id(0x100, 0)).unwrap().row(row).map(|row| row[..3].to_vec());
        assert_eq!((row(&store, 1), row(&store, 2)), (Some(b"one".into()), Some(b"new".into())));
        send(&mut store, &[Sent::new(0x100, 0).text(2, b"new")]);
        assert_eq!((row(&store, 1), row(&store, 2)), (None, Some(b"new".into())));
    }

    #[test]
    fn magazines_side_by_side() {
        let mut store = Store::new(1 << 20);
        let parallel = |sent: Sent| Sent { serial: false, ..sent }.packets();
        let [one, two] = [parallel(Sent::new(0x100, 0).text(1, b"one")), parallel(Sent::new(0x200, 0).text(1, b"two"))];
        assert!(store.push(&data(&[one[0], two[0], one[1], two[1]])).is_empty());
        let next = parallel(Sent::new(0x201, 0));
        assert_eq!(store.push(&data(&next)).iter().map(|r| r.id).collect::<Vec<_>>(), [id(0x200, 0)]);
        assert!(store.latest(page(0x100)).is_none());
        // subtitles come with the next header of any magazine
        let boxed = Sent { boxed: true, ..Sent::new(0x150, 0) };
        store.push(&data(&parallel(boxed)));
        assert!(store.push(&data(&next)).iter().any(|received| received.id == id(0x150, 0)));
    }

    #[test]
    fn memory_has_a_limit() {
        let mut store = Store::new(60_000);
        let filled = |number, sub| (1..24).fold(Sent::new(number, sub), |sent, row| sent.text(row, b"text"));
        send(&mut store, &[filled(0x100, 1), filled(0x100, 2), filled(0x101, 0)]);
        for sub in 0..0x79 {
            send(&mut store, &[filled(0x200, sub)]);
            // still wanted, so it comes again
            send(&mut store, &[filled(0x101, 0)]);
        }
        let (count, bytes) = store.size();
        assert!((30..61).contains(&count) && bytes <= 60_000, "{count} {bytes}");
        assert_eq!((store.latest(page(0x100)), store.latest(page(0x101))), (None, Some(id(0x101, 0))));
        assert_eq!(store.pages.len(), store.ages.len());
        assert_eq!(bytes, store.pages.values().map(|(_, page)| page.size()).sum());
    }

    #[test]
    fn colored_links() {
        let store = store(&[Sent::new(0x350, 0).row(27, colored(3, [0x351, 0x400, 0x899, 0x1f0]))]);
        assert_eq!(
            store.page(id(0x350, 0)).unwrap().links,
            [Some(page(0x351)), Some(page(0x400)), Some(page(0x899)), None]
        );
    }

    pub(in crate::teletext) fn top() -> Vec<Sent> {
        // 100 block, 110 group, 120 block, 130 group, 111 a normal page
        let mut levels = [0; 800];
        for (index, level) in [(0, 2), (10, 6), (11, 8), (20, 4), (30, 7)] {
            levels[index] = level;
        }
        let mut table = Sent::new(0x1f0, 0);
        for (row, levels) in (1..).zip(levels.chunks(40)) {
            table = table.row(row, nibbles(levels));
        }
        table = table.row(21, nibbles(&[0xe, 0, 0, 0, 0, 0, 0, 2, 1, 15, 1, 0, 0, 0, 0, 2, 15]));
        let mut names = [hamming(14); 40];
        names[..3].copy_from_slice(&[1, 1, 0].map(hamming));
        names[8..20].copy_from_slice(&text(b"Sport\x03 [1]  ")[..12]);
        vec![Sent::new(0x1f1, 0).row(1, names), table]
    }

    #[test]
    fn top_tables() {
        let mut store = store(&[Sent::new(0x100, 0)]);
        let next = |store: &Store, from, forward, groups| store.top.next(page(from), forward, groups).number();
        // without: tens and hundreds
        assert_eq!(
            (next(&store, 0x115, true, true), next(&store, 0x115, true, false), next(&store, 0x115, false, false)),
            (0x120, 0x200, 0x100)
        );
        assert!(!store.top.is_known());
        // the names come before the table that tells where they are
        send(&mut store, &top());
        assert!(store.top.is_known() && store.top.is_block(page(0x120)) && store.top.is_group(page(0x130)));
        assert_eq!(
            (next(&store, 0x100, true, true), next(&store, 0x110, true, true), next(&store, 0x110, true, false)),
            (0x110, 0x120, 0x120)
        );
        assert_eq!(next(&store, 0x100, false, false), 0x120);
        assert_eq!(store.top.title(page(0x110), Charset::German), "Sport  Ä1Ü");
        assert_eq!(store.top.title(page(0x120), Charset::German), "");
    }

    #[test]
    fn colors_of_a_page() {
        // charset German, colour 16 is 0x123, row colour 3
        let mut bits = [false; 13 * 18];
        let mut put = |at: usize, count: usize, value: u32| (0..count).for_each(|i| bits[at + i] = value >> i & 1 == 1);
        put(7, 7, 1);
        put(28, 12, 0x123);
        put(225, 5, 3);
        put(230, 1, 1);
        put(231, 3, 5);
        let values: Vec<_> =
            bits.chunks(18).map(|bits| bits.iter().rev().fold(0, |v, bit| v << 1 | u32::from(*bit))).collect();
        let store = store(&[
            Sent::new(0x100, 0).row(28, triplets(0, &values)),
            Sent::new(0x101, 0).row(29, triplets(0, &values)),
        ]);
        let extension = store.page(id(0x100, 0)).unwrap().extension.as_deref().unwrap();
        assert_eq!((extension.charset, extension.palette[0], extension.palette[1]), (Charset::German, 0x123, 0));
        assert_eq!((extension.screen_color, extension.row_color, extension.no_black, extension.remap), (0, 3, true, 5));
        assert_eq!(store.extension(1), Some(extension));
        assert_eq!((store.extension(8), store.page(id(0x101, 0)).unwrap().extension.is_none()), (None, true));
    }

    #[test]
    fn broken_data() {
        let good = data(
            &Sent::new(0x100, 0).text(1, b"text").row(26, triplets(0, &[])).row(27, colored(1, [0x100; 4])).packets(),
        );
        let mut store = Store::new(1 << 16);
        for end in 0..good.len() {
            store.push(&good[..end]);
        }
        let mut seed = 1u32;
        for _ in 0..20_000 {
            let mut bad = good.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                bad[(seed >> 16) as usize % good.len()] ^= 1 << (seed >> 8 & 7);
            }
            store.push(&bad);
        }
        assert!(store.size().1 <= 1 << 16);
        assert!(
            [&[][..], &[0x10], &[0x10, 2], &[0x20, 2, 0], &[0x10, 2, 1, 0], &[0x10, 2, 0]]
                .iter()
                .all(|data| store.push(data).is_empty())
        );
    }
}
