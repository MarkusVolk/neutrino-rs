use super::*;
use std::fs;
use std::path::PathBuf;

const SERVICES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<zapit api="4">
  <sat name="East" position="192" diseqc="-1" uncommited="-1">
    <TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
      <S i="0001" n="beta" t="1" s="0" num="7" f="4"/>
      <S i="0002" n="Alpha HD" t="19" s="1" num="0" f="1"/>
      <S i="0003" n="Gone" t="1" f="2"/>
      <S i="0004" n="Tune &amp; Talk" t="2"/>
      <S i="0001" n="second entry" t="1"/>
    </TS>
    <TS id="0002" on="0001" frq="12000400" inv="2" sr="27500" fec="20" pol="1">
      <S i="000a" n="Lonely" t="1"/>
      <S i="000b" n="Cinema UHD" t="1"/>
    </TS>
  </sat>
</zapit>"#;

const BOUQUETS: &str = r#"<zapit>
  <Bouquet name="zeta">
    <S i="1" t="1" on="1" s="192" frq="11000"/>
    <S i="2" t="1" on="1" s="192" frq="11000"/>
    <S i="1" t="1" on="1" s="192" frq="11000"/>
    <S i="77" t="1" on="1" s="192" frq="11000"/>
  </Bouquet>
  <Bouquet name="Acme"><S i="4" t="1" on="1" s="192" frq="11000"/></Bouquet>
  <Bouquet name="hush" hidden="1"><S i="b" t="2" on="1" s="192" frq="12000"/></Bouquet>
</zapit>"#;

const FAVOURITES: &str = r#"<zapit>
  <Bouquet name="Mine" locked="1">
    <S i="99" t="1" on="1" s="192" frq="11000" n="not there"/>
    <S i="1" t="1" on="1" s="192" frq="11002" un="My Beta" l="1"/>
    <S u="http://example.org/tv" n="Web"/>
  </Bouquet>
</zapit>"#;

/// A directory with the given files, gone at the end of the test.
pub(crate) struct Dir(pub PathBuf);

