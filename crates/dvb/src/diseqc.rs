//! What goes up the antenna cable besides the tuning itself: commands to switches, shared cables and motors.
//! Only the sequences; the frontend sends them. Times are those of the old program.

use crate::options::Site;
use crate::sys::{Tone, Voltage};
use crate::tuners::{Diseqc, FrontendConfig, SatelliteSetup};
use crate::{Error, Result};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Then wait so many ms, unless it was on it already.
    Tone(Tone, u64),
    Voltage(Voltage, u64),
    /// Then wait so many ms in any case.
    Send(Message, u64),
    /// The mini switch: its second input or its first.
    Burst(bool),
    Wait(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Message {
    bytes: [u8; 6],
    length: usize,
}

impl Message {
    fn new<const N: usize>(message: [u8; N]) -> Self {
        let mut bytes = [0; 6];
        bytes[..N].copy_from_slice(&message);
        Self { bytes, length: N }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }

    /// The message of a tuner with a PIN: another command and the PIN at the end.
    fn with_pin(mut self, at: usize, command: u8, pin: u8) -> Self {
        if pin != 0 {
            self.bytes[at] = command;
            self.bytes[self.length] = pin;
            self.length += 1;
        }
        self
    }
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02x?}", self.bytes())
    }
}

/// What a transponder needs from the LNB.
#[derive(Clone, Copy, Debug)]
pub struct Wanted {
    /// In kHz, as sent by the satellite.
    pub frequency: u32,
    /// In kHz, as it leaves the LNB.
    pub intermediate: u32,
    pub vertical: bool,
    pub high: bool,
}

impl Wanted {
    pub fn voltage(&self) -> Voltage {
        if self.vertical { Voltage::V13 } else { Voltage::V18 }
    }

    fn tone(&self) -> Tone {
        if self.high { Tone::On } else { Tone::Off }
    }

    /// The input of a committed switch, with band and polarisation, which it switches as well.
    fn port(&self, input: u8) -> u8 {
        0xf0 | input << 2 & 0x0f | u8::from(!self.vertical) << 1 | u8::from(self.high)
    }
}

/// Wakes up what hangs on the cable; before the first use of the tuner.
pub fn power_on(diseqc: Diseqc) -> Vec<Step> {
    let mut steps = vec![Step::Voltage(Voltage::V13, 100), Step::Tone(Tone::Off, 20)];
    if diseqc != Diseqc::None && !diseqc.is_unicable() {
        let to_all = |command| Message::new([0xe0, 0, command]);
        steps.extend([Step::Send(to_all(0), 40), Step::Send(to_all(3), 100), Step::Tone(Tone::On, 50)]);
    }
    steps
}

/// Before the tuner lets go of the cable. On a shared one its slot is given up.
pub fn standby(config: &FrontendConfig) -> Vec<Step> {
    let slot = config.unicable.slot;
    let shared = |message| {
        vec![Step::Voltage(Voltage::V18, 0), Step::Wait(15), Step::Send(message, 100), Step::Voltage(Voltage::V13, 0)]
    };
    match config.diseqc {
        Diseqc::None | Diseqc::Mini => vec![],
        Diseqc::Unicable => shared(Message::new([0xe0, 0x10, 0x5a, (slot & 7) << 5, 0])),
        Diseqc::Unicable2 => shared(Message::new([0x70, (slot & 0x1f) << 3, 0, 0])),
        _ => vec![Step::Send(Message::new([0xe0, 0, 2]), 100)],
    }
}

