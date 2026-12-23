use super::*;
use crate::tuners::{Deliveries, SatelliteSetup};

const fn id(number: u32) -> TunerId {
    TunerId { adapter: 0, number }
}

/// Tuners with two satellites at each that is not linked.
fn tuners(modes: &[Mode]) -> Tuners {
    let setup = SatelliteSetup { configured: true, ..Default::default() };
    let tuner = |(number, &mode): (usize, &Mode)| Tuner {
        id: id(number as u32),
        deliveries: Deliveries::SATELLITE,
        config: FrontendConfig { mode, satellites: [(192, setup), (130, setup)].into(), ..Default::default() },
    };
    Tuners { list: modes.iter().enumerate().map(tuner).collect(), one_channel_each: false }
}

/// A channel on the transponder with this frequency in MHz; odd ones are vertical.
fn on(mhz: u16, position: i16) -> Demand {
    Demand {
        channel: ChannelId::new(1, 1, 1, position, mhz),
        transponder: TransponderId::new(mhz, position, 1, 1),
        position,
        delivery: Delivery::Dvbs2,
        frequency: u32::from(mhz) * 1000,
        vertical: mhz % 2 == 1,
    }
}

fn east(mhz: u16) -> Demand {
    on(mhz, 192)
}

fn task(kind: Use, number: u32, demand: Demand) -> Task {
    Task { kind, tuner: id(number), demand }
}

fn granted(number: u32, alone: bool, ends: &[Task]) -> Result<Grant, Refusal> {
    Ok(Grant { tuner: id(number), alone, ends: ends.to_vec() })
}

const LOW: u16 = 11_000;
const LOW_VERTICAL: u16 = 11_001;
const LOW_TOO: u16 = 11_002;
const HIGH: u16 = 12_000;

/// TUN-02
#[test]
fn the_order_in_which_tuners_are_given() {
    let tuners = tuners(&[Mode::Own, Mode::Own, Mode::Own]);
    let now = [task(Use::Live, 1, east(LOW)), task(Use::Recording, 0, east(LOW)), task(Use::Stream, 2, east(HIGH))];
    // on the transponder: live before any other
    assert_eq!(tuners.choose(&east(LOW), Use::Recording, &now), granted(1, false, &[]));
    assert_eq!(tuners.choose(&east(LOW), Use::Stream, &now[1..]), granted(0, false, &[]));
    assert_eq!(tuners.choose(&east(HIGH), Use::Pip, &now), granted(2, false, &[]));
    // the first free one
    assert_eq!(tuners.choose(&east(HIGH), Use::Pip, &now[..1]), granted(0, true, &[]));
    // live stays where it is on the same transponder, else its tuner counts as free
    assert_eq!(tuners.choose(&east(LOW), Use::Live, &now[..1]), granted(1, true, &[]));
    assert_eq!(tuners.choose(&east(LOW_TOO), Use::Live, &now), granted(1, true, &[]));
}

#[test]
fn only_what_is_set_up() {
    let mut tuners = tuners(&[Mode::Unused, Mode::Own]);
    assert_eq!(tuners.choose(&on(LOW, 282), Use::Live, &[]), Err(Refusal::NotReceivable));
    assert_eq!(tuners.choose(&east(LOW), Use::Live, &[]), granted(1, true, &[]));
    tuners.list[1].config.mode = Mode::Loop(0);
    // its master is not one
    assert_eq!(tuners.choose(&east(LOW), Use::Live, &[]), Err(Refusal::NotReceivable));
    assert!(!tuners.fit(&[east(LOW)]) && tuners.fit(&[]));
}

/// ZAP-05, REC-03, REC-04, REC-06, STR-03, STR-04, SCE-04
#[test]
fn who_gives_way() {
    let one = tuners(&[Mode::Own]);
    let ask = |kind, by| {
        let now = [task(by, 0, east(LOW))];
        match one.choose(&east(HIGH), kind, &now) {
            Ok(grant) => {
                assert!(grant.alone && grant.ends.iter().all(|end| *end == now[0]));
                true
            }
            Err(refusal) => {
                assert_eq!(refusal, Refusal::Busy);
                false
            }
        }
    };
    let all = [Use::Live, Use::Recording, Use::Stream, Use::Pip, Use::Guide, Use::Web, Use::Timeshift];
    let gives_way = |kind| all.map(|by| ask(kind, by));
    assert_eq!(gives_way(Use::Live), [true, false, false, true, true, true, true]);
    assert_eq!(gives_way(Use::Recording), [true, false, true, true, true, true, true]);
    assert_eq!(gives_way(Use::Stream), [false, false, false, true, true, true, true]);
    assert_eq!(gives_way(Use::Pip), [false, false, false, true, true, true, false]);
    assert_eq!(gives_way(Use::Guide), [false, false, false, false, true, false, false]);
    assert_eq!(gives_way(Use::Web), [false, false, false, false, true, false, false]);
    assert_eq!(gives_way(Use::Timeshift), [false, false, false, false, true, true, true]);
}