impl Dir {
    pub fn new(test: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("nn-dvb-{}-{test}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            fs::write(dir.join(name), text).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn shown(lists: &Lists, bouquets: &[Bouquet]) -> Vec<(String, Vec<(u32, String)>)> {
    let entry = |c: &Channel| (c.number, c.display_name().to_owned());
    bouquets.iter().map(|b| (b.name.clone(), lists.channels_of(b).map(entry).collect())).collect()
}

fn expect(list: &[(&str, &[(u32, &str)])]) -> Vec<(String, Vec<(u32, String)>)> {
    let entry = |&(number, name): &(u32, &str)| (number, name.to_owned());
    list.iter().map(|(name, channels)| ((*name).to_owned(), channels.iter().map(entry).collect())).collect()
}

#[test]
fn order_and_numbers_of_the_old_program() {
    let files = [("services.xml", SERVICES), ("bouquets.xml", BOUQUETS), ("ubouquets.xml", FAVOURITES)];
    let dir = Dir::new("order", &files);
    let lists = load(&dir.0).unwrap();
    assert!(lists.problems.is_empty());
    // number 1 belongs to the missing favourite, number 4 to the hidden bouquet
    let tv = [
        ("Mine", &[(2, "My Beta"), (3, "Web")][..]),
        ("zeta", &[(5, "Alpha HD"), (2, "My Beta")]),
        ("Other", &[(6, "Lonely")]),
    ];
    assert_eq!(shown(&lists, &lists.tv), expect(&tv));
    assert_eq!(shown(&lists, &lists.radio), expect(&[("Acme", &[(1, "Tune & Talk")])]));
    assert_eq!(
        lists.tv.iter().map(|b| b.kind).collect::<Vec<_>>(),
        [BouquetKind::User, BouquetKind::Provider, BouquetKind::Rest]
    );
    assert!(lists.tv[0].locked);
    let beta = lists.find("my beta").unwrap();
    assert_eq!((beta.name.as_str(), beta.locked, beta.quality()), ("beta", true, Quality::Sd));
    assert_eq!(lists.find("alpha hd").map(|c| (c.quality(), c.scrambled)), Some((Quality::Hd, true)));
    assert_eq!(lists.find("Cinema UHD").map(Channel::quality), Some(Quality::Uhd));
    assert!(lists.find("Web").unwrap().id.is_web());
    assert!(lists.find("Gone").is_none());
}

#[test]
fn without_bouquets_all_channels_are_one() {
    let dir = Dir::new("all", &[("services.xml", SERVICES)]);
    let lists = load(&dir.0).unwrap();
    let all = [(1, "Alpha HD"), (2, "beta"), (3, "Cinema UHD"), (4, "Lonely")];
    assert_eq!(shown(&lists, &lists.tv), expect(&[("All Channels", &all)]));
}

#[test]
fn transponders_of_new_and_old_files() {
    let dir = Dir::new("transponders", &[("services.xml", SERVICES)]);
    let lists = load(&dir.0).unwrap();
    let tuned = |name| {
        let transponder = &lists.transponders[&lists.find(name).unwrap().transponder.unwrap()];
        let Tuning::Satellite(sat) = &transponder.tuning else { panic!("no satellite") };
        (transponder.position, sat.clone())
    };
    let new = Satellite {
        system: System::Dvbs,
        frequency: 11_000_000,
        symbol_rate: 22_000_000,
        vertical: false,
        circular: false,
        modulation: 0,
        fec: 3,
        inversion: 2,
        stream: None,
    };
    assert_eq!(tuned("beta"), (192, new.clone()));
    // no system: the code rate stands for DVB-S2, 8PSK 2/3; the rate is in kilosymbols
    let old = Satellite {
        system: System::Dvbs2,
        frequency: 12_000_000,
        symbol_rate: 27_500_000,
        vertical: true,
        modulation: 9,
        fec: 2,
        ..new
    };
    assert_eq!(tuned("Lonely"), (192, old));
}

#[test]
fn own_services_change_the_list() {
    let own = r#"<zapit><sat position="192"><TS id="1" on="1" frq="11000000" sr="22000000" fec="3" pol="0" sys="0">
      <S action="remove" i="2"/>
      <S action="replace" i="1" n="Better" t="1"/>
      <S action="replace" i="66" n="unknown" t="1"/>
      <S action="add" i="5" n="Extra" t="1"/>
    </TS></sat></zapit>"#;
    let dir = Dir::new("own", &[("services.xml", SERVICES), ("myservices.xml", own)]);
    let lists = load(&dir.0).unwrap();
    let all = [(1, "Better"), (2, "Cinema UHD"), (3, "Extra"), (4, "Lonely")];
    assert_eq!(shown(&lists, &lists.tv), expect(&[("All Channels", &all)]));
}

#[test]
fn cable_bouquets_go_by_service() {
    let services = r#"<zapit><cable name="Net"><TS id="1" on="1" frq="306000" sr="6900000" mod="3" sys="2">
      <S i="1" n="One" t="1"/></TS></cable></zapit>"#;
    let bouquets = r#"<zapit><Bouquet name="B"><S i="1" t="1" on="1" s="0" frq="3060"/></Bouquet></zapit>"#;
    let dir = Dir::new("cable", &[("services.xml", services), ("bouquets.xml", bouquets)]);
    let lists = load(&dir.0).unwrap();
    assert_eq!(shown(&lists, &lists.tv), expect(&[("B", &[(1, "One")])]));
    assert_eq!(lists.find("One").unwrap().position, FIRST_CABLE);
}

#[test]
fn broken_files() {
    let cut = &BOUQUETS[..200];
    let dir = Dir::new("broken", &[("services.xml", SERVICES), ("bouquets.xml", cut)]);
    let lists = load(&dir.0).unwrap();
    assert_eq!(lists.tv.len(), 1);
    let [problem] = &lists.problems[..] else { panic!("one problem expected") };
    assert!(problem.to_string().contains("bouquets.xml: "), "{problem}");

    fs::write(dir.0.join("services.xml"), "<zapit><sat>").unwrap();
    assert!(matches!(load(&dir.0), Err(Error::Xml { .. })));
    fs::remove_file(dir.0.join("services.xml")).unwrap();
    let lists = load(&dir.0).unwrap();
    assert!(lists.channels.is_empty() && lists.problems.len() == 2);
    assert!(matches!(load(&dir.0.join("nowhere")), Err(Error::Io { .. })));
}

#[test]
fn comments_as_the_old_program_takes_them() {
    assert_eq!(without_comments("a<!-- x\n -- y\n--->b<!----><!-- c --><d/>"), "a\n\nb<d/>");
    assert_eq!(without_comments("<a/><!-- no end"), "<a/><!-- no end");
}

#[test]
fn numbers_as_strtol() {
    let doc = Document::parse(r#"<a b=" -192" c="0x1f" d="1fz" e="010" f="x" g="99999999999999999999"/>"#).unwrap();
    let value = |name, base| attribute_number(doc.root_element().attribute(name), base);
    assert_eq!((value("b", 10), value("c", 0), value("c", 16), value("d", 16)), (-192, 31, 31, 31));
    assert_eq!((value("e", 0), value("e", 10), value("f", 10), value("none", 0)), (8, 10, 0, 0));
    assert_eq!(value("g", 10), i64::MAX);
}

#[test]
fn latin1_is_read() {
    assert_eq!(decode(vec![b'M', 0xfc]), "M\u{fc}");
    assert_eq!(decode("Mü".into()), "Mü");
}

/// SCN-03
#[test]
fn when_transponders_are_the_same() {
    let satellite = Satellite {
        system: System::Dvbs2,
        frequency: 11_000_000,
        symbol_rate: 22_000_000,
        vertical: false,
        circular: false,
        modulation: 9,
        fec: 3,
        inversion: 2,
        stream: Some(InputStream { id: 5, scrambling_code: 8, mode: 1 }),
    };
    let on = |position, tuning| Transponder { id: TransponderId(0), position, tuning };
    let sat = |change: fn(&mut Satellite)| {
        let mut changed = satellite.clone();
        change(&mut changed);
        on(192, Tuning::Satellite(changed))
    };
    let one = sat(|_| {});
    let relation = |other: &Transponder| (one.is_near(other), one.is_same(other));
    assert_eq!(relation(&Transponder { position: 193, ..one.clone() }), (false, false));
    for (other, expected) in [
        (sat(|s| s.frequency += 3000), (true, true)),
        (sat(|s| s.frequency += 3001), (false, false)),
        (sat(|s| s.vertical = true), (false, false)),
        (sat(|s| s.circular = true), (true, true)),
        (sat(|s| s.stream = None), (false, false)),
        (sat(|s| s.stream.as_mut().unwrap().mode = 0), (false, false)),
        (sat(|s| s.stream.as_mut().unwrap().scrambling_code = 1), (false, false)),
        (sat(|s| s.symbol_rate += 1), (true, false)),
        (sat(|s| s.system = System::Dvbs), (true, false)),
        (sat(|s| s.modulation = QAM_AUTO), (true, false)),
        (sat(|s| s.fec = FEC_AUTO), (true, true)),
        (sat(|s| s.fec = 1), (true, false)),
    ] {
        assert_eq!(relation(&other), expected, "{other:?}");
    }

    let cable = |frequency, modulation| {
        on(FIRST_CABLE, Tuning::Cable(Cable { frequency, symbol_rate: 1, modulation, fec: 9, inversion: 2 }))
    };
    assert!(cable(346_000, 3).is_same(&cable(343_000, QAM_AUTO)) && !cable(346_000, 3).is_same(&cable(346_000, 5)));
    assert!(!cable(346_000, 3).is_near(&cable(342_999, 3)));
    let antenna = |frequency, stream| {
        let fixed = Terrestrial {
            second: true,
            frequency,
            bandwidth: 0,
            modulation: 6,
            transmission: 0,
            fec_high: 9,
            fec_low: 9,
            guard: 0,
            hierarchy: 0,
            inversion: 2,
            stream,
        };
        on(FIRST_TERRESTRIAL, Tuning::Terrestrial(fixed))
    };
    assert!(antenna(490_000, 0).is_same(&antenna(490_000, 0)) && !antenna(490_000, 0).is_near(&antenna(490_001, 0)));
    assert!(!antenna(490_000, 0).is_near(&antenna(490_000, 1)));
}

#[test]
fn web_channels_come_last() {
    let dir = Dir::new("web", &[("services.xml", SERVICES), ("ubouquets.xml", FAVOURITES)]);
    let list = |radio: bool, text: &str| WebList::read("/x/w.xml", text.into(), radio).unwrap();
    let tv = "<w name='W'><webtv title='Cinema' url='http://example.org/tv' epgid='auto' xmltv='http://g/a.xz'/>
        <webtv title='Other' url='http://example.org/2' script='a.lua'/></w>";
    let radio = "<w name='W'><webradio title='Song' url='http://example.org/3'/></w>";
    let lists = load_with(&dir.0, false, &[list(false, tv), list(true, radio)]).unwrap();
    let last = lists.tv.last().unwrap();
    assert_eq!((last.name.as_str(), last.kind), ("W", BouquetKind::Web));
    let names: Vec<_> = lists.channels_of(last).map(|c| (c.name.as_str(), c.number)).collect();
    // the first one is a favourite, too
    assert_eq!(names[0], ("Cinema", 3));
    assert_eq!(names[1].0, "Other");
    assert!(lists.channels_of(lists.radio.last().unwrap()).all(|c| c.is_radio() && c.name == "Song"));
    let guide = lists.web[&ChannelId::from_url("http://example.org/tv")].guide.unwrap();
    assert_eq!(lists.channel(guide).unwrap().name, "Cinema UHD");
    assert_eq!(lists.web[&ChannelId::from_url("http://example.org/2")].script, "a.lua");
    assert_eq!(lists.web_guides, ["http://g/a.xz"]);
}
