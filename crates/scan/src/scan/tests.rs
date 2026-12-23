use super::*;
use crate::fake::{Dir, Sent, Sky, descriptor, nit, pat, pmt, satellite, sdt};
use nn_dvb::edit::Bouquets;
use nn_dvb::lists::{Cable, Satellite, System};
use nn_dvb::sources;
use std::sync::mpsc;

const STORED: &str = r#"<zapit api="4">
	<sat name="East" position="192" diseqc="-1" uncommited="-1">
		<TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
			<S i="0001" n="One" t="1" s="0" num="3" f="4"/>
			<S i="0009" n="Nine" t="1" s="0" num="4" f="4"/>
		</TS>
	</sat>
	<sat name="West" position="-300" diseqc="-1" uncommited="-1">
		<TS id="0002" on="0001" frq="12000000" inv="2" sr="27500000" fec="3" pol="1" mod="0" sys="0">
			<S i="000a" n="Dora" t="1" s="0" num="5" f="4"/>
		</TS>
	</sat>
</zapit>
"#;

const PROVIDED: &str = r#"<zapit api="4">
	<Bouquet name="[E019.2] Acme"><S i="9" t="1" on="1" s="192" frq="11000"/></Bouquet>
	<Bouquet name="[W030.0] Acme"><S i="a" t="2" on="1" s="-300" frq="12000"/></Bouquet>
</zapit>
"#;

const NIT: u16 = 0x10;
const SDT: u16 = 0x11;

fn tuning(mhz: u16, vertical: bool) -> Tuning {
    Tuning::Satellite(Satellite {
        system: System::Dvbs,
        frequency: u32::from(mhz) * 1000,
        symbol_rate: 22_000_000,
        vertical,
        circular: false,
        modulation: 0,
        fec: 9,
        inversion: 2,
        stream: None,
    })
}

fn source(name: &str, position: i16, tunings: &[Tuning]) -> Source {
    let transponder = |(tuning, count): (&Tuning, u16)| Transponder {
        id: TransponderId::new(tuning.freq_id(), position, count, count),
        position,
        tuning: tuning.clone(),
    };
    let transponders = tunings.iter().zip(0..).map(transponder).collect();
    Source { kind: tunings[0].kind(), name: name.into(), position, network: 0, transponders }
}

/// All transponders of the file on one satellite.
fn request(dir: &Dir, tunings: &[Tuning]) -> Request {
    Request {
        targets: vec![Target { source: source("East", 192, tunings), only: None }],
        wanted: Wanted::default(),
        network: true,
        cable_network: None,
        logical_numbers: None,
        merge: Merge::Update,
        reset_numbers: false,
        keep_numbers: false,
        web: Vec::new(),
        unlisted_services: false,
        pids: false,
        lists: dir.0.clone(),
        encodings: Encodings::default(),
        providers: ProviderNames::default(),
    }
}

fn sky(sent: Vec<Sent>) -> Sky {
    Sky { position: 192, sent, ..Default::default() }
}

fn sent(mhz: u16, vertical: bool, sections: Vec<(u16, Vec<u8>)>) -> Sent {
    Sent { mhz, vertical, sections }
}

/// Runs to the end. All messages but the last, and that one.
fn scan(request: Request, sky: &Sky) -> (Vec<Message>, End, Counts) {
    let mut messages = Vec::new();
    run(request, sky.clone(), |message| messages.push(message), &Cancel::new().unwrap());
    let Some(Message::Finished { end, counts }) = messages.pop() else { panic!("no end") };
    (messages, end, counts)
}

fn channels(messages: &[Message]) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    for message in messages {
        if let Message::Channel { provider, name, .. } = message {
            found.push((provider.as_str(), name.as_str()));
        }
    }
    found
}