#[test]
fn the_least_important_one_ends() {
    let tuners = tuners(&[Mode::Own, Mode::Own, Mode::Own]);
    let now = [task(Use::Live, 0, east(LOW)), task(Use::Stream, 1, east(HIGH)), task(Use::Pip, 2, east(LOW_TOO))];
    assert_eq!(tuners.choose(&east(LOW_VERTICAL), Use::Recording, &now), granted(2, true, &now[2..]));
    let now = [now[0], now[1], task(Use::Recording, 2, east(LOW_TOO))];
    assert_eq!(tuners.choose(&east(LOW_VERTICAL), Use::Recording, &now), granted(0, true, &now[..1]));
    // one that ends too many is not taken either
    let two = super::tests::tuners(&[Mode::Own; 2]);
    let now = [task(Use::Pip, 0, east(LOW)), task(Use::Guide, 0, east(LOW)), task(Use::Pip, 1, east(LOW_TOO))];
    assert_eq!(two.choose(&east(HIGH), Use::Recording, &now), granted(1, true, &now[2..]));
}

/// TUN-03
#[test]
fn looped_tuners_share_polarisation_and_band() {
    let tuners = tuners(&[Mode::Master, Mode::Loop(0)]);
    let recording = [task(Use::Recording, 0, east(LOW))];
    assert_eq!(tuners.choose(&east(LOW_TOO), Use::Live, &recording), granted(1, true, &[]));
    for other in [east(LOW_VERTICAL), east(HIGH), on(LOW_TOO, 130)] {
        assert_eq!(tuners.choose(&other, Use::Live, &recording), Err(Refusal::Busy));
    }
    // the other way round as well
    let second = [task(Use::Recording, 1, east(LOW))];
    assert_eq!(tuners.choose(&east(HIGH), Use::Live, &second), Err(Refusal::Busy));
    // live on the first cannot stay when a recording on the second needs the other band
    let live = [task(Use::Live, 0, east(LOW))];
    let grant = tuners.choose(&east(HIGH), Use::Recording, &live).unwrap();
    assert_eq!(grant, Grant { tuner: id(0), alone: true, ends: live.to_vec() });
    assert_eq!(tuners.choose(&east(LOW_TOO), Use::Recording, &live), granted(1, true, &[]));
}

#[test]
fn the_band_is_that_of_the_lnb_in_use() {
    let mut tuners = tuners(&[Mode::Master, Mode::Loop(0)]);
    // both below the border of a universal LNB, but not of this one
    tuners.list[0].config.satellites.get_mut(&192).unwrap().lnb.switch = 11_001;
    assert!(!tuners.fit(&[east(LOW), east(LOW_TOO)]));
    assert!(tuners.fit(&[on(LOW, 130), on(LOW_TOO, 130)]));
}

#[test]
fn twins_are_free_of_that() {
    let tuners = tuners(&[Mode::Master, Mode::Twin(0), Mode::Loop(0)]);
    let live = [task(Use::Live, 0, east(LOW))];
    // the shared cable first, as long as it can serve
    assert_eq!(tuners.choose(&east(LOW_TOO), Use::Recording, &live), granted(2, true, &[]));
    assert_eq!(tuners.choose(&on(HIGH, 130), Use::Recording, &live), granted(1, true, &[]));
}

/// TUN-04
#[test]
fn a_rotor_points_at_one_satellite() {
    let mut tuners = tuners(&[Mode::Master, Mode::Twin(0)]);
    tuners.list[0].config.satellites.get_mut(&130).unwrap().motor = 2;
    let recording = [task(Use::Recording, 1, east(LOW))];
    assert_eq!(tuners.choose(&on(LOW, 130), Use::Live, &recording), Err(Refusal::Busy));
    assert_eq!(tuners.choose(&east(HIGH), Use::Live, &recording), granted(0, true, &[]));
    assert!(tuners.fit(&[east(LOW), east(HIGH)]) && !tuners.fit(&[east(LOW), on(LOW, 130)]));
}

/// TUN-05
#[test]
fn sets_of_channels() {
    let own = tuners(&[Mode::Own, Mode::Own]);
    assert!(own.fit(&[east(LOW), on(HIGH, 130), east(LOW)]));
    assert!(!own.fit(&[east(LOW), on(HIGH, 130), east(HIGH)]));
    let looped = tuners(&[Mode::Master, Mode::Loop(0)]);
    assert!(looped.fit(&[east(LOW), east(LOW_TOO)]) && !looped.fit(&[east(LOW), east(HIGH)]));
    // needs a second thought: the first pair has to share the loop
    let mixed = tuners(&[Mode::Master, Mode::Loop(0), Mode::Twin(0)]);
    assert!(mixed.fit(&[east(HIGH), east(LOW), east(LOW_TOO)]));
    assert!(!mixed.fit(&[east(HIGH), east(LOW), east(LOW_VERTICAL)]));
    // a tuner that lacks a satellite takes what is left for it
    let mut poorer = tuners(&[Mode::Own, Mode::Own]);
    poorer.list[1].config.satellites.remove(&130);
    assert!(poorer.fit(&[east(LOW), on(LOW, 130)]) && !poorer.fit(&[on(HIGH, 130), on(LOW, 130)]));
}

#[test]
fn one_channel_for_each_tuner() {
    let mut tuners = tuners(&[Mode::Own, Mode::Own]);
    tuners.one_channel_each = true;
    let other = Demand { channel: ChannelId(7), ..east(LOW) };
    let live = [task(Use::Live, 0, east(LOW))];
    assert_eq!(tuners.choose(&other, Use::Recording, &live), granted(1, true, &[]));
    assert_eq!(tuners.choose(&east(LOW), Use::Recording, &live), granted(0, false, &[]));
    assert!(!tuners.fit(&[east(LOW), other, Demand { channel: ChannelId(8), ..east(LOW) }]));
}
