use super::*;
use crate::lists::tests::Dir;
use std::fs;

const FIRST: TunerId = TunerId { adapter: 0, number: 0 };
const SECOND: TunerId = TunerId { adapter: 0, number: 1 };

fn both() -> [(TunerId, Deliveries); 2] {
    [(FIRST, Deliveries::SATELLITE), (SECOND, Deliveries::SATELLITE)]
}

#[test]
fn config_keys_old_and_new() {
    let text = b"fe0_position_192=192,-1,-1,-1,0,0,9000,10000,11000,1,0,1\n\
                fe0_position_130=130,1,2,3,4,1,5150,5150,0,1,1,1\n\
                fe0_0_position_192=192,-1,-1,-1,0,0,9750,10750,11800,1,0,1\n\
                fe0_0_position_-300=short,1\n\
                fe1_diseqcType=3\n\
                fe1_mode=0\nfe0_1_mode=3\nfe0_1_master=0\n";
    let file = KeyValues::parse(text);
    let config = FrontendConfig::read(&file, FIRST);
    assert_eq!((config.mode, config.diseqc, config.motor_speed), (Mode::Own, Diseqc::None, 18));
    assert_eq!(config.satellites[&192].lnb, Lnb { low: 9750, high: 10750, switch: 11800 });
    let full = config.satellites[&130];
    assert_eq!(full.lnb, Lnb { low: 5150, high: 5150, switch: 0 });
    assert_eq!((full.input, full.committed, full.uncommitted, full.motor), (Some(1), Some(2), Some(3), 4));
    assert!(full.usals && full.configured);
    assert_eq!(full.to_text(130), "130,1,2,3,4,1,5150,5150,0,1,1,1");
    assert_eq!(config.satellites.len(), 2);
    let second = FrontendConfig::read(&file, SECOND);
    assert_eq!((second.diseqc, second.mode), (Diseqc::V1_0, Mode::Loop(0)));
}

#[test]
fn numbers_as_the_old_program_reads_them() {
    assert_eq!([" 12x", "-7", "+3", "", "x", "99999999999"].map(integer), [12, -7, 3, 0, 0, i32::MAX]);
}

#[test]
fn universal_lnb() {
    let lnb = Lnb::default();
    assert_eq!(lnb.convert(11_494_000), (1_744_000, false));
    assert_eq!(lnb.convert(11_700_000), (1_100_000, true));
    // C band: the oscillator is above the signal
    assert_eq!(Lnb { low: 5150, high: 5150, switch: 0 }.convert(3_700_000), (1_450_000, true));
}

#[test]
fn links_take_over_what_the_master_has() {
    let text = "fe0_mode=2\nfe0_diseqcType=3\nfe0_highVoltage=1\nfe0_position_192=192,2,0,0,0,0,9750,10600,11700,0,0,1\n\
                fe1_mode=4\nfe1_master=0\nfe1_diseqcType=7\n";
    let dir = Dir::new("links", &[("frontend.conf", text)]);
    let mut tuners = Tuners::load(&dir.0, &both()).unwrap();
    let twin = &tuners.list[1].config;
    // a twin may still have a slot of its own on a shared cable, one that is looped through not
    assert_eq!((twin.diseqc, twin.high_voltage), (Diseqc::Unicable, true));
    assert_eq!(twin.satellites, tuners.list[0].config.satellites);
    tuners.list[1].config.mode = Mode::Loop(0);
    tuners.follow_masters();
    assert_eq!(tuners.list[1].config.diseqc, Diseqc::V1_0);
    assert_eq!((tuners.enabled(), tuners.pip_demux(8)), (2, Some(3)));
    tuners.list[0].config.mode = Mode::Unused;
    assert_eq!((tuners.enabled(), tuners.pip_demux(8), tuners.pip_demux(1)), (1, Some(1), None));
}

