use super::*;
use crate::psi::seal;

fn descriptor(tag: u8, content: &[u8]) -> Vec<u8> {
    [&[tag, content.len() as u8], content].concat()
}

/// With its length before it, as `sized` reads it.
fn part(content: &[u8]) -> Vec<u8> {
    [&(content.len() as u16 | 0xf000).to_be_bytes(), content].concat()
}

fn nit(common: &[u8], streams: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let entry = |(stream, network, info): &(u16, u16, Vec<u8>)| {
        [&stream.to_be_bytes()[..], &network.to_be_bytes(), &part(info)].concat()
    };
    let streams: Vec<u8> = streams.iter().flat_map(entry).collect();
    let body = [&[0, 7, 0xc3, 0, 1][..], &part(common), &part(&streams)].concat();
    let length = (body.len() + 4) as u16 | 0xf000;
    seal([&[0x40][..], &length.to_be_bytes(), &body].concat())
}

fn tunings(tag: u8, content: &[u8]) -> Vec<(Option<i16>, Tuning)> {
    let nit = Nit::parse(&nit(&[], &[(1, 2, descriptor(tag, content))])).unwrap();
    nit.streams.into_iter().flat_map(|stream| stream.tunings).collect()
}

#[test]
fn network() {
    let private = descriptor(0x5f, &[0, 0, 0, 0x28]);
    // visible, hidden, and 0
    let numbers = descriptor(0x83, &[0, 1, 0xfc, 5, 0, 2, 0x7c, 6, 0, 3, 0xfc, 0]);
    let hd = descriptor(0x88, &[0, 1, 0xfd, 1]);
    let services = descriptor(0x41, &[0, 1, 1, 0, 9, 2]);
    let first = [private, numbers.clone(), hd, services].concat();
    // the specifier goes on to the next stream, until another one comes
    let third = [descriptor(0x5f, &[0, 0, 0, 9]), numbers.clone()].concat();
    let data = nit(&descriptor(0x40, b"Net"), &[(1, 2, first), (3, 2, numbers.clone()), (4, 2, third)]);
    let nit = Nit::parse(&data).unwrap();
    assert_eq!((nit.network, nit.actual, nit.version, nit.section, nit.last_section), (7, true, 1, 0, 1));
    assert_eq!(nit.name.as_deref(), Some("Net"));
    let [one, two, three] = &nit.streams[..] else { panic!("three streams") };
    assert_eq!((one.stream, one.network, &one.services[..]), (1, 2, &[(1, 1), (9, 2)][..]));
    assert_eq!((&one.numbers[..], &one.hd_numbers[..]), (&[(1, 5)][..], &[(1, 257)][..]));
    assert_eq!((&two.numbers, two.stream, three.numbers.len()), (&one.numbers, 3, 0));
}

#[test]
fn satellites_of_a_network() {
    // 11.72750 GHz, 19.2 east, right-handed, 8PSK without the bit for DVB-S2, 22 Msym/s, 2/3
    let content = [0x01, 0x17, 0x27, 0x50, 0x01, 0x92, 0x80 | 0x60 | 2, 0x02, 0x20, 0x00, 0x02];
    let expected = Satellite {
        system: System::Dvbs2,
        frequency: 11_728_000,
        symbol_rate: 22_000_000,
        vertical: true,
        circular: true,
        modulation: 9,
        fec: 2,
        inversion: 2,
        stream: None,
    };
    assert_eq!(tunings(0x43, &content), [(Some(192), Tuning::Satellite(expected))]);

    let position = |high, low, flags| {
        let content = [0x01, 0x17, 0x27, 0x50, high, low, flags, 0x02, 0x20, 0x00, 0x0f];
        let (position, tuning) = tunings(0x43, &content).remove(0);
        let Tuning::Satellite(satellite) = tuning else { panic!("no satellite") };
        assert_eq!((satellite.symbol_rate, satellite.fec), (22_000_000, 0));
        position.unwrap()
    };
    assert_eq!([position(0x03, 0x00, 1), position(0x35, 0x92, 0x81)], [-300, -8]);
}