/// Selects the input the satellite is on. Nothing for a shared cable, where the tuning command does that.
pub fn switch(config: &FrontendConfig, satellite: &SatelliteSetup, wanted: Wanted) -> Vec<Step> {
    let mut steps = Vec::new();
    let quiet = [Step::Tone(Tone::Off, 20), Step::Voltage(wanted.voltage(), 100)];
    match config.diseqc {
        Diseqc::None | Diseqc::Unicable | Diseqc::Unicable2 => {}
        Diseqc::V1_1 | Diseqc::Advanced => {
            let committed = satellite.committed.map(|input| {
                [quiet[0], quiet[1], Step::Send(Message::new([0xe0, 0x10, 0x38, wanted.port(input)]), 100)]
            });
            let uncommitted = satellite
                .uncommitted
                .map(|input| [quiet[0], Step::Send(Message::new([0xe0, 0x10, 0x39, 0xf0 | input & 0x0f]), 125)]);
            let (committed, uncommitted) = (committed.into_iter().flatten(), uncommitted.into_iter().flatten());
            if config.committed_first {
                steps.extend(committed.chain(uncommitted));
            } else {
                steps.extend(uncommitted.chain(committed));
            }
        }
        kind @ (Diseqc::Mini | Diseqc::Smatv | Diseqc::V1_0 | Diseqc::V1_2) => {
            let Some(input) = satellite.input else { return steps };
            steps.extend(quiet);
            for again in 0..=config.repeats {
                if matches!(kind, Diseqc::V1_0 | Diseqc::V1_2) {
                    let framing = if again == 0 { 0xe0 } else { 0xe1 };
                    steps.push(Step::Send(Message::new([framing, 0x10, 0x38, wanted.port(input)]), 100));
                }
                steps.push(Step::Wait(50));
            }
            match kind {
                // after all commands: a mini switch comes behind the other equipment
                Diseqc::Mini => steps.extend([Step::Burst(input & 1 == 1), Step::Wait(1)]),
                Diseqc::Smatv => steps.push(Step::Send(remote_tuning(wanted.frequency), 15)),
                _ => {}
            }
            steps.push(Step::Wait(50));
        }
    }
    steps
}

/// The frequency in decimal digits, two in a byte, the first for 10 GHz.
fn remote_tuning(frequency: u32) -> Message {
    let digits = |unit: u32| ((frequency / unit / 10 % 10) * 16 + frequency / unit % 10) as u8;
    Message::new([0xe0, 0x71, 0x58, digits(1_000_000), digits(10_000), digits(100)])
}

/// Sets polarisation and band. On a shared cable both are in the command instead, and the high voltage only
/// marks it. Also the frequency in kHz the tuner has to go to.
pub fn select(config: &FrontendConfig, satellite: &SatelliteSetup, wanted: Wanted) -> Result<(Vec<Step>, u32)> {
    let (message, frequency) = match config.diseqc {
        Diseqc::Unicable => en50494(config, satellite, wanted)?,
        Diseqc::Unicable2 => en50607(config, satellite, wanted)?,
        // the tone rides on the voltage, so it is off while that changes
        _ => {
            let steps =
                vec![Step::Tone(Tone::Off, 20), Step::Voltage(wanted.voltage(), 100), Step::Tone(wanted.tone(), 15)];
            return Ok((steps, wanted.intermediate));
        }
    };
    let steps = vec![
        Step::Tone(Tone::Off, 0),
        // more than 4 ms and less than 22 by the standard
        Step::Voltage(Voltage::V18, 0),
        Step::Wait(20),
        Step::Send(message, 120),
        // any other tuner on the cable has to wait until this is low again
        Step::Voltage(Voltage::V13, 0),
    ];
    Ok((steps, frequency))
}

const NO_SLOT: Error = Error::Unsupported("slot of the shared cable");
const OUT_OF_RANGE: Error = Error::Unsupported("frequency for the shared cable");

fn en50494(config: &FrontendConfig, satellite: &SatelliteSetup, wanted: Wanted) -> Result<(Message, u32)> {
    let slot = Some(config.unicable.slot).filter(|&slot| slot < 8).ok_or(NO_SLOT)?;
    let steps = (wanted.intermediate / 1000 + config.unicable.frequency + 2) / 4;
    let word = steps.checked_sub(350).filter(|&word| word < 1 << 10).ok_or(OUT_OF_RANGE)?;
    // without an input the old program takes the second bank here and the last one below, so a set-up relies on it
    let bank = u8::from(satellite.input != Some(0));
    let high = slot << 5 | bank << 4 | u8::from(!wanted.vertical) << 3 | u8::from(wanted.high) << 2 | (word >> 8) as u8;
    let message = Message::new([0xe0, 0x10, 0x5a, high, word as u8]).with_pin(2, 0x5c, config.unicable.pin);
    // the converter goes in steps of 4 MHz, the tuner makes up for the rest
    Ok((message, (steps * 4000).checked_sub(wanted.intermediate).ok_or(OUT_OF_RANGE)?))
}