#[test]
fn who_can_receive() {
    let satellites = BTreeMap::from([
        (192, SatelliteSetup { configured: true, ..Default::default() }),
        (130, SatelliteSetup::default()),
    ]);
    let config = FrontendConfig { satellites, ..Default::default() };
    let mut tuner = Tuner { id: FIRST, deliveries: Deliveries::SATELLITE, config };
    assert!(tuner.can_receive(Delivery::Dvbs2, 192));
    assert!(!tuner.can_receive(Delivery::Dvbs2, 130) && !tuner.can_receive(Delivery::Dvbs2, 282));
    assert!(!tuner.can_receive(Delivery::Cable, 0xf01));
    tuner.deliveries = [Delivery::Dvbs, Delivery::Cable, Delivery::Terrestrial].into_iter().collect();
    assert!(tuner.can_receive(Delivery::Cable, 0xf01) && tuner.can_receive(Delivery::Terrestrial, 0xe11));
    assert!(!tuner.can_receive(Delivery::Terrestrial2, 0xe11));
    tuner.config.only = 1;
    assert!(tuner.can_receive(Delivery::Cable, 0xf01) && !tuner.can_receive(Delivery::Dvbs, 192));
}

#[test]
fn saving_keeps_what_nobody_knows() {
    let text =
        "fe0_0_position_192=192,-1,-1,-1,0,0,9750,10600,11700,0,0,1\nfe0_0_satellites=192\nfuture=1\nfe0_0_new=x\n";
    let dir = Dir::new("save", &[("frontend.conf", text)]);
    let mut tuners = Tuners::load(&dir.0, &both()).unwrap();
    tuners.get_mut(FIRST).unwrap().config.rotor_position = -300;
    tuners.get_mut(SECOND).unwrap().config.mode = Mode::Twin(0);
    assert!(tuners.save(&dir.0, &[]).unwrap());
    let file = read(&dir.0).unwrap().unwrap();
    assert_eq!((file.get("future"), file.get("fe0_0_new")), (Some("1"), Some("x")));
    for prefix in ["fe0_", "fe0_0_"] {
        let get = |name: &str| file.get(&format!("{prefix}{name}"));
        assert_eq!(
            (get("lastSatellitePosition"), get("satellites"), get("mode")),
            (Some("-300"), Some("192"), Some("1"))
        );
        assert_eq!(get("position_192"), Some("192,-1,-1,-1,0,0,9750,10600,11700,0,0,1"));
    }
    assert_eq!((file.get("fe0_1_mode"), file.get("fe1_master")), (Some("4"), Some("0")));
    assert_eq!(Tuners::load(&dir.0, &both()).unwrap(), tuners);
}

#[test]
fn a_fault_does_not_cost_the_settings() {
    let text = "fe0_1_mode=1\nfe0_0_position_192=192,-1,-1,-1,0,0,9750,10600,11700,0,0,1\nfe0_0_satellites=192\n";
    let dir = Dir::new("fault", &[("frontend.conf", text)]);
    let kept = || fs::read_to_string(dir.0.join("frontend.conf")).unwrap() == text;
    // the second tuner is gone
    let tuners = Tuners::load(&dir.0, &both()[..1]).unwrap();
    assert!(!tuners.save(&dir.0, &[]).unwrap() && kept());
    assert!(!Tuners::default().save(&dir.0, &[]).unwrap() && kept());
    // held by somebody else, its settings stay
    assert!(tuners.save(&dir.0, &[SECOND]).unwrap() && !kept());
    assert_eq!(read(&dir.0).unwrap().unwrap().get("fe0_1_mode"), Some("1"));
    // no satellite left
    let mut tuners = Tuners::load(&dir.0, &both()).unwrap();
    tuners.list[0].config.satellites.get_mut(&192).unwrap().configured = false;
    assert!(!tuners.save(&dir.0, &[]).unwrap());
}

#[test]
fn a_new_file_is_written() {
    let dir = Dir::new("new-conf", &[]);
    let tuners = Tuners::load(&dir.0, &both()).unwrap();
    assert!(!tuners.list[0].can_receive(Delivery::Dvbs, 192));
    assert!(tuners.save(&dir.0, &[]).unwrap());
    assert_eq!(Tuners::load(&dir.0, &both()).unwrap(), tuners);
}
