//! PES packets of private streams and of sound, from transport packets or from a demux that already took those apart.

use std::time::Duration;

const TS_PACKET: usize = 188;
/// The length field has 16 bits and counts from behind itself.
const MAX: usize = 6 + 0xffff;
/// private_stream_1 carries both teletext and DVB subtitles.
const START: [u8; 4] = [0, 0, 1, 0xbd];

/// A point on the 90 kHz clock of a programme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pts(u64);

impl Pts {
    /// Only the 33 bits that a PES packet has count.
    pub fn new(ticks: u64) -> Self {
        Self(ticks & 0x1_ffff_ffff)
    }

    pub fn ticks(self) -> u64 {
        self.0
    }

    /// Ticks from `earlier` to this, negative if this is the earlier one. The clock runs over now and then, and some
    /// drivers give only its lower 32 bits, so just those are compared: right for up to six hours.
    pub fn since(self, earlier: Self) -> i64 {
        i64::from((self.0 as u32).wrapping_sub(earlier.0 as u32) as i32)
    }

    pub fn plus(self, time: Duration) -> Self {
        Self::new(self.0 + (time.as_micros() * 9 / 100) as u64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pes<'a> {
    pub pts: Option<Pts>,
    pub data: &'a [u8],
}

impl<'a> Pes<'a> {
    /// None for another kind of stream and for a broken header.
    pub fn parse(packet: &'a [u8]) -> Option<Self> {
        let (start, rest) = packet.split_first_chunk::<4>()?;
        let [_, _, marks, flags, header, body @ ..] = rest else { return None };
        let is_known = *start == START || matches!(start, [0, 0, 1, 0xc0..=0xdf]);
        if !is_known || marks & 0xc0 != 0x80 {
            return None;
        }
        let (header, data) = body.split_at_checked(usize::from(*header))?;
        let pts = match header {
            [a, b, c, d, e, ..] if flags & 0x80 != 0 => {
                let [a, b, c, d, e] = [a, b, c, d, e].map(|&byte| u64::from(byte));
                Some(Pts::new((a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1))
            }
            _ => None,
        };
        Some(Self { pts, data })
    }
}

/// Puts the packets of one PID together. A damaged one is left out as a whole.
#[derive(Debug)]
pub struct Assembler {
    pid: u16,
    counter: Option<u8>,
    /// Whether the beginning of the packet in the buffer is there.
    open: bool,
    buffer: Vec<u8>,
}

impl Assembler {
    pub fn new(pid: u16) -> Self {
        Self { pid, counter: None, open: false, buffer: Vec::new() }
    }

    /// After a zap or a jump.
    pub fn reset(&mut self) {
        *self = Self::new(self.pid);
    }

    /// Whole transport packets; those of other PIDs are passed over.
    pub fn push_ts(&mut self, packets: &[u8], mut done: impl FnMut(Pes)) {
        for packet in packets.as_chunks::<TS_PACKET>().0 {
            let pid = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
            if packet[0] != 0x47 || packet[1] & 0x80 != 0 || pid != self.pid || packet[3] & 0xc0 != 0 {
                continue;
            }
            let payload = match packet[3] >> 4 & 3 {
                1 => &packet[4..],
                3 => packet.get(5 + usize::from(packet[4])..).unwrap_or_default(),
                _ => continue,
            };
            let counter = packet[3] & 0xf;
            match self.counter.replace(counter) {
                // sent twice
                Some(last) if last == counter => continue,
                Some(last) if (last + 1) & 0xf != counter => self.open = false,
                _ => {}
            }
            if packet[1] & 0x40 != 0 {
                // only the next one shows the end of a packet without a length
                if self.open && self.buffer.get(4..6) == Some(&[0, 0]) {
                    Pes::parse(&self.buffer).map(&mut done);
                }
                self.buffer.clear();
                self.open = true;
            }
            if !self.open {
                continue;
            }
            self.buffer.extend_from_slice(payload);
            match length(&self.buffer) {
                Some(6) | None => self.open = self.buffer.len() <= MAX,
                Some(length) if self.buffer.len() >= length => {
                    Pes::parse(&self.buffer[..length]).map(&mut done);
                    self.open = false;
                }
                Some(_) => {}
            }
        }
    }

    /// The same from a demux that gives the PES packets of the PID, in pieces of any size.
    pub fn push_pes(&mut self, bytes: &[u8], mut done: impl FnMut(Pes)) {
        self.buffer.extend_from_slice(bytes);
        let mut at = 0;
        loop {
            let rest = &self.buffer[at..];
            let Some(skip) = rest.windows(START.len()).position(|window| window == START) else {
                // the rest may be the beginning of a start code
                at = self.buffer.len() - rest.len().min(START.len() - 1);
                break;
            };
            at += skip;
            let rest = &rest[skip..];
            match length(rest) {
                Some(length) if rest.len() >= length => {
                    Pes::parse(&rest[..length]).map(&mut done);
                    at += length;
                }
                _ => break,
            }
        }
        self.buffer.drain(..at);
    }
}

/// Of the whole packet; 6 if it does not say.
fn length(packet: &[u8]) -> Option<usize> {
    packet.get(4..6).map(|bytes| 6 + usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn pes(pts: Option<u64>, data: &[u8]) -> Vec<u8> {
        let mut packet = START.to_vec();
        let header: Vec<u8> = pts.map_or(vec![], |t| {
            let byte = |shift: u32| (t >> shift) as u8;
            vec![0x21 | (byte(30) & 7) << 1, byte(22), byte(14) | 1, byte(7), byte(0) << 1 | 1]
        });
        packet.extend(((3 + header.len() + data.len()) as u16).to_be_bytes());
        packet.extend([0x80, if pts.is_some() { 0x80 } else { 0 }, header.len() as u8]);
        packet.extend(header);
        packet.extend(data);
        packet
    }

    pub(crate) fn ts(pid: u16, counter: &mut u8, pes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, part) in pes.chunks(184).enumerate() {
            let start = if i == 0 { 0x40 } else { 0 };
            out.extend([0x47, start | (pid >> 8) as u8, pid as u8]);
            if part.len() == 184 {
                out.push(0x10 | *counter);
            } else {
                let stuffing = 183 - part.len();
                out.extend([0x30 | *counter, stuffing as u8]);
                out.extend(std::iter::repeat_n(0xff, stuffing));
            }
            out.extend(part);
            *counter = (*counter + 1) & 0xf;
        }
        out
    }

    fn collect(assembler: &mut Assembler, bytes: &[u8]) -> Vec<(Option<u64>, Vec<u8>)> {
        let mut got = Vec::new();
        assembler.push_ts(bytes, |pes| got.push((pes.pts.map(Pts::ticks), pes.data.to_vec())));
        got
    }

    #[test]
    fn clock() {
        let max = 0x1_ffff_ffff;
        assert_eq!(Pts::new(max + 11).ticks(), 10);
        assert_eq!((Pts::new(10).since(Pts::new(max)), Pts::new(max).since(Pts::new(10))), (11, -11));
        // a clock with only the lower 32 bits
        assert_eq!(Pts::new(0x1_0000_0100).since(Pts::new(0x80)), 0x80);
        assert_eq!(Pts::new(max).plus(Duration::from_millis(1)).ticks(), 89);
    }

    #[test]
    fn from_transport_packets() {
        let long: Vec<u8> = (0..1000).map(|i| i as u8).collect();
        let (mut counter, mut assembler) = (14, Assembler::new(0x123));
        let first = ts(0x123, &mut counter, &pes(Some(0x1_2345_6789), &long));
        let second = ts(0x123, &mut counter, &pes(None, b"short"));
        let mut other = 0;
        let all = [&first[..], &ts(0x124, &mut other, &pes(None, b"other")), &second].concat();
        let want = vec![(Some(0x1_2345_6789), long.clone()), (None, b"short".to_vec())];
        assert_eq!(collect(&mut assembler, &all), want);
        // a repeated packet does no harm
        assembler.reset();
        assert_eq!(collect(&mut assembler, &[&first[..188], &first[..], &second].concat()), want);
        // one that is missing costs only its own PES packet, and so does an encrypted one
        assembler.reset();
        assert_eq!(collect(&mut assembler, &[&first[..188], &first[376..], &second].concat()), want[1..]);
        let mut secret = first.clone();
        secret[188 + 3] |= 0x80;
        assembler.reset();
        assert_eq!(collect(&mut assembler, &[&secret[..], &second].concat()), want[1..]);
    }

    #[test]
    fn without_a_length() {
        let (mut counter, mut assembler) = (0, Assembler::new(1));
        let mut packet = pes(None, b"text");
        packet[4..6].fill(0);
        let first = ts(1, &mut counter, &packet);
        assert_eq!(collect(&mut assembler, &first), vec![]);
        assert_eq!(collect(&mut assembler, &ts(1, &mut counter, &packet)), vec![(None, b"text".to_vec())]);
        // it does not grow for ever
        for _ in 0..1000 {
            let body = ts(1, &mut counter, &[7; 184]);
            assembler.push_ts(&[&[body[0], body[1] & 0x1f], &body[2..]].concat(), |_| {});
        }
        assert!(assembler.buffer.len() <= MAX + 184);
    }

    #[test]
    fn from_a_pes_demux() {
        let stream = [&b"rubbish\0\0"[..], &pes(Some(5), b"one"), b"\0", &pes(None, b"two")].concat();
        for size in [1, 3, 10, 100] {
            let (mut assembler, mut got) = (Assembler::new(0), Vec::new());
            for part in stream.chunks(size) {
                assembler.push_pes(part, |pes| got.push((pes.pts.map(Pts::ticks), pes.data.to_vec())));
            }
            assert_eq!(got, vec![(Some(5), b"one".to_vec()), (None, b"two".to_vec())]);
            assert!(assembler.buffer.is_empty());
        }
    }

    #[test]
    fn broken_headers() {
        assert_eq!(Pes::parse(&[0, 0, 1, 0xe0, 0, 3, 0x80, 0, 0]), None);
        assert_eq!(Pes::parse(&[0, 0, 1, 0xbd, 0, 3, 0x80, 0x80, 5]), None);
        assert_eq!(Pes::parse(&[0, 0, 1, 0xbd]), None);
        // a time that was announced but is not there
        assert_eq!(Pes::parse(&[0, 0, 1, 0xbd, 0, 3, 0x80, 0x80, 0]), Some(Pes { pts: None, data: &[] }));
    }
}