fn en50607(config: &FrontendConfig, satellite: &SatelliteSetup, wanted: Wanted) -> Result<(Message, u32)> {
    let slot = Some(config.unicable.slot).filter(|&slot| slot < 32).ok_or(NO_SLOT)?;
    let word = (wanted.intermediate / 1000).checked_sub(100).filter(|&word| word < 1 << 11).ok_or(OUT_OF_RANGE)?;
    let bank = satellite.input.unwrap_or(3) & 3;
    let source = bank << 2 | u8::from(!wanted.vertical) << 1 | u8::from(wanted.high);
    let message = Message::new([0x70, slot << 3 | (word >> 8) as u8, word as u8, source]);
    Ok((message.with_pin(0, 0x71, config.unicable.pin), config.unicable.frequency * 1000))
}

/// Turns the dish; None if there is no motor or it stands there. With the time it takes.
pub fn turn(config: &FrontendConfig, from: i16, to: i16) -> Option<(Vec<Step>, Duration)> {
    // the one that is linked looks at the same dish, which its master turns
    if config.mode.is_linked() || from == to {
        return None;
    }
    let satellite = config.satellites.get(&to)?;
    let high = Step::Voltage(Voltage::V18, 100);
    let mut steps;
    let message;
    if satellite.usals || config.usals {
        let [first, second] = usals(to, config.site).to_be_bytes();
        message = Message::new([0xe0, 0x31, 0x6e, first, second]);
        steps = if config.high_voltage { vec![high] } else { vec![] };
        steps.push(Step::Tone(Tone::Off, 15));
    } else if satellite.motor != 0 {
        message = Message::new([0xe0, 0x31, 0x6b, satellite.motor]);
        let voltage = if config.high_voltage { Voltage::V18 } else { Voltage::V13 };
        steps = vec![Step::Tone(Tone::Off, 25), Step::Voltage(voltage, 15)];
    } else {
        return None;
    }
    steps.extend((0..=config.site.repeats).map(|_| Step::Send(message, 50)));
    let time = u32::from(from.abs_diff(to)).checked_div(config.motor_speed).map_or(0, |seconds| seconds + 2);
    Some((steps, Duration::from_secs(time.into())))
}

/// What a motor is told by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motor {
    /// So many steps, or until it is stopped; true is west.
    Steps(bool, u8),
    Drive(bool),
    Stop,
    /// Keeps where it stands under this number, and turns to it.
    Store(u8),
    Turn(u8),
    /// It goes no further than it stands now; true is west.
    Limit(bool),
    /// Whether the limits count.
    Limits(bool),
    /// Works out all numbers anew.
    Recount,
}

/// Where the motor stands by itself.
pub const REFERENCE: u8 = 0;

pub fn motor(config: &FrontendConfig, order: Motor) -> Vec<Step> {
    // how long it drives at most
    const LONG: u8 = 40;
    let side = |west: bool| u8::from(west != config.rotor_swap);
    let message = match order {
        // the number of steps is a negative one
        Motor::Steps(west, count) => Message::new([0xe0, 0x31, 0x68 + side(west), count.clamp(1, 127).wrapping_neg()]),
        Motor::Drive(west) => Message::new([0xe0, 0x31, 0x68 + side(west), LONG]),
        Motor::Stop => Message::new([0xe0, 0x31, 0x60]),
        Motor::Store(number) => Message::new([0xe0, 0x31, 0x6a, number]),
        Motor::Turn(number) => Message::new([0xe0, 0x31, 0x6b, number]),
        Motor::Limit(west) => Message::new([0xe1, 0x31, 0x66 + side(west)]),
        Motor::Limits(true) => Message::new([0xe0, 0x31, 0x6a, 0]),
        Motor::Limits(false) => Message::new([0xe0, 0x31, 0x63]),
        Motor::Recount => Message::new([0xe0, 0x31, 0x6f, 0]),
    };
    vec![Step::Tone(Tone::Off, 15), Step::Send(message, 50)]
}

