//! Writes teletext as a sender does.

use super::coding::tests::{hamming, parity, protect};
use super::{PageId, PageNumber, Received, Store};

pub(super) fn id(page: u16, sub: u8) -> PageId {
    PageId { page: PageNumber::new(page).unwrap(), sub }
}

/// Text of 40 bytes with parity.
pub(super) fn text(text: &[u8]) -> [u8; 40] {
    std::array::from_fn(|i| parity(*text.get(i).unwrap_or(&b' ')))
}

pub(super) fn triplets(designation: u8, values: &[u32]) -> [u8; 40] {
    let mut bytes = [0; 40];
    bytes[0] = hamming(designation);
    for (at, bytes) in bytes[1..].as_chunks_mut::<3>().0.iter_mut().enumerate() {
        // the end mark
        bytes.copy_from_slice(&protect(values.get(at).copied().unwrap_or(0x3f | 0x1f << 6 | 0x7f << 11)));
    }
    bytes
}

pub(super) fn nibbles(values: &[u8]) -> [u8; 40] {
    std::array::from_fn(|i| hamming(*values.get(i).unwrap_or(&0)))
}

/// The links of packet 27/0 from a page of `magazine`.
pub(super) fn colored(magazine: u8, pages: [u16; 4]) -> [u8; 40] {
    let mut values = vec![0];
    for page in pages {
        let magazine = (page >> 8) as u8 & 7 ^ magazine & 7;
        values.extend([page as u8 & 15, page as u8 >> 4, 15, 7 | (magazine & 1) << 3, 15, 3 | (magazine & 6) << 1]);
    }
    nibbles(&values)
}

pub(super) struct Sent {
    pub id: PageId,
    pub title: Vec<u8>,
    pub erase: bool,
    pub boxed: bool,
    pub announced: bool,
    pub serial: bool,
    pub national: u8,
    pub rows: Vec<(u8, [u8; 40])>,
}

impl Sent {
    pub fn new(page: u16, sub: u8) -> Self {
        let (title, rows) = (Vec::new(), Vec::new());
        Self { id: id(page, sub), title, erase: true, boxed: false, announced: false, serial: true, national: 1, rows }
    }

    pub fn row(mut self, row: u8, bytes: [u8; 40]) -> Self {
        self.rows.push((row, bytes));
        self
    }

    pub fn text(self, row: u8, bytes: &[u8]) -> Self {
        self.row(row, text(bytes))
    }

    pub fn packets(&self) -> Vec<[u8; 42]> {
        let (page, sub) = (self.id.page, self.id.sub);
        let number = page.number() as u8;
        let mut header = [parity(b' '); 40];
        let national = (self.national & 1) << 3 | (self.national & 2) << 1 | (self.national & 4) >> 1;
        let control = [
            number & 15,
            number >> 4,
            sub & 15,
            sub >> 4 & 7 | u8::from(self.erase) << 3,
            0,
            if self.boxed { 8 } else { 0 },
            u8::from(self.announced) << 1,
            national | u8::from(self.serial),
        ];
        header[..8].copy_from_slice(&control.map(hamming));
        header[8..32].iter_mut().zip(&self.title).for_each(|(to, byte)| *to = parity(*byte));
        header[32..].copy_from_slice(&b"12:34:56".map(parity));
        let rows = std::iter::once((0, header)).chain(self.rows.iter().copied());
        rows.map(|(row, bytes)| packet(page.magazine(), row, bytes)).collect()
    }
}

pub(super) fn packet(magazine: u8, row: u8, bytes: [u8; 40]) -> [u8; 42] {
    let mut packet = [0; 42];
    packet[0] = hamming(magazine & 7 | (row & 1) << 3);
    packet[1] = hamming(row >> 1);
    packet[2..].copy_from_slice(&bytes);
    packet
}

/// The data of a PES packet.
pub(super) fn data(packets: &[[u8; 42]]) -> Vec<u8> {
    let units = packets
        .iter()
        .flat_map(|packet| [2, 0x2c, 0xe7, 0xe4].into_iter().chain(packet.map(u8::reverse_bits)).collect::<Vec<_>>());
    std::iter::once(0x10).chain(units).collect()
}

/// The pages, then a header that ends the last one.
pub(super) fn send(store: &mut Store, pages: &[Sent]) -> Vec<Received> {
    let mut packets: Vec<_> = pages.iter().flat_map(Sent::packets).collect();
    packets.push(packet(1, 0, [0x73; 40].map(|_| hamming(15))));
    store.push(&data(&packets))
}

pub(super) fn store(pages: &[Sent]) -> Store {
    let mut store = Store::new(1 << 20);
    send(&mut store, pages);
    store
}
