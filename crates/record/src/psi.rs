//! The tables at the start of a recording. The channel's own ones are not recorded, they name streams that are not there.

use nn_dvb::psi::{Stream, crc32};
use nn_dvb::ts::PACKET;

/// Room for the longest PMT, so that it can be written again when a stream is added.
const PMT_PACKETS: usize = 6;
const MAX_SECTION: usize = 1021;

/// The numbers the old program uses.
const PROGRAM: u16 = 0x3e8;
const TRANSPORT_STREAM: u16 = 0xbb;
const PMT_PID: u16 = 0xcc;

/// PAT and PMT for these streams. The old program reads the first two packets only, when it cuts a recording, so of the
/// descriptors there is what tells the codec and the language, which fits in one.
pub fn tables(streams: &[Stream], clock: u16) -> Vec<u8> {
    let pmt_pid = (PMT_PID..).find(|pid| *pid != clock && streams.iter().all(|s| s.pid != *pid)).unwrap_or(PMT_PID);
    let [high, low] = (pmt_pid | 0xe000).to_be_bytes();
    let [a, b] = PROGRAM.to_be_bytes();
    // service 0 leads to the network table
    let mut data = packets(0, &section(0, TRANSPORT_STREAM, &[0, 0, 0xe0, 0x10, a, b, high, low]));

    let mut body = Vec::from((clock | 0xe000).to_be_bytes());
    body.extend([0xf0, 0]);
    for Stream { kind, pid, info } in streams {
        let info = useful(info);
        // 9 bytes before and 4 after the body count as well
        if body.len() + 5 + info.len() + 13 <= MAX_SECTION {
            body.push(*kind);
            body.extend((pid | 0xe000).to_be_bytes());
            body.extend((info.len() as u16 | 0xf000).to_be_bytes());
            body.extend(info);
        }
    }
    data.extend(packets(pmt_pid, &section(2, PROGRAM, &body)));
    while data.len() < (1 + PMT_PACKETS) * PACKET {
        data.extend([0x47, 0x1f, 0xff, 0x10]);
        data.resize(data.len() + PACKET - 4, 0xff);
    }
    data
}

fn section(table: u8, extension: u16, body: &[u8]) -> Vec<u8> {
    let mut data = vec![table];
    data.extend(((body.len() as u16 + 9) | 0xb000).to_be_bytes());
    data.extend(extension.to_be_bytes());
    data.extend([0xc1, 0, 0]);
    data.extend(body);
    data.extend(crc32(&data).to_be_bytes());
    data
}

fn packets(pid: u16, section: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    // the pointer to the start of the section is 0
    let payload = [&[0], section].concat();
    for (i, part) in payload.chunks(PACKET - 4).enumerate() {
        let start = if i == 0 { 0x4000 } else { 0 };
        data.push(0x47);
        data.extend((pid | start).to_be_bytes());
        data.push(0x10 | i as u8 & 0xf);
        data.extend(part);
        data.resize(data.len().next_multiple_of(PACKET), 0xff);
    }
    data
}

fn useful(info: &[u8]) -> Vec<u8> {
    const REGISTRATION: u8 = 0x05;
    const LANGUAGE: u8 = 0x0a;
    const TELETEXT: u8 = 0x56;
    const SUBTITLING: u8 = 0x59;
    const AC3: u8 = 0x6a;
    const EAC3: u8 = 0x7a;
    const DTS: u8 = 0x7b;
    const AAC: u8 = 0x7c;
    const EXTENSION: u8 = 0x7f;
    let stream = Stream { kind: 0, pid: 0, info: info.to_vec() };
    let keep = [REGISTRATION, LANGUAGE, TELETEXT, SUBTITLING, AC3, EAC3, DTS, AAC, EXTENSION];
    let mut data = Vec::new();
    for (tag, content) in stream.descriptors().filter(|(tag, _)| keep.contains(tag)) {
        data.extend([tag, content.len() as u8]);
        data.extend(content);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use nn_dvb::psi::{AudioCodec, Pat, Pmt, VideoCodec};

    /// The section that starts in a packet, over as many packets as it takes.
    fn read(data: &[u8]) -> Vec<u8> {
        let mut section = data[5..PACKET].to_vec();
        for (i, packet) in
            data.chunks(PACKET).enumerate().skip(1).take_while(|(_, p)| p[1..3] == [data[1] & 0x1f, data[2]])
        {
            assert_eq!(packet[3], 0x10 | i as u8);
            section.extend(&packet[4..]);
        }
        section
    }

    #[test]
    fn tables_that_our_own_parser_takes() {
        let language = [0x0a, 4, b'd', b'e', b'u', 0];
        let stream = |kind, pid, info: &[u8]| Stream { kind, pid, info: info.to_vec() };
        let ca = [9, 4, 0x18, 0x30, 0xe5, 0];
        let streams = [
            stream(0x24, 0x100, &ca),
            stream(6, 0x101, &[&language[..], &[0x52, 1, 7, 0x6a, 1, 0]].concat()),
            stream(6, 0x102, &[0x56, 5, b'd', b'e', b'u', 9, 0]),
        ];
        let data = tables(&streams, 0x1f0);
        assert_eq!((data.len(), data[0]), (7 * PACKET, 0x47));
        assert_eq!(Pat::parse(&read(&data)).unwrap().programs, [(PROGRAM, PMT_PID)]);
        let pmt = Pmt::parse(&read(&data[PACKET..])).unwrap();
        assert_eq!((pmt.pcr, pmt.video), (0x1f0, Some((0x100, VideoCodec::Hevc))));
        assert_eq!((pmt.audio[0].codec, pmt.audio[0].language.as_str()), (AudioCodec::Ac3, "deu"));
        assert!(!pmt.is_scrambled() && pmt.streams[2].is_teletext());
        // the rest is stuffing
        assert!(data[2 * PACKET..].chunks(PACKET).all(|p| p[..4] == [0x47, 0x1f, 0xff, 0x10]));
    }

    #[test]
    fn a_long_table_and_a_taken_pid() {
        let long = |pid| Stream { kind: 6, pid, info: [&[0x56, 200][..], &[1; 200]].concat() };
        let streams: Vec<_> = [PMT_PID, 0x101, 0x102, 0x103, 0x104, 0x105].map(long).into();
        let data = tables(&streams, PMT_PID + 1);
        assert_eq!(data.len(), 7 * PACKET);
        assert_eq!(Pat::parse(&read(&data)).unwrap().programs, [(PROGRAM, PMT_PID + 2)]);
        // what has no room is left out, the table stays valid
        assert_eq!(Pmt::parse(&read(&data[PACKET..])).unwrap().streams, streams[..4]);
    }
}