/// The angle a motor has to turn to, as its command holds it: whole degrees, sixteenths and the direction.
fn usals(position: i16, site: Site) -> u16 {
    const EAST: u16 = 0xe000;
    const WEST: u16 = 0xd000;
    const SIXTEENTHS: [u16; 10] = [0, 2, 3, 5, 6, 8, 10, 11, 13, 14];
    let hour = hour_angle(f64::from(position) / 10.0, site);
    let (angle, direction) = match (site.latitude >= 0.0, hour < 180.0) {
        (true, east) => ((180.0 - hour).abs(), if east { EAST } else { WEST }),
        (false, true) => (hour.abs(), WEST),
        (false, false) => ((360.0 - hour).abs(), EAST),
    };
    let tenths = (angle * 10.0).round() as u16;
    direction | (tenths / 10) << 4 & 0xff0 | SIXTEENTHS[usize::from(tenths % 10)]
}

/// Of the satellite as seen from an axis parallel to that of the earth, in degrees; 180 is south.
fn hour_angle(satellite: f64, site: Site) -> f64 {
    const FLATTENING: f64 = 1.0 / 298.257;
    const ORBIT: f64 = 42_164.57;
    const EQUATOR: f64 = 6378.14;
    let (sin, cos) = site.latitude.to_radians().sin_cos();
    let (sin_east, cos_east) = (satellite - site.longitude).to_radians().sin_cos();
    let station = EQUATOR / (1.0 - FLATTENING * (2.0 - FLATTENING) * sin * sin).sqrt();
    let x = ORBIT * cos_east - station * cos;
    let y = ORBIT * sin_east;
    let z = -station * (1.0 - FLATTENING).powi(2) * sin;
    let north = -x * sin + z * cos;
    let zenith = x * cos + z * sin;

    let azimuth = match north {
        n if n < 0.0 => 180.0 + (y / n).atan().to_degrees(),
        n => (360.0 + (y / if n == 0.0 { 0.0001 } else { n }).atan().to_degrees()).rem_euclid(360.0),
    };
    let elevation = refracted((zenith / north.hypot(y)).atan().to_degrees(), zenith);

    let (sin_up, cos_up) = elevation.to_radians().sin_cos();
    let (sin_around, cos_around) = azimuth.to_radians().sin_cos();
    let hour = 180.0 + (-cos_up * sin_around / (sin_up * cos - cos_up * sin * cos_around)).atan().to_degrees();
    match azimuth {
        a if a > 270.0 && hour + 180.0 > 360.0 => 540.0 - hour,
        a if a > 270.0 => hour + 180.0,
        a if a < 90.0 => 180.0 - hour,
        _ => hour,
    }
}