#[test]
fn cable_and_terrestrial_networks() {
    // 346 MHz, QAM256, 6.9 Msym/s, no inner code
    let content = [0x03, 0x46, 0x00, 0x00, 0xff, 0xf2, 5, 0x00, 0x69, 0x00, 0x0f];
    let cable = Cable { frequency: 346_000, symbol_rate: 6_900_000, modulation: 5, fec: 0, inversion: 2 };
    assert_eq!(tunings(0x44, &content), [(None, Tuning::Cable(cable))]);

    let sent = 49_000_000u32.to_be_bytes();
    // 8 MHz, QAM64, 3/4 and 1/2, guard 1/4, 8k
    let content = [&sent[..], &[0x1f, 0x82, 0x1a, 0xff, 0xff, 0xff, 0xff]].concat();
    let first = Terrestrial {
        second: false,
        frequency: 490_000,
        bandwidth: 0,
        modulation: 3,
        transmission: 1,
        fec_high: 3,
        fec_low: 1,
        guard: 3,
        hierarchy: 0,
        inversion: 2,
        stream: 0,
    };
    assert_eq!(tunings(0x5a, &content), [(None, Tuning::Terrestrial(first.clone()))]);

    // stream 1, 8 MHz, guard 1/128, 32k; two cells of one frequency each, the first with a transposer
    let more = [&[0, 1][..], &sent, &[5, 0, 0, 0, 0, 0], &[0, 2], &50_600_000u32.to_be_bytes(), &[0]].concat();
    let content = [&[4, 1, 0, 0, 0x00, 0x94][..], &more].concat();
    let second = Terrestrial {
        second: true,
        transmission: 6,
        modulation: 6,
        fec_high: 9,
        fec_low: 9,
        guard: 5,
        hierarchy: 4,
        stream: 1,
        ..first
    };
    let other = Terrestrial { frequency: 506_000, ..second.clone() };
    assert_eq!(tunings(0x7f, &content), [second.clone(), other.clone()].map(|t| (None, Tuning::Terrestrial(t))));
    // both in one cell
    let content = [&[4, 1, 0, 0, 0x00, 0x95, 0, 1, 8][..], &sent, &50_600_000u32.to_be_bytes(), &[0]].concat();
    assert_eq!(tunings(0x7f, &content), [second, other].map(|t| (None, Tuning::Terrestrial(t))));
    assert_eq!(tunings(0x7f, &[4, 1, 0, 0]), []);
}

#[test]
fn services() {
    let about = |kind, provider: &[u8], name: &[u8]| {
        let content = [&[kind, provider.len() as u8][..], provider, &[name.len() as u8], name].concat();
        descriptor(0x48, &content)
    };
    let entry = |id: u16, scrambled: bool, info: &[u8]| {
        let mut entry = [&id.to_be_bytes()[..], &[0xfc], &part(info)].concat();
        entry[3] = entry[3] & 0xf | if scrambled { 0x90 } else { 0x80 };
        entry
    };
    let entries = [entry(1, true, &about(0x19, b"Acme", b"One")), entry(2, false, &[])].concat();
    let body = [&[0, 3, 0xc1, 0, 0, 0, 4, 0xff][..], &entries].concat();
    let length = (body.len() + 4) as u16 | 0xf000;
    let data = seal([&[0x42][..], &length.to_be_bytes(), &body].concat());
    let sdt = Sdt::parse(&data, &Encodings::default()).unwrap();
    assert_eq!((sdt.stream, sdt.network, sdt.actual, sdt.last_section), (3, 4, true, 0));
    let name = ServiceName { kind: 0x19, provider: "Acme".into(), name: "One".into() };
    let expected =
        [Service { id: 1, scrambled: true, about: Some(name) }, Service { id: 2, scrambled: false, about: None }];
    assert_eq!(sdt.services, expected);
}

/// Whatever the sender does, it is an error or less, but no panic.
#[test]
fn damaged_tables() {
    let whole =
        nit(&descriptor(0x40, b"Net"), &[(1, 2, descriptor(0x43, &[1; 11])), (1, 2, descriptor(0x7f, &[4; 20]))]);
    for (at, value) in (0..whole.len()).flat_map(|at| [0, 1, 0x7f, 0xff].map(|value| (at, value))) {
        for table in [0x40, 0x42] {
            let mut data = whole[..whole.len() - 4].to_vec();
            data[0] = table;
            if let Some(byte) = data.get_mut(at) {
                *byte = value;
            }
            let _ = (Nit::parse(&seal(data.clone())), Sdt::parse(&seal(data), &Encodings::default()));
        }
    }
}
