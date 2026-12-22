use super::*;
use crate::fake::{Dir, Sent, Sky, pat, pmt, sdt};
use nn_dvb::lists;

const STORED: &str = r#"<zapit api="4">
	<sat name="East" position="192">
		<TS id="0001" on="0001" frq="11000000" inv="2" sr="22000000" fec="3" pol="0" mod="0" sys="0">
			<S i="0001" n="One" t="1" s="1" num="3" f="4"/>
			<S i="0002" n="Two" t="1" s="0" num="4" f="4"/>
			<S i="0003" n="Data" t="c" s="0" num="0" f="4"/>
		</TS>
	</sat>
</zapit>
"#;

/// SVC-09
#[test]
fn changes_of_the_running_transponder() {
    let dir = Dir::new(&[("services.xml", STORED)]);
    let lists = lists::load(&dir.0).unwrap();
    let transponder = *lists.transponders.keys().next().unwrap();
    let check = |services: &[_]| {
        let sections = vec![
            (0x11, sdt(1, 1, (0, 0), services)),
            (0, pat(1, &[(4, 0x100)])),
            (0x100, pmt(4, 0x200, true, &[(2, 0x200)])),
        ];
        let mut sky = Sky { tuned: Some(0), sent: vec![Sent { sections, ..Default::default() }], ..Default::default() };
        let lists = lists::load(&dir.0).unwrap();
        let (encodings, options) = (Encodings::default(), Options::default());
        check(&dir.0, &lists, transponder, &mut sky, &encodings, &options, &Cancel::new().unwrap()).unwrap()
    };
    // scrambled alone is no change, and data services are not looked at
    assert!(!check(&[(1, 1, false, "", "One"), (2, 1, false, "", "Two"), (9, 0xc, false, "", "Nine")]));
    assert_eq!(dir.read("services.xml"), STORED);

    assert!(check(&[(1, 1, false, "", "One"), (4, 0x19, false, "", "Four")]));
    let text = dir.read("services.xml");
    for line in [
        r#"n="Two" t="1" s="0" num="4" f="2""#,
        r#"n="Four" t="19" s="1" num="0" f="1""#,
        r#"n="Data" t="c" s="0" num="0" f="4""#,
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let mut lists = lists;
    lists.transponders.clear();
    let mut sky = Sky::default();
    let cancel = Cancel::new().unwrap();
    let found =
        super::check(&dir.0, &lists, transponder, &mut sky, &Encodings::default(), &Options::default(), &cancel);
    assert!(!found.unwrap());
}

#[test]
fn once_an_hour() {
    let mut schedule = Schedule::default();
    let (one, two) = (TransponderId(1), TransponderId(2));
    let at = Duration::from_secs;
    assert_eq!(schedule.due(one, at(5)), Some(at(3)));
    schedule.done(one, at(5));
    assert_eq!((schedule.due(one, at(3604)), schedule.due(two, at(9))), (None, Some(at(3))));
    assert_eq!(schedule.due(one, at(3605)), Some(at(3)));
}
