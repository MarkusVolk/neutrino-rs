use super::*;
use crate::lists::tests::Dir;
use crate::lists::{self, BouquetKind, Cable, Terrestrial, Transponder, Tuning};
use crate::sources::Kind;
use crate::{Error, TransponderId};
use std::fs;

const SERVICES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<zapit api="4">
	<sat name="East" position="192" diseqc="-1" uncommited="-1">
		<TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
			<S i="0001" n="beta" v="65" a="66" p="65" pmt="64" tx="0" t="1" vt="0" s="0" num="7" f="4" later="x"/>
			<S i="0002" n="Alpha" t="1" s="1" num="7" f="1"/>
			<S i="0003" n="Gone" t="1" s="0" num="0" f="2"/>
			<S i="0004" n="Tune &amp; Talk" t="2" s="0" num="3" f="4"/>
			<S i="0005" n="Carol" t="1" s="0" num="0" f="4"/>
		</TS>
	</sat>
	<sat name="West" position="-300" diseqc="-1" uncommited="-1">
		<TS id="0002" on="0001" frq="12000000" inv="2" sr="27500000" fec="3" pol="1" mod="0" sys="0">
			<S i="000a" n="Dora" t="1" s="0" num="0" f="4"/>
		</TS>
	</sat>
</zapit>
"#;

const PROVIDED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<zapit api="4">
	<Bouquet name="zeta" bqID="0012" epg="1">
		<S i="1" t="1" on="1" s="192" frq="11000"/>
		<S i="2" t="1" on="1" s="192" frq="11000"/>
		<S i="77" t="1" on="1" s="192" frq="11000"/>
	</Bouquet>
	<Bouquet name="Acme" hidden="1">
		<S i="4" t="1" on="1" s="192" frq="11000"/>
	</Bouquet>
</zapit>
"#;

const OWN: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<zapit api="4" origin="hand">
	<note>
		kept
	</note>
	<Bouquet name="Mine" locked="1" colour="red">
		<!-- the best -->
		<S i="99" t="1" on="1" s="192" frq="11000" n="not there"/>
		<S i="2" t="1" on="1" s="192" frq="11002" n="Alpha" un="First &lt;1&gt;" l="1" x="y"/>
		<S i="4" t="1" on="1" s="192" frq="11000" n="Tune &amp; Talk"/>
		<S u="http://example.org/tv?a=1&amp;b=2" n="Web"/>
		<S i="1" t="1" on="1" s="192" frq="11000" n="beta"/>
	</Bouquet>
	<Bouquet name="Empty">
	</Bouquet>
</zapit>
"#;

fn setup(test: &str) -> (Dir, Lists, Bouquets) {
    let files = [("services.xml", SERVICES), ("bouquets.xml", PROVIDED), ("ubouquets.xml", OWN)];
    let dir = Dir::new(&format!("edit-{test}"), &files);
    let (lists, bouquets) = (lists::load(&dir.0).unwrap(), Bouquets::load(&dir.0).unwrap());
    (dir, lists, bouquets)
}

fn read(dir: &Dir, name: &str) -> String {
    fs::read_to_string(dir.0.join(name)).unwrap()
}

fn names(bouquets: &Bouquets) -> Vec<&str> {
    bouquets.iter().map(|b| b.name).collect()
}

fn tv(bouquets: &Bouquets, bouquet: usize, lists: &Lists) -> Vec<String> {
    let ids = bouquets.channels(bouquet, lists, false);
    ids.iter().map(|id| lists.channels[id].display_name().to_owned()).collect()
}

fn id(lists: &Lists, name: &str) -> ChannelId {
    lists.channels.values().find(|c| c.name == name).unwrap().id
}

/// Saves and loads again.
fn again(dir: &Dir, lists: &Lists, bouquets: &Bouquets) -> (Lists, Bouquets) {
    bouquets.save(&dir.0, lists).unwrap();
    (lists::load(&dir.0).unwrap(), Bouquets::load(&dir.0).unwrap())
}