fn one_transponder() -> Sky {
    let first = sdt(1, 1, (0, 1), &[(1, 1, false, "Acme", "One"), (2, 0x19, true, "", " Two  HD ")]);
    let second = sdt(1, 1, (1, 1), &[(3, 0x0a, false, "", "Three"), (4, 0x0c, false, "", ""), (5, 1, false, "", ".")]);
    sky(vec![sent(11_000, false, vec![(SDT, first), (SDT, second)])])
}

fn files() -> Dir {
    Dir::new(&[("services.xml", STORED), ("bouquets.xml", PROVIDED)])
}

/// SCN-07, SCN-08, SCN-09, SCN-10, SCN-11, SCN-13, BOU-13
#[test]
fn a_scan_from_start_to_end() {
    let dir = files();
    let (messages, end, counts) = scan(request(&dir, &[tuning(11_000, false)]), &one_transponder());
    assert!(matches!(end, End::Saved), "{end:?}");
    assert_eq!((counts.tv, counts.radio, counts.data, counts.transponders, counts.failed), (3, 1, 0, 1, 0));
    let expected = [("Acme", "One"), ("Acme", "Two HD"), ("Acme", "Three"), ("Acme", "unknown (0x0001_0x0005)")];
    assert_eq!(channels(&messages), expected);
    assert!(matches!(&messages[0], Message::Satellite { name, position: 192 } if name == "East"));
    assert!(matches!(&messages[1], Message::Transponder { number: 1, of: 1, .. }));
    assert!(matches!(&messages[2], Message::Turning(_)));
    assert!(matches!(&messages[3], Message::Dish { position: 192, .. }));
    assert!(matches!(&messages[4], Message::Signal(Signal { locked: true, .. })));

    let text = dir.read("services.xml");
    for line in [
        r#"i="0009" n="Nine" t="1" s="0" num="1" f="2""#,
        r#"i="0002" n="Two HD" t="19" s="1" num="3" f="1""#,
        r#"i="0003" n="Three" t="2" s="0" num="1" f="1""#,
        r#"f="4""#,
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let lists = lists::load(&dir.0).unwrap();
    let bouquets = Bouquets::load(&dir.0).unwrap();
    let names: Vec<&str> = bouquets.iter().map(|bouquet| bouquet.name).collect();
    assert_eq!(names, ["[E019.2] Acme", "[W030.0] Acme"]);
    let shown: Vec<&str> = lists.channels_of(&lists.tv[0]).map(|channel| channel.name.as_str()).collect();
    assert_eq!(shown, ["One", "Two HD", "unknown (0x0001_0x0005)"]);
}

/// SCN-13
#[test]
fn the_first_scan_marks_nothing_as_new() {
    let dir = Dir::new(&[]);
    let (_, end, _) = scan(request(&dir, &[tuning(11_000, false)]), &one_transponder());
    assert!(matches!(end, End::Saved), "{end:?}");
    let text = dir.read("services.xml");
    assert_eq!((text.matches(r#"f="4""#).count(), text.matches(r#"f="1""#).count()), (4, 0), "{text}");
}

/// SCN-12
#[test]
fn only_what_is_wanted() {
    let found = |wanted| {
        let dir = Dir::new(&[]);
        let request = Request { wanted, ..request(&dir, &[tuning(11_000, false)]) };
        let (messages, _, counts) = scan(request, &one_transponder());
        (channels(&messages).len(), counts.tv, counts.radio, counts.data)
    };
    let all = Wanted { data: true, ..Wanted::default() };
    assert_eq!(found(all), (5, 3, 1, 1));
    assert_eq!(found(Wanted { free_only: true, ..all }), (4, 2, 1, 1));
    assert_eq!(found(Wanted { tv: false, ..all }), (1, 0, 1, 0));
    assert_eq!(found(Wanted { radio: false, ..all }), (3, 3, 0, 0));
}

/// SCN-04, SCN-05, SCN-15
#[test]
fn a_network_names_more() {
    let dir = Dir::new(&[]);
    let network = nit(
        1,
        "Net",
        &[
            (1, 1, satellite(11_001, false, false)),
            (2, 1, satellite(11_500, true, false)),
            (3, 1, satellite(11_600, false, false)),
            (4, 1, satellite(11_700, false, true)),
            (5, 1, satellite(11_900, true, false)),
        ],
    );
    let tables =
        |stream, name| vec![(NIT, network.clone()), (SDT, sdt(stream, 1, (0, 0), &[(1, 1, false, "P", name)]))];
    let sky = sky(vec![
        sent(11_000, false, tables(1, "One")),
        sent(11_500, true, tables(2, "Two")),
        // a signal without services
        sent(11_600, false, vec![(NIT, network.clone())]),
        sent(11_700, false, tables(4, "Elsewhere")),
    ]);
    let tunings = [tuning(11_000, false), tuning(11_900, true), tuning(12_345, false)];
    let (messages, _, counts) = scan(request(&dir, &tunings), &sky);
    assert_eq!(channels(&messages), [("P", "One"), ("P", "Two")]);
    // the one at 11900 failed with other parameters before, so it is tried again, but only once
    assert_eq!(*sky.attempts.lock().unwrap(), [11_000, 11_900, 12_345, 11_500, 11_600]);
    assert_eq!((counts.transponders, counts.failed), (5, 3));
    let numbers: Vec<(u32, u32)> = messages
        .iter()
        .filter_map(
            |message| if let Message::Transponder { number, of, .. } = message { Some((*number, *of)) } else { None },
        )
        .collect();
    assert_eq!(numbers, [(1, 3), (2, 3), (3, 3), (4, 5), (5, 5)]);

    // and without the setting
    let dir = Dir::new(&[]);
    let request = Request { network: false, ..request(&dir, &tunings) };
    assert_eq!(scan(request, &sky).2.transponders, 3);
}

#[test]
fn few_filters_are_enough() {
    let dir = Dir::new(&[]);
    let network = nit(1, "Net", &[(2, 1, satellite(11_500, true, false))]);
    let mut sky = one_transponder();
    sky.sent[0].sections.push((NIT, network));
    sky.narrow = true;
    let (_, _, counts) = scan(request(&dir, &[tuning(11_000, false)]), &sky);
    assert_eq!((counts.channels(), counts.transponders), (4, 2));
}

/// SCN-06
#[test]
fn nothing_found_changes_nothing() {
    let dir = files();
    let (_, end, counts) = scan(request(&dir, &[tuning(11_000, false)]), &sky(vec![]));
    assert!(matches!(end, End::Nothing), "{end:?}");
    assert_eq!(
        (counts.failed, dir.read("services.xml"), dir.read("bouquets.xml")),
        (1, STORED.into(), PROVIDED.into())
    );
}

/// SCN-01, SCN-06
#[test]
fn one_at_a_time_and_abort() {
    let dir = files();
    let sky = Sky { stuck: true, ..one_transponder() };
    let (sender, messages) = mpsc::channel();
    let mut scanner = Scanner::default();
    let start = |scanner: &mut Scanner, sky: &Sky| {
        let sender = sender.clone();
        let send = move |message| drop(sender.send(message));
        scanner.start(request(&dir, &[tuning(11_000, false)]), sky.clone(), send).unwrap()
    };
    assert!(start(&mut scanner, &sky) && !start(&mut scanner, &sky) && scanner.is_running());
    scanner.abort();
    let end = messages.iter().find_map(|m| if let Message::Finished { end, .. } = m { Some(end) } else { None });
    assert!(matches!(end, Some(End::Aborted)), "{end:?}");
    scanner.join();
    assert_eq!(dir.read("services.xml"), STORED);
    // the next one may start, and ends with its owner
    assert!(start(&mut scanner, &sky));
    drop(scanner);
    assert!(messages.try_iter().any(|m| matches!(m, Message::Finished { end: End::Aborted, .. })));
}

/// An abort after channels were found.
#[test]
fn an_abort_saves_nothing() {
    let dir = files();
    let cancel = Cancel::new().unwrap();
    let (seen, mut end) = (cancel.clone(), None);
    let send = |message| match message {
        Message::Channel { .. } => seen.cancel(),
        Message::Finished { end: last, .. } => end = Some(last),
        _ => {}
    };
    run(request(&dir, &[tuning(11_000, false)]), one_transponder(), send, &cancel);
    assert!(matches!(end, Some(End::Aborted)), "{end:?}");
    assert_eq!(dir.read("services.xml"), STORED);
}

/// BOU-13
#[test]
fn what_happens_to_the_bouquets() {
    let names = |merge, by_hand: bool| {
        let dir = files();
        let mut request = Request { merge, network: false, ..request(&dir, &[tuning(11_000, false)]) };
        request.targets[0].only = by_hand.then(|| tuning(11_000, false));
        let mut sky = one_transponder();
        sky.sent[0].sections = vec![(SDT, sdt(1, 1, (0, 0), &[(1, 1, false, "Newer", "One")]))];
        assert!(matches!(scan(request, &sky).1, End::Saved));
        let bouquets = Bouquets::load(&dir.0).unwrap();
        bouquets.iter().map(|bouquet| bouquet.name.to_owned()).collect::<Vec<_>>()
    };
    let (acme, newer, west) = ("[E019.2] Acme", "[E019.2] Newer", "[W030.0] Acme");
    assert_eq!(names(Merge::Update, false), [acme, newer, west]);
    assert_eq!(names(Merge::Keep, false), [acme, west]);
    assert_eq!(names(Merge::Satellite, false), [acme, west, "East"]);
    assert_eq!(names(Merge::Replace, false), [newer, west]);
    assert_eq!(names(Merge::Replace, true), [acme, newer, west]);
}

/// SCN-14
#[test]
fn numbers_of_the_network() {
    let numbers = |tag, entries: &[(u16, u16)]| {
        let entry = |&(id, number): &(u16, u16)| [id.to_be_bytes(), (number | 0xfc00).to_be_bytes()].concat();
        descriptor(tag, &entries.iter().flat_map(entry).collect::<Vec<u8>>())
    };
    let info = [
        descriptor(0x5f, &[0, 0, 0, 0x28]),
        numbers(0x83, &[(1, 8), (2, 9), (3, 1), (77, 5)]),
        numbers(0x88, &[(2, 2)]),
    ];
    let mut sky = one_transponder();
    sky.sent[0].sections.push((NIT, nit(1, "Net", &[(1, 1, info.concat())])));
    for (hd_first, order, number) in [(true, ["Two HD", "One"], 2), (false, ["One", "Two HD"], 9)] {
        let dir = files();
        let logical_numbers = Some(hd_first);
        let request = Request { logical_numbers, keep_numbers: true, ..request(&dir, &[tuning(11_000, false)]) };
        assert!(matches!(scan(request, &sky).1, End::Saved));
        let lists = lists::load_with(&dir.0, true, &[]).unwrap();
        assert_eq!(lists.tv[0].name, "Net");
        let shown: Vec<&str> = lists.channels_of(&lists.tv[0]).map(|channel| channel.name.as_str()).collect();
        assert_eq!(shown, order);
        assert_eq!(lists.find("Two HD").unwrap().number, number);
        assert_eq!((lists.find("Three").unwrap().number, lists.find("Three").unwrap().is_radio()), (1, true));
        assert!(lists.find("Dora").unwrap().number > 9);
    }
}

#[test]
fn channels_only_the_pat_has() {
    let dir = Dir::new(&[]);
    let mut sky = one_transponder();
    let programs = [(1, 0x100), (6, 0x101), (7, 0x102), (8, 0x103)];
    sky.sent[0].sections.extend([
        (0, pat(1, &programs)),
        (0x100, pmt(1, 0x200, true, &[(0x1b, 0x200), (3, 0x201)])),
        (0x101, pmt(6, 0x300, false, &[(2, 0x300)])),
        // sends nothing
        (0x102, pmt(7, 0x1fff, false, &[])),
    ]);
    let request =
        |unlisted_services| Request { unlisted_services, pids: true, ..request(&dir, &[tuning(11_000, false)]) };
    assert_eq!(channels(&scan(request(false), &sky).0).len(), 4);
    let text = dir.read("services.xml");
    // the PMT knows better who is scrambled
    assert!(text.contains(r#"n="One" v="200" a="201" p="200" pmt="100" tx="0" t="1" vt="1" s="1""#), "{text}");
    let messages = scan(request(true), &sky).0;
    assert_eq!(channels(&messages)[4..], [("Acme", "UNK (0x0001_0x0006)")]);

    // without any SDT the network is a guess
    sky.sent[0].sections.retain(|(pid, _)| *pid != SDT);
    assert_eq!(scan(request(false), &sky).2.channels(), 0);
    sky.sent[0].sections.retain(|(pid, _)| *pid != 0);
    sky.sent[0].sections.push((0, pat(2, &programs)));
    let messages = scan(request(true), &sky).0;
    let found = [("Unknown Provider", "UNK (0x0002_0x0001)"), ("Unknown Provider", "UNK (0x0002_0x0006)")];
    assert_eq!(channels(&messages), found);
}

/// Some cable networks send the tables of more than one stream on a frequency.
#[test]
fn cable_with_two_streams() {
    let dir = Dir::new(&[("services.xml", r#"<zapit><cable name="Net" position="3850"></cable></zapit>"#)]);
    let tuning =
        Tuning::Cable(Cable { frequency: 346_000, symbol_rate: 6_900_000, modulation: 5, fec: 9, inversion: 2 });
    let sections = vec![
        (SDT, sdt(1, 1, (0, 0), &[(1, 1, false, "P", "One")])),
        (SDT, sdt(2, 1, (0, 0), &[(1, 1, false, "P", "Two")])),
    ];
    let mut request = request(&dir, &[tuning]);
    request.targets[0].source.name = "Net".into();
    let sky = Sky { position: 3850, sent: vec![sent(3460, false, sections)], ..Default::default() };
    assert_eq!(channels(&scan(request, &sky).0), [("P", "One"), ("P", "Two")]);
    let lists = lists::load(&dir.0).unwrap();
    assert_eq!(lists.transponders.len(), 2);
    assert_eq!(lists.tv.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["[C385.0] P"]);
    assert_eq!(lists.find("Two").unwrap().position, 3850);
}

#[test]
fn satellites_without_a_tuner_are_left_out() {
    let dir = files();
    let mut request = request(&dir, &[tuning(11_000, false)]);
    request.targets.insert(0, Target { source: source("West", -300, &[tuning(12_000, true)]), only: None });
    let (messages, end, _) = scan(request, &one_transponder());
    assert!(matches!(&messages[0], Message::NoTuner { name, error: None } if name == "West"));
    assert!(matches!(end, End::Saved));
}

/// BOU-13
#[test]
fn a_satellite_without_signal_keeps_its_bouquets() {
    let dir = files();
    let mut request = Request { merge: Merge::Replace, ..request(&dir, &[tuning(11_000, false)]) };
    request.targets.push(Target { source: source("West", -300, &[tuning(12_345, true)]), only: None });
    let sky = Sky { everywhere: true, ..one_transponder() };
    assert!(matches!(scan(request, &sky).1, End::Saved));
    let bouquets = Bouquets::load(&dir.0).unwrap();
    assert_eq!(bouquets.iter().map(|b| b.name).collect::<Vec<_>>(), ["[E019.2] Acme", "[W030.0] Acme"]);
}

/// If the bouquets are broken, they are not written over, and the channels are there all the same.
#[test]
fn broken_bouquets() {
    let dir = Dir::new(&[("services.xml", STORED), ("bouquets.xml", "<zapit")]);
    let (_, end, _) = scan(request(&dir, &[tuning(11_000, false)]), &one_transponder());
    assert!(matches!(end, End::Failed(Error::Xml { .. })), "{end:?}");
    assert!(dir.read("services.xml").contains("Two HD") && dir.read("bouquets.xml") == "<zapit");
    let dir = Dir::new(&[("services.xml", "<zapit")]);
    let (_, end, _) = scan(request(&dir, &[tuning(11_000, false)]), &one_transponder());
    assert!(matches!(end, End::Failed(_)));
}

#[test]
fn stored_and_listed_transponders_are_one_list() {
    let dir = files();
    let lists = lists::load(&dir.0).unwrap();
    // the first is stored as well, with another code rate
    let source = source("East", 192, &[tuning(11_001, false), tuning(10_800, true)]);
    let list = known(&source, 192, &lists);
    let seen: Vec<(u16, u16)> = list.iter().map(|t| (t.id.freq_id(), network_id(t.id))).collect();
    assert_eq!(seen, [(10_800, 1), (11_000, 1)]);
    assert_eq!(sources::load(&dir.0.join(sources::SATELLITES), Kind::Satellite).unwrap(), []);
}

#[test]
fn a_signal_is_measured_until_it_is_stopped() {
    let (send, messages) = std::sync::mpsc::channel();
    let mut scanner = Scanner::default();
    let transponder =
        by_hand(Tuning::Satellite(nn_dvb::lists::Satellite { ..crate::Settings::default().satellite_tuning }), 192);
    let tell = move |message| send.send(message).unwrap_or_default();
    scanner.watch(transponder, one_transponder(), tell).unwrap();
    let next = || messages.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(next(), Message::Turning(_)));
    assert!(matches!(next(), Message::Dish { position: 192, .. }));
    assert!(matches!(next(), Message::Signal(_)) && matches!(next(), Message::Signal(_)));
    assert!(scanner.is_running());
    scanner.stop();
    assert!(!scanner.is_running());
    // nobody sends any more
    assert!(messages.iter().all(|message| matches!(message, Message::Signal(_))));
}

/// GUI-SCAN-19, GUI-SCAN-27
#[test]
fn the_motor_while_a_signal_is_watched() {
    let sky = sky(vec![Sent {
        mhz: 11_000,
        sections: vec![(0x10, nit(1, "ASTRA 1", &[(1, 1, satellite(11_000, false, false))]))],
        ..Default::default()
    }]);
    let told = sky.told.clone();
    let tuning = Tuning::Satellite(nn_dvb::lists::Satellite {
        frequency: 11_000_000,
        vertical: false,
        ..crate::Settings::default().satellite_tuning
    });
    let (sender, messages) = std::sync::mpsc::channel();
    let mut scanner = Scanner::default();
    scanner.watch(by_hand(tuning, 192), sky, move |message| drop(sender.send(message))).unwrap();
    for aim in [Aim::Motor(Motor::Store(3)), Aim::DriveFor(true, Duration::from_millis(1)), Aim::Name] {
        scanner.aim(aim);
    }
    let network = messages.iter().find_map(|message| match message {
        Message::Network { name, position } => Some((name, position)),
        _ => None,
    });
    assert_eq!(network, Some(("ASTRA 1".to_owned(), Some(192))));
    scanner.stop();
    assert_eq!(*told.lock().unwrap(), [Motor::Store(3), Motor::Drive(true), Motor::Stop]);
}

/// GUI-SCAN-26
#[test]
fn the_best_is_over_once_it_gets_weaker() {
    let stops = |levels: &[u16]| {
        let mut best = Best::default();
        levels.iter().position(|level| best.is_past(*level))
    };
    assert_eq!(stops(&[0, 100, 200, 200, 190]), Some(4));
    assert_eq!(stops(&[300, 200, 100]), None, "it has not grown yet");
    assert_eq!(stops(&[300, 200, 0, 100, 150, 140]), Some(5));
}