/// The air bends the way of the signal, the more the lower the satellite stands.
fn refracted(elevation: f64, zenith: f64) -> f64 {
    const BEND: [f64; 5] = [0.58804392, -0.17941557, 0.29906946e-1, -0.25187400e-2, 0.82622101e-4];
    if zenith < -3000.0 {
        return -99.0;
    }
    if elevation > 10.2 {
        return elevation + 0.01617 / elevation.to_radians().tan();
    }
    let x = (elevation + 0.589).abs();
    elevation + BEND.iter().rev().fold(0.0, |sum, factor| sum * x + factor).abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuners::{Mode, Unicable};
    use std::collections::BTreeMap;

    const LOW_HORIZONTAL: Wanted =
        Wanted { frequency: 11_494_000, intermediate: 1_744_000, vertical: false, high: false };
    const HIGH_VERTICAL: Wanted = Wanted { frequency: 12_188_000, intermediate: 1_588_000, vertical: true, high: true };

    fn sent(steps: &[Step]) -> Vec<Vec<u8>> {
        let message = |step: &Step| match step {
            Step::Send(message, _) => Some(message.bytes().to_vec()),
            _ => None,
        };
        steps.iter().filter_map(message).collect()
    }

    fn config(diseqc: Diseqc) -> FrontendConfig {
        FrontendConfig { diseqc, ..Default::default() }
    }

    #[test]
    fn without_a_switch_only_voltage_and_tone() {
        let satellite = SatelliteSetup { input: Some(1), ..Default::default() };
        assert_eq!(switch(&config(Diseqc::None), &satellite, HIGH_VERTICAL), []);
        let (steps, frequency) = select(&config(Diseqc::None), &satellite, HIGH_VERTICAL).unwrap();
        assert_eq!(frequency, 1_588_000);
        assert_eq!(steps, [Step::Tone(Tone::Off, 20), Step::Voltage(Voltage::V13, 100), Step::Tone(Tone::On, 15)]);
    }

    #[test]
    fn switches_with_four_inputs() {
        let satellite = SatelliteSetup { input: Some(2), ..Default::default() };
        let mut config = config(Diseqc::V1_0);
        let steps = switch(&config, &satellite, LOW_HORIZONTAL);
        assert_eq!(steps[..2], [Step::Tone(Tone::Off, 20), Step::Voltage(Voltage::V18, 100)]);
        assert_eq!(sent(&steps), [[0xe0, 0x10, 0x38, 0xfa]]);
        config.repeats = 2;
        let repeated = [[0xe0, 0x10, 0x38, 0xf9], [0xe1, 0x10, 0x38, 0xf9], [0xe1, 0x10, 0x38, 0xf9]];
        assert_eq!(sent(&switch(&config, &satellite, HIGH_VERTICAL)), repeated);
        // an input that is not set sends nothing
        assert_eq!(switch(&config, &SatelliteSetup::default(), HIGH_VERTICAL), []);
    }

    #[test]
    fn mini_switch_and_remote_tuning() {
        let burst = |input| {
            let satellite = SatelliteSetup { input: Some(input), ..Default::default() };
            let steps = switch(&config(Diseqc::Mini), &satellite, LOW_HORIZONTAL);
            assert!(sent(&steps).is_empty());
            steps.iter().find_map(|step| if let Step::Burst(second) = step { Some(*second) } else { None })
        };
        assert_eq!((burst(0), burst(1)), (Some(false), Some(true)));
        assert_eq!(remote_tuning(11_494_000).bytes(), [0xe0, 0x71, 0x58, 0x11, 0x49, 0x40]);
    }

    #[test]
    fn two_switches_in_either_order() {
        let mut config = config(Diseqc::Advanced);
        let satellite = SatelliteSetup { committed: Some(1), uncommitted: Some(5), ..Default::default() };
        let (committed, uncommitted) = (vec![0xe0, 0x10, 0x38, 0xf6], vec![0xe0, 0x10, 0x39, 0xf5]);
        let steps = switch(&config, &satellite, LOW_HORIZONTAL);
        assert_eq!(sent(&steps), [uncommitted.clone(), committed.clone()]);
        config.committed_first = true;
        assert_eq!(sent(&switch(&config, &satellite, LOW_HORIZONTAL)), [committed.clone(), uncommitted]);
        let only = SatelliteSetup { uncommitted: None, ..satellite };
        assert_eq!(sent(&switch(&config, &only, LOW_HORIZONTAL)), [committed]);
    }

    #[test]
    fn shared_cable() {
        let mut config = config(Diseqc::Unicable);
        config.unicable = Unicable { slot: 3, frequency: 1210, pin: 0 };
        let satellite = SatelliteSetup { input: Some(0), ..Default::default() };
        // (1744 + 1210 + 2) / 4 = 739, less 350 is 389 = 0x185
        let (steps, frequency) = select(&config, &satellite, LOW_HORIZONTAL).unwrap();
        assert_eq!(sent(&steps), [[0xe0, 0x10, 0x5a, 3 << 5 | 1 << 3 | 1, 0x85]]);
        assert_eq!(frequency, 739 * 4000 - 1_744_000);
        assert_eq!(steps[1], Step::Voltage(Voltage::V18, 0));
        assert_eq!(steps.last(), Some(&Step::Voltage(Voltage::V13, 0)));
        // the second dish, and a PIN
        config.unicable.pin = 77;
        let second = SatelliteSetup { input: Some(1), ..satellite };
        // (1588 + 1210 + 2) / 4 = 700, less 350 is 0x15e
        let (steps, _) = select(&config, &second, HIGH_VERTICAL).unwrap();
        assert_eq!(sent(&steps), [[0xe0, 0x10, 0x5c, 3 << 5 | 1 << 4 | 1 << 2 | 1, 0x5e, 77]]);
        assert!(switch(&config, &second, HIGH_VERTICAL).is_empty());
        assert_eq!(sent(&standby(&config)), [[0xe0, 0x10, 0x5a, 0x60, 0]]);
        config.unicable.slot = 8;
        assert!(select(&config, &second, HIGH_VERTICAL).is_err());
        config.unicable = Unicable { slot: 0, frequency: 9000, pin: 0 };
        assert!(select(&config, &second, HIGH_VERTICAL).is_err());
    }

    #[test]
    fn shared_cable_of_the_second_kind() {
        let mut config = config(Diseqc::Unicable2);
        config.unicable = Unicable { slot: 17, frequency: 1420, pin: 0 };
        let satellite = SatelliteSetup { input: Some(2), ..Default::default() };
        // 1744 - 100 = 0x66c
        let (steps, frequency) = select(&config, &satellite, LOW_HORIZONTAL).unwrap();
        assert_eq!(sent(&steps), [[0x70, 17 << 3 | 6, 0x6c, 2 << 2 | 1 << 1]]);
        assert_eq!(frequency, 1_420_000);
        config.unicable.pin = 9;
        let (steps, _) = select(&config, &satellite, HIGH_VERTICAL).unwrap();
        assert_eq!(sent(&steps), [[0x71, 17 << 3 | 5, 0xd0, 2 << 2 | 1, 9]]);
        assert_eq!(sent(&standby(&config)), [[0x70, 17 << 3, 0, 0]]);
    }

    #[test]
    fn waking_up_and_standby() {
        assert_eq!(sent(&power_on(Diseqc::V1_0)), [[0xe0, 0, 0], [0xe0, 0, 3]]);
        assert!(sent(&power_on(Diseqc::None)).is_empty());
        assert_eq!(sent(&standby(&config(Diseqc::V1_0))), [[0xe0, 0, 2]]);
        assert!(standby(&config(Diseqc::Mini)).is_empty());
    }

    #[test]
    fn motor_with_stored_positions() {
        let at = |motor| SatelliteSetup { motor, ..Default::default() };
        let satellites = BTreeMap::from([(192, at(3)), (-300, at(7)), (130, at(0))]);
        let mut config = FrontendConfig { satellites, ..config(Diseqc::V1_2) };
        let (steps, time) = turn(&config, 192, -300).unwrap();
        assert_eq!(sent(&steps), [[0xe0, 0x31, 0x6b, 7]]);
        assert_eq!(time, Duration::from_secs(2 + 492 / 18));
        assert_eq!(turn(&config, 192, 192), None);
        assert_eq!(turn(&config, 192, 130), None);
        config.motor_speed = 0;
        assert_eq!(turn(&config, -300, 192).unwrap().1, Duration::ZERO);
        config.site.repeats = 2;
        assert_eq!(sent(&turn(&config, -300, 192).unwrap().0).len(), 3);
        config.mode = Mode::Twin(0);
        assert_eq!(turn(&config, -300, 192), None);
    }

    /// The numbers the old program computes for the same places.
    #[test]
    fn motor_by_angle() {
        let command = |position, latitude, longitude| usals(position, Site { latitude, longitude, repeats: 0 });
        assert_eq!(command(192, 50.0, 10.0), 0xe0a3);
        assert_eq!(command(-300, 50.0, 10.0), 0xd2be);
        assert_eq!(command(130, 50.0, 10.0), 0xe035);
        assert_eq!(command(420, 50.0, 10.0), 0xe233);
        assert_eq!(command(-50, 40.0, -4.0), 0xd012);
        assert_eq!(command(192, -33.0, 20.0), 0xe00e);
        assert_eq!(command(-300, -33.0, 20.0), 0xe380);
        assert_eq!(command(680, -33.0, 20.0), 0xd35e);
    }

    /// GUI-SCAN-19, GUI-SCAN-29
    #[test]
    fn a_motor_by_hand() {
        let mut config = FrontendConfig::default();
        let told = |config: &FrontendConfig, order| format!("{:02x?}", sent(&motor(config, order))[0]);
        assert_eq!(told(&config, Motor::Steps(true, 1)), "[e0, 31, 69, ff]");
        assert_eq!(told(&config, Motor::Steps(false, 127)), "[e0, 31, 68, 81]");
        assert_eq!(told(&config, Motor::Limit(true)), "[e1, 31, 67]");
        config.rotor_swap = true;
        assert_eq!(told(&config, Motor::Drive(true)), "[e0, 31, 68, 28]");
        assert_eq!(told(&config, Motor::Limit(true)), "[e1, 31, 66]");
        assert_eq!(told(&config, Motor::Store(3)), "[e0, 31, 6a, 03]");
    }
}