#[test]
fn what_nobody_knows_stays() {
    let (dir, lists, bouquets) = setup("same");
    fs::write(dir.0.join("zapit.conf"), "writeChannelsNames=1\n").unwrap();
    let bouquets_with_names = Bouquets::load(&dir.0).unwrap();
    assert_eq!(names(&bouquets), ["Mine", "Empty", "Acme", "zeta"]);
    bouquets_with_names.save(&dir.0, &lists).unwrap();
    // only the frequency that has moved is new
    let own = OWN.replace("11002", "11000");
    let (root, rest) = own.split_once("\t<note>").unwrap();
    assert_eq!(read(&dir, "ubouquets.xml"), format!("{root}\t<note>{rest}"));
    // sorted by name, the unknown channel still there
    let provided = read(&dir, "bouquets.xml");
    assert!(provided.find("Acme") < provided.find("zeta") && provided.contains(r#"<S i="77""#), "{provided}");
    assert!(provided.contains(r#"<Bouquet name="zeta" bqID="0012" epg="1">"#));
}

#[test]
fn names_only_where_the_setting_wants_them() {
    let (dir, lists, _) = setup("names");
    let save = |setting: &str| {
        fs::write(dir.0.join("zapit.conf"), format!("writeChannelsNames={setting}\n")).unwrap();
        Bouquets::load(&dir.0).unwrap().save(&dir.0, &lists).unwrap();
        (read(&dir, "ubouquets.xml").contains(r#"n="beta""#), read(&dir, "bouquets.xml").contains(r#"n="beta""#))
    };
    assert_eq!(["0", "1", "2", "3"].map(save), [(false, false), (true, false), (false, true), (true, true)]);
    fs::write(dir.0.join("zapit.conf"), "writeChannelsNames=0\n").unwrap();
    Bouquets::load(&dir.0).unwrap().save(&dir.0, &lists).unwrap();
    let own = read(&dir, "ubouquets.xml");
    // nothing else knows these names
    assert!(own.contains(r#"n="not there""#) && own.contains(r#"n="Web""#), "{own}");
}

#[test]
fn bouquets_are_made_renamed_moved_and_removed() {
    let (dir, lists, mut bouquets) = setup("bouquets");
    let new = bouquets.create("New & \"old\"");
    assert_eq!((new, names(&bouquets)), (2, vec!["Mine", "Empty", "New & \"old\"", "Acme", "zeta"]));
    assert!(bouquets.shift(new, 0) && !bouquets.shift(0, 9));
    // one of the provider belongs to the user from then on
    let zeta = bouquets.find("zeta").unwrap();
    assert!(bouquets.rename(zeta, "Omega") && !bouquets.rename(zeta, ""));
    assert!(bouquets.hide(0, true) && bouquets.scan(1, true) && !bouquets.hide(9, true));
    let empty = bouquets.find("Empty").unwrap();
    assert!(bouquets.remove(empty) && !bouquets.remove(9));

    let (lists, bouquets) = again(&dir, &lists, &bouquets);
    assert_eq!(names(&bouquets), ["New & \"old\"", "Mine", "Omega", "Acme"]);
    let info: Vec<_> = bouquets.iter().map(|b| (b.user, b.hidden, b.locked, b.scanned)).collect();
    let omega = (true, false, false, true);
    assert_eq!(info, [(true, true, false, false), (true, false, true, true), omega, (false, true, false, false)]);
    assert!(!read(&dir, "bouquets.xml").contains("zeta"));
    // the channel list shows neither hidden nor empty ones
    let shown: Vec<_> = lists.tv.iter().map(|b| (b.name.as_str(), b.kind)).collect();
    let user = BouquetKind::User;
    assert_eq!(shown, [("Mine", user), ("Omega", user), ("Other", BouquetKind::Rest)]);
}

#[test]
fn channels_are_added_once_and_removed() {
    let (dir, lists, mut bouquets) = setup("channels");
    let (alpha, dora) = (id(&lists, "Alpha"), id(&lists, "Dora"));
    assert!(bouquets.add_channel(1, dora, &lists) && !bouquets.add_channel(1, dora, &lists));
    // found although its entry has the old frequency
    assert!(!bouquets.add_channel(0, alpha, &lists));
    assert!(bouquets.add_channel(1, alpha, &lists));
    assert!(!bouquets.add_channel(1, ChannelId(5), &lists) && !bouquets.add_channel(9, dora, &lists));
    // only the file of the user can hold a web channel
    assert!(!bouquets.add_channel(3, id(&lists, "Web"), &lists));

    let (lists, mut bouquets) = again(&dir, &lists, &bouquets);
    assert_eq!(tv(&bouquets, 1, &lists), ["Dora", "First <1>"]);
    let own = read(&dir, "ubouquets.xml");
    assert!(own.contains(r#"<S i="a" t="2" on="1" s="-300" frq="12000""#), "{own}");
    assert!(lists.channels[&alpha].locked, "the mark goes along");

    for bouquet in [0, 1, 3] {
        assert!(bouquets.holds(alpha, &lists) && bouquets.remove_channel(bouquet, alpha, &lists));
    }
    assert!(!bouquets.holds(alpha, &lists) && !bouquets.remove_channel(0, alpha, &lists));
}

#[test]
fn favourites_are_made_on_demand() {
    let (dir, lists, mut bouquets) = setup("favourites");
    let dora = id(&lists, "Dora");
    assert!(bouquets.add_favourite(dora, &lists) && !bouquets.add_favourite(dora, &lists));
    let at = bouquets.find("Favorites").unwrap();
    assert!(!bouquets.rename(at, "Others"));
    let (lists, mut bouquets) = again(&dir, &lists, &bouquets);
    assert_eq!(tv(&bouquets, at, &lists), ["Dora"]);
    assert!(bouquets.add_favourite(id(&lists, "beta"), &lists) && bouquets.len() == 5);
}

#[test]
fn channels_are_moved_and_sorted_within_their_kind() {
    let (dir, lists, mut bouquets) = setup("order");
    assert_eq!(tv(&bouquets, 0, &lists), ["not there", "First <1>", "Web", "beta"]);
    assert!(bouquets.shift_channel(0, 3, 0, &lists, false) && !bouquets.shift_channel(0, 4, 0, &lists, false));
    assert!(!bouquets.shift_channel(0, 0, 1, &lists, true), "there is one radio channel only");
    let (lists, mut bouquets) = again(&dir, &lists, &bouquets);
    assert_eq!(tv(&bouquets, 0, &lists), ["beta", "not there", "First <1>", "Web"]);
    assert_eq!(bouquets.channels(0, &lists, true), [id(&lists, "Tune & Talk")]);
    assert!(read(&dir, "ubouquets.xml").contains("<!-- the best -->"));

    assert!(bouquets.sort(0, Order::Name, &lists));
    assert_eq!(tv(&bouquets, 0, &lists), ["beta", "First <1>", "not there", "Web"]);
    assert!(bouquets.sort(0, Order::Number, &lists));
    assert_eq!(tv(&bouquets, 0, &lists), ["beta", "not there", "First <1>", "Web"]);
}

#[test]
fn the_user_names_a_channel() {
    let (dir, lists, mut bouquets) = setup("rename");
    let (alpha, dora) = (id(&lists, "Alpha"), id(&lists, "Dora"));
    assert!(bouquets.rename_channel(alpha, Some("Two"), &lists) && !bouquets.rename_channel(dora, Some("x"), &lists));
    let (lists, mut bouquets) = again(&dir, &lists, &bouquets);
    assert_eq!(lists.channels[&alpha].display_name(), "Two");
    assert!(bouquets.rename_channel(alpha, None, &lists));
    let (lists, _) = again(&dir, &lists, &bouquets);
    assert_eq!(lists.channels[&alpha].display_name(), "Alpha");
}

#[test]
fn a_broken_file_is_not_written_over() {
    let (dir, ..) = setup("broken");
    fs::write(dir.0.join("ubouquets.xml"), &OWN[..200]).unwrap();
    assert!(matches!(Bouquets::load(&dir.0), Err(Error::Xml { .. })));
    fs::write(dir.0.join("services.xml"), "<zapit>").unwrap();
    assert!(Services::load(&dir.0).is_err());
}

#[test]
fn no_files_without_bouquets() {
    let dir = Dir::new("edit-none", &[("services.xml", SERVICES)]);
    let lists = lists::load(&dir.0).unwrap();
    let mut bouquets = Bouquets::load(&dir.0).unwrap();
    assert!(bouquets.is_empty());
    bouquets.create("One");
    bouquets.save(&dir.0, &lists).unwrap();
    assert!(!dir.0.join("bouquets.xml").exists() && dir.0.join("ubouquets.xml").exists());
}

#[test]
fn numbers_are_kept() {
    let (dir, lists, _) = setup("numbers");
    let numbers = |lists: &Lists| {
        ["beta", "Alpha", "not there", "Web", "Carol", "Dora", "Tune & Talk"]
            .map(|n| lists.channels[&id(lists, n)].number)
    };
    // anew, from 1
    assert_eq!(numbers(&lists), [4, 2, 1, 3, 5, 6, 1]);
    // 7 is taken twice: the second channel gets one behind it, as those without
    let lists = lists::load_with(&dir.0, true, &[]).unwrap();
    assert_eq!(numbers(&lists), [7, 9, 8, 10, 11, 12, 3]);

    let mut services = Services::load(&dir.0).unwrap();
    services.set_numbers(&lists);
    services.save(&dir.0).unwrap();
    save_web_numbers(&dir.0, &lists).unwrap();
    let web = id(&lists, "Web");
    let layout = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<webchannels>\n";
    assert_eq!(read(&dir, "webchannels.xml"), format!("{layout}\t<S id=\"{web}\" num=\"10\"/>\n</webchannels>\n"));

    // the missing one has no place for its number, so it goes behind all others
    let lists = lists::load_with(&dir.0, true, &[]).unwrap();
    assert_eq!(numbers(&lists), [7, 9, 13, 10, 11, 12, 3]);
    assert_eq!(lists.by_number(9, false).map(|c| c.id), Some(id(&lists, "Alpha")));
    assert_eq!(lists.by_number(3, true).map(|c| c.id), Some(id(&lists, "Tune & Talk")));
    assert!(lists.by_number(3, false).is_none() && lists.by_number(0, false).is_none());

    // a number that is taken meanwhile is not for the web channel any more
    fs::write(dir.0.join("webchannels.xml"), format!("<webchannels><S id=\"{web}\" num=\"9\"/></webchannels>"))
        .unwrap();
    assert_eq!(lists::load_with(&dir.0, true, &[]).unwrap().channels[&web].number, 14);
    // after a scan nobody has a number, and the web channels wait for the others
    fs::write(dir.0.join("services.xml"), SERVICES.replace("num=\"7\"", "").replace("num=\"3\"", "")).unwrap();
    assert_eq!(lists::load_with(&dir.0, true, &[]).unwrap().channels[&web].number, 3);
}

#[test]
fn services_keep_everything() {
    let (dir, lists, _) = setup("services");
    let mut services = Services::load(&dir.0).unwrap();
    services.save(&dir.0).unwrap();
    assert_eq!(read(&dir, "services.xml"), SERVICES);
    services.set_numbers(&lists);
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    let beta =
        r#"<S i="0001" n="beta" v="65" a="66" p="65" pmt="64" tx="0" t="1" vt="0" s="0" num="4" f="4" later="x"/>"#;
    assert!(text.contains(beta), "{text}");
}

#[test]
fn channels_leave_the_services() {
    let (dir, lists, _) = setup("leave");
    let mut services = Services::load(&dir.0).unwrap();
    let new = id(&lists, "Dora");
    services.each(|id, entry| {
        if id == new {
            entry.set("f", Some("1"));
        }
        true
    });
    assert!(services.no_longer_new(&[new]) && !services.no_longer_new(&[new]));
    services.remove_gone();
    assert!(services.remove(id(&lists, "Dora")) && !services.remove(id(&lists, "Dora")));
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    // with the last channel its satellite goes
    assert!(!text.contains("Gone") && !text.contains("West") && text.contains("Carol"), "{text}");

    services.remove_satellite(192, Some(id(&lists, "Carol")));
    services.save(&dir.0).unwrap();
    let left = lists::load(&dir.0).unwrap();
    let left: Vec<_> = left.channels.values().filter(|c| c.transponder.is_some()).map(|c| c.name.as_str()).collect();
    assert_eq!(left, ["Carol"]);
}

#[test]
fn cable_providers_without_a_position_are_found() {
    let services = r#"<zapit><cable name="A"><TS id="1" on="1" frq="306000" sr="6900000" mod="3" sys="2">
      <S i="1" n="One" t="1"/></TS></cable><cable name="B"><TS id="1" on="1" frq="306000" sr="6900000" mod="3" sys="2">
      <S i="1" n="Two" t="1"/></TS></cable></zapit>"#;
    let dir = Dir::new("edit-cable", &[("services.xml", services)]);
    let lists = lists::load(&dir.0).unwrap();
    let mut services = Services::load(&dir.0).unwrap();
    assert!(services.remove(id(&lists, "Two")));
    services.save(&dir.0).unwrap();
    let left = lists::load(&dir.0).unwrap();
    assert_eq!(left.channels.values().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["One"]);
}

fn found(service: u16, name: &str) -> Found {
    Found { service, name: name.into(), kind: 1, ..Default::default() }
}

/// What a scan of the first transponder brings, at this frequency.
fn scanned(lists: &Lists, mhz: u16, services: Vec<Found>) -> Scanned {
    let mut transponder = lists.transponders.values().find(|t| t.position == 192).unwrap().clone();
    transponder.id = TransponderId::new(mhz, 192, 1, 1);
    let Tuning::Satellite(satellite) = &mut transponder.tuning else { panic!("no satellite") };
    satellite.frequency = u32::from(mhz) * 1000;
    Scanned { transponder, services }
}

fn flag(text: &str, service: &str) -> Option<String> {
    let line = text.lines().find(|line| line.contains(&format!("i=\"{service}\"")))?;
    Some(line.split_once(" f=\"")?.1.split_once('"')?.0.to_owned())
}

/// SCN-08, SCN-13
#[test]
fn a_scanned_transponder() {
    let (dir, lists, _) = setup("scanned");
    let mut services = Services::load(&dir.0).unwrap();
    assert!(services.has_channels(192) && services.has_channels(-300) && !services.has_channels(130));
    let pids = Some(Pids { video: 0x100, audio: 0x101, pcr: 0x100, pmt: 0xff, teletext: 0, format: 6 });
    let new = Found { scrambled: true, kind: 0x19, pids, ..found(0x20, "Fresh & new") };
    let all = vec![found(1, "beta"), Found { kind: 0x19, ..found(2, "Alpha HD") }, found(3, "Gone"), new];
    services.add_scanned("East", &scanned(&lists, 11_000, all), true);
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    let flags = ["0001", "0002", "0003", "0004", "0005", "0020", "000a"].map(|id| flag(&text, id).unwrap());
    assert_eq!(flags, ["4", "4", "4", "2", "2", "1", "4"]);
    // what is not known stays, and new ones look like those of the old program
    assert!(text.contains(r#"num="7" f="4" later="x"/>"#) && text.contains(r#"n="Alpha HD" t="19""#), "{text}");
    let line = r#"<S i="0020" n="Fresh &amp; new" v="100" a="101" p="100" pmt="ff" tx="0" t="19" vt="6" s="1" num="0" f="1"/>"#;
    assert!(text.contains(line), "{text}");

    // a first scan marks nothing as new
    let mut services = Services::load(&dir.0).unwrap();
    let first = Scanned {
        transponder: Transponder { position: 130, ..scanned(&lists, 11_000, vec![]).transponder },
        services: vec![found(1, "One")],
    };
    services.add_scanned("South \"13\"", &first, false);
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    let section = r#"	<sat name="South &quot;13&quot;" position="130" diseqc="-1" uncommited="-1">
		<TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
			<S i="0001" n="One" t="1" s="0" num="0" f="4"/>
"#;
    assert!(text.contains(section), "{text}");
}

#[test]
fn a_transponder_that_moved() {
    let (dir, lists, mut bouquets) = setup("moved");
    let mut services = Services::load(&dir.0).unwrap();
    services.add_scanned("East", &scanned(&lists, 11_002, vec![found(1, "beta"), found(2, "Alpha")]), true);
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    assert!(text.contains(r#"frq="11002000""#) && !text.contains(r#"frq="11000000""#), "{text}");
    assert_eq!([flag(&text, "0001"), flag(&text, "0005")], [Some("4".into()), Some("2".into())]);

    let lists = lists::load(&dir.0).unwrap();
    bouquets.provide(&[("zeta".into(), vec![id(&lists, "beta"), id(&lists, "Alpha")])], &lists);
    let zeta = bouquets.find("zeta").unwrap();
    assert_eq!(tv(&bouquets, zeta, &lists), ["beta", "First <1>"]);
    bouquets.save(&dir.0, &lists).unwrap();
    assert_eq!(read(&dir, "bouquets.xml").matches(r#"<S i="1""#).count(), 1);
}

#[test]
fn a_transponder_that_was_there_twice() {
    let services = r#"<zapit><sat name="East" position="192">
      <TS id="1" on="1" frq="11000000" sr="22000000" fec="3" pol="0" sys="0"><S i="1" n="One" t="1" num="5" f="4"/></TS>
      <TS id="1" on="1" frq="11002000" sr="22000000" fec="3" pol="0" sys="1" pli="5"><S i="2" n="Two" t="1" num="6"/></TS>
    </sat></zapit>"#;
    let dir = Dir::new("edit-twice", &[("services.xml", services)]);
    let lists = lists::load(&dir.0).unwrap();
    let mut services = Services::load(&dir.0).unwrap();
    services.add_scanned("East", &scanned(&lists, 11_000, vec![found(1, "One"), found(2, "Two")]), true);
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    assert_eq!((text.matches("<TS").count(), text.matches(r#"i="2""#).count()), (1, 1), "{text}");
    assert!(text.contains(r#"num="6" f="4" s="0""#), "{text}");
}

#[test]
fn cable_and_terrestrial_go_by_name() {
    let services = r#"<zapit><cable name="Net" position="3850"></cable></zapit>"#;
    let dir = Dir::new("edit-sections", &[("services.xml", services)]);
    let mut services = Services::load(&dir.0).unwrap();
    assert_eq!(services.position(Kind::Cable, "Net"), Some(3850));
    assert_eq!((services.position(Kind::Cable, "Other"), services.position(Kind::Terrestrial, "Net")), (None, None));
    let cable = Cable { frequency: 346_000, symbol_rate: 6_900_000, modulation: 3, fec: 9, inversion: 2 };
    let antenna = Terrestrial {
        second: true,
        frequency: 490_000,
        bandwidth: 0,
        modulation: 6,
        transmission: 2,
        fec_high: 9,
        fec_low: 9,
        guard: 4,
        hierarchy: 4,
        inversion: 2,
        stream: 1,
    };
    for (name, position, tuning) in [("Net", 3850, Tuning::Cable(cable)), ("Air", 0xe11, Tuning::Terrestrial(antenna))]
    {
        let transponder = Transponder { id: TransponderId::new(tuning.freq_id(), position, 2, 1), position, tuning };
        services.add_scanned(name, &Scanned { transponder, services: vec![found(1, name)] }, false);
    }
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    for line in [
        r#"<TS id="0001" on="0002" frq="346000" inv="2" sr="6900000" fec="9" mod="3" sys="2">"#,
        r#"<terrestrial name="Air" position="3601">"#,
        r#"frq="490000000" inv="2" bw="0" hp="9" lp="9" con="6" tm="2" gi="4" hi="4" pli="1" sys="5">"#,
    ] {
        assert!(text.contains(line), "{text}");
    }
    // and is read back as it was
    let lists = lists::load(&dir.0).unwrap();
    assert_eq!(lists.transponders.values().map(|t| t.position).collect::<Vec<_>>(), [0xe11, 3850]);
}

/// SVC-09
#[test]
fn the_running_transponder() {
    let (dir, lists, _) = setup("running");
    let transponder = lists.channels[&id(&lists, "beta")].transponder.unwrap();
    let mut services = Services::load(&dir.0).unwrap();
    let mut now = vec![found(1, "beta"), found(2, "Alpha"), found(4, "Tune & Talk"), found(5, "Carol")];
    // the third is gone already, and the other flag alone is no difference
    assert!(!services.follow(transponder, &now) && !services.follow(TransponderId(1), &now));
    now[0].name = "Beta 2".into();
    now.remove(3);
    now.extend([found(3, "Gone"), found(6, "Six")]);
    assert!(services.follow(transponder, &now));
    assert!(!services.follow(transponder, &now));
    services.save(&dir.0).unwrap();
    let text = read(&dir, "services.xml");
    let flags = ["0001", "0002", "0003", "0004", "0005", "0006"].map(|id| flag(&text, id).unwrap());
    assert_eq!(flags, ["4", "1", "4", "4", "2", "1"]);
    assert!(text.contains("Beta 2"));
}

/// BOU-13
#[test]
fn bouquets_of_providers() {
    let (dir, lists, bouquets) = setup("provided");
    let ids = ["Carol", "Tune & Talk", "beta"].map(|name| id(&lists, name)).to_vec();
    let made = [("zeta".to_owned(), ids.clone()), ("Newer".to_owned(), ids), ("None".to_owned(), vec![])];

    let mut updated = bouquets.clone();
    updated.provide(&made, &lists);
    let (_, updated) = again(&dir, &lists, &updated);
    assert_eq!(names(&updated), ["Mine", "Empty", "Acme", "Newer", "zeta"]);
    // nothing is taken out, and the flags stay
    assert_eq!(tv(&updated, 4, &lists), ["beta", "Carol", "First <1>"]);
    assert!(updated.iter().nth(4).unwrap().scanned && updated.iter().nth(2).unwrap().hidden);
    assert_eq!((tv(&updated, 3, &lists).len(), updated.channels(3, &lists, true).len()), (2, 1));

    let mut other = bouquets.clone();
    other.clear_provided(Some(-300));
    assert_eq!(other.len(), 4);
    other.clear_provided(Some(192));
    assert_eq!(names(&other), ["Mine", "Empty"]);
    let mut all = bouquets;
    all.clear_provided(None);
    assert_eq!(names(&all), ["Mine", "Empty"]);
}

/// SCN-14
#[test]
fn the_bouquet_of_a_network() {
    let (dir, lists, mut bouquets) = setup("network");
    let ids = ["Carol", "Alpha", "Tune & Talk"].map(|name| id(&lists, name));
    bouquets.number("Net", &ids, &lists);
    let (lists, mut bouquets) = again(&dir, &lists, &bouquets);
    assert_eq!(names(&bouquets)[..2], ["Net", "Mine"]);
    assert_eq!(tv(&bouquets, 0, &lists), ["Carol", "First <1>"]);
    assert_eq!(bouquets.channels(0, &lists, true).len(), 1);
    // the second time it stays where it is, with what was added, which goes to the end
    bouquets.shift(0, 1);
    bouquets.add_channel(1, id(&lists, "Dora"), &lists);
    bouquets.number("Net", &[ids[1], ids[0]], &lists);
    assert_eq!(names(&bouquets)[..2], ["Mine", "Net"]);
    assert_eq!(tv(&bouquets, 1, &lists), ["First <1>", "Carol", "Dora"]);

    let mut services = Services::load(&dir.0).unwrap();
    services.reset_numbers();
    services.give_numbers(&[(ids[0], 12)].into());
    services.save(&dir.0).unwrap();
    let kept = lists::load_with(&dir.0, true, &[]).unwrap();
    assert_eq!(kept.channels[&ids[0]].number, 12);
}
