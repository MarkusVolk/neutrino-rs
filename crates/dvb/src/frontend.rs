//! An open tuner: feeding the antenna, tuning, the signal.

use crate::diseqc::{self, Step, Wanted};
use crate::lists::{Cable, Satellite, System, Terrestrial, Transponder, Tuning};
use crate::sys::{self, Tone, Voltage};
use crate::{Cancel, Error, Result, TransponderId};
use rustix::io::Errno;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

pub use crate::tuners::{Deliveries, Delivery, Diseqc, FrontendConfig, Lnb, Mode, TunerId};

/// How long the old program waits for a lock.
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signal {
    pub locked: bool,
    /// Relative, 65535 is the best; some drivers use a scale of their own.
    pub strength: u16,
    pub snr: u16,
    pub snr_db: Option<f32>,
}

/// Looks for tuners in the usual places: those that are there with what they receive, and those another program holds.
pub fn probe() -> (Vec<(TunerId, Deliveries)>, Vec<TunerId>) {
    let (mut found, mut busy) = (Vec::new(), Vec::new());
    for id in (0..4).flat_map(|adapter| (0..4).map(move |number| TunerId { adapter, number })) {
        match open_device(&device_path(id)) {
            Ok(device) => found.extend(deliveries(&device).map(|deliveries| (id, deliveries))),
            Err(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::ResourceBusy => busy.push(id),
            Err(_) => {}
        }
    }
    (found, busy)
}

/// What the driver calls the tuner, whoever uses it.
pub fn name(id: TunerId) -> Option<String> {
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    let device = OpenOptions::new().read(true).custom_flags(flags).open(device_path(id)).ok()?;
    sys::name(&device).ok()
}

fn device_path(id: TunerId) -> PathBuf {
    PathBuf::from(format!("/dev/dvb/adapter{}/frontend{}", id.adapter, id.number))
}

/// None if the driver does not tell.
fn deliveries(device: &File) -> Option<Deliveries> {
    let data = sys::get_property(device, sys::DTV_ENUM_DELSYS).ok()?;
    let count = u32::from_ne_bytes(data[32..36].try_into().ok()?);
    let known = |&system: &u8| match system {
        1 | 2 | 18 => Some(Delivery::Cable),
        3 => Some(Delivery::Terrestrial),
        5 => Some(Delivery::Dvbs),
        6 => Some(Delivery::Dvbs2),
        16 => Some(Delivery::Terrestrial2),
        _ => None,
    };
    Some(data[..32].iter().take(count as usize).filter_map(known).collect())
}

/// An open tuner. It feeds the LNB as long as it lives.
#[derive(Debug)]
pub struct Frontend {
    device: File,
    path: PathBuf,
    config: FrontendConfig,
    multistream: bool,
    voltage: Option<Voltage>,
    tone: Option<Tone>,
    tuned: Option<TransponderId>,
    /// The switches on the cable have been woken up.
    awake: bool,
    rotor_position: i16,
    /// When the motor will stand still.
    turning: Option<Instant>,
}

impl Frontend {
    pub fn open(adapter: u32, number: u32, config: FrontendConfig) -> Result<Self> {
        let path = device_path(TunerId { adapter, number });
        let device = open_device(&path)?;
        let capabilities = sys::capabilities(&device).map_err(|e| Error::io(&path, e))?;
        let multistream = capabilities & sys::FE_CAN_MULTISTREAM != 0;
        let rotor_position = config.rotor_position;
        let (voltage, tone, tuned, turning) = (None, None, None, None);
        Ok(Self { device, path, config, multistream, voltage, tone, tuned, awake: false, rotor_position, turning })
    }

    /// Where the dish points; to be kept in frontend.conf, as the motor cannot be asked.
    pub fn rotor_position(&self) -> i16 {
        self.rotor_position
    }

    /// How long the motor still needs.
    pub fn turning(&self) -> Option<Duration> {
        self.turning.map(|end| end.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
    }

    /// How long the motor would need to another satellite; None if it need not move.
    pub fn time_to_turn(&self, position: i16) -> Option<Duration> {
        diseqc::turn(&self.config, self.rotor_position, position).map(|(_, time)| time)
    }

    /// Tunes and waits for the lock.
    pub fn tune(&mut self, transponder: &Transponder, timeout: Duration, cancel: &Cancel) -> Result<()> {
        self.start(transponder, cancel)?;
        self.wait_lock(transponder.id, timeout, cancel)
    }

    /// Other tuners speak on the same cable, so a command may be lost.
    pub fn shares_cable(&self) -> bool {
        self.config.diseqc.is_unicable()
    }

    /// Whether the transponder is tuned and still received.
    pub fn is_tuned(&self, id: TransponderId) -> bool {
        self.tuned == Some(id) && !self.lost_lock()
    }

    pub fn lost_lock(&self) -> bool {
        !matches!(sys::read_status(&self.device), Ok(status) if status & sys::FE_HAS_LOCK != 0)
    }

    /// Tells the motor what to do. What is received goes on.
    pub fn motor(&mut self, order: diseqc::Motor) -> Result<()> {
        let tone = self.tone;
        let told = self.run(&diseqc::motor(&self.config, order));
        if let Some(tone) = tone {
            self.set_tone(tone, 15)?;
        }
        told
    }

    pub fn signal(&self) -> Signal {
        read_signal(&self.device)
    }

    /// Makes the next zap tune again: what is locked is not the transponder, or delivers nothing.
    pub(crate) fn forget(&mut self) {
        self.tuned = None;
    }

    /// Sets the antenna and gives the transponder to the driver. Waits for a motor, but not for the lock.
    pub(crate) fn start(&mut self, transponder: &Transponder, cancel: &Cancel) -> Result<()> {
        if self.config.mode == Mode::Unused {
            return Err(Error::Unsupported("tuner that is not used"));
        }
        self.tuned = None;
        let commands = match &transponder.tuning {
            Tuning::Satellite(satellite) => {
                if satellite.stream.is_some() && !self.multistream {
                    return Err(Error::Unsupported("multistream transponder"));
                }
                let frequency = self.aim(satellite, transponder.position, cancel)?;
                tune_commands(satellite, frequency, self.multistream)
            }
            Tuning::Cable(cable) => {
                self.set_voltage(Voltage::Off, 100)?;
                cable_commands(cable)
            }
            Tuning::Terrestrial(terrestrial) => {
                self.set_voltage(if self.config.powered { Voltage::V13 } else { Voltage::Off }, 100)?;
                terrestrial_commands(terrestrial)
            }
        };
        // a lock of the last transponder may still be queued
        while let Ok(_) | Err(Errno::OVERFLOW) = sys::event_status(&self.device) {}
        self.done(sys::set_properties(&self.device, &commands))
    }

    /// Selects dish, polarisation and band; the frequency the tuner has to go to, in kHz.
    fn aim(&mut self, satellite: &Satellite, position: i16, cancel: &Cancel) -> Result<u32> {
        let setup = self.config.satellites.get(&position).copied().unwrap_or_default();
        let (intermediate, high) = setup.lnb.convert(satellite.frequency);
        let wanted = Wanted { frequency: satellite.frequency, intermediate, vertical: satellite.vertical, high };
        if matches!(self.config.mode, Mode::Loop(_)) {
            // whoever feeds the cable has set it already
            return Ok(intermediate);
        }
        if !self.awake {
            self.run(&diseqc::power_on(self.config.diseqc))?;
            self.awake = true;
        }
        let (select, frequency) = diseqc::select(&self.config, &setup, wanted)?;
        self.run(&diseqc::switch(&self.config, &setup, wanted))?;
        if let Some((steps, time)) = diseqc::turn(&self.config, self.rotor_position, position) {
            self.run(&steps)?;
            self.rotor_position = position;
            self.turning = Some(Instant::now() + time);
        }
        // also if a zap before this one has set it going
        if let Some(left) = self.turning() {
            cancel.pause(left)?;
        }
        self.run(&select)?;
        Ok(frequency)
    }

    fn run(&mut self, steps: &[Step]) -> Result<()> {
        let pause = |ms| sleep(Duration::from_millis(ms));
        for step in steps {
            match *step {
                Step::Tone(tone, settle) => self.set_tone(tone, settle)?,
                Step::Voltage(voltage, settle) => self.set_voltage(voltage, settle)?,
                Step::Send(message, wait) => {
                    self.done(sys::send_diseqc(&self.device, message.bytes()))?;
                    pause(wait);
                }
                Step::Burst(second) => self.done(sys::send_burst(&self.device, second))?,
                Step::Wait(wait) => pause(wait),
            }
        }
        Ok(())
    }

    pub(crate) fn wait_lock(&mut self, id: TransponderId, timeout: Duration, cancel: &Cancel) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            cancel.wait(&self.device, deadline, "lock")?;
            match sys::event_status(&self.device) {
                Ok(status) if status & sys::FE_HAS_LOCK != 0 => break,
                Ok(_) | Err(Errno::AGAIN | Errno::OVERFLOW | Errno::INTR) => {}
                Err(e) => return self.done(Err(e)),
            }
        }
        self.tuned = Some(id);
        Ok(())
    }

    fn set_tone(&mut self, tone: Tone, settle_ms: u64) -> Result<()> {
        if self.tone != Some(tone) {
            // a call that fails may have switched all the same
            self.tone = None;
            self.done(sys::set_tone(&self.device, tone))?;
            self.tone = Some(tone);
            sleep(Duration::from_millis(settle_ms));
        }
        Ok(())
    }

    fn set_voltage(&mut self, voltage: Voltage, settle_ms: u64) -> Result<()> {
        if self.voltage != Some(voltage) {
            self.voltage = None;
            self.done(sys::set_voltage(&self.device, voltage))?;
            self.voltage = Some(voltage);
            sleep(Duration::from_millis(settle_ms));
        }
        Ok(())
    }

    fn done(&self, result: rustix::io::Result<()>) -> Result<()> {
        result.map_err(|e| Error::io(&self.path, e))
    }
}

impl Drop for Frontend {
    fn drop(&mut self) {
        if matches!(self.config.mode, Mode::Loop(_)) {
            return;
        }
        if self.awake {
            let _ = self.run(&diseqc::standby(&self.config));
        }
        let _ = self.set_tone(Tone::Off, 20);
        // the pause keeps a tuner that is opened again at once from switching the LNB too fast
        let _ = self.set_voltage(Voltage::Off, 50);
    }
}

pub(crate) fn open_device(path: &Path) -> Result<File> {
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    OpenOptions::new().read(true).write(true).custom_flags(flags).open(path).map_err(|e| Error::io(path, e))
}

fn tune_commands(satellite: &Satellite, frequency: u32, multistream: bool) -> Vec<(u32, u32)> {
    const SYS_DVBS: u32 = 5;
    const SYS_DVBS2: u32 = 6;
    const PILOT_AUTO: u32 = 2;
    const ROLLOFF_35: u32 = 0;
    let s2 = satellite.system == System::Dvbs2;
    let mut commands = vec![
        (sys::DTV_CLEAR, 0),
        (sys::DTV_DELIVERY_SYSTEM, if s2 { SYS_DVBS2 } else { SYS_DVBS }),
        (sys::DTV_FREQUENCY, frequency),
        (sys::DTV_MODULATION, satellite.modulation),
        (sys::DTV_SYMBOL_RATE, satellite.symbol_rate),
        (sys::DTV_INNER_FEC, satellite.fec),
        (sys::DTV_INVERSION, satellite.inversion),
    ];
    if s2 {
        // the lists do not hold the roll-off; the old program always sends this one
        commands.extend([(sys::DTV_ROLLOFF, ROLLOFF_35), (sys::DTV_PILOT, PILOT_AUTO)]);
        if multistream {
            let (id, code) = satellite.stream.map_or((u32::MAX, 0), |s| (s.id, s.scrambling_code));
            commands.extend([(sys::DTV_STREAM_ID, id), (sys::DTV_SCRAMBLING_SEQUENCE_INDEX, code)]);
        }
    }
    commands.push((sys::DTV_TUNE, 0));
    commands
}

fn cable_commands(cable: &Cable) -> Vec<(u32, u32)> {
    const SYS_DVBC_ANNEX_A: u32 = 1;
    vec![
        (sys::DTV_CLEAR, 0),
        (sys::DTV_DELIVERY_SYSTEM, SYS_DVBC_ANNEX_A),
        (sys::DTV_FREQUENCY, cable.frequency.saturating_mul(1000)),
        (sys::DTV_MODULATION, cable.modulation),
        (sys::DTV_SYMBOL_RATE, cable.symbol_rate),
        (sys::DTV_INNER_FEC, cable.fec),
        (sys::DTV_INVERSION, cable.inversion),
        (sys::DTV_TUNE, 0),
    ]
}

fn terrestrial_commands(signal: &Terrestrial) -> Vec<(u32, u32)> {
    const SYS_DVBT: u32 = 3;
    const SYS_DVBT2: u32 = 16;
    let bandwidth = match signal.bandwidth {
        1 => 7_000_000,
        2 => 6_000_000,
        3 => 0,
        4 => 5_000_000,
        5 => 10_000_000,
        6 => 1_712_000,
        _ => 8_000_000,
    };
    let mut commands = vec![
        (sys::DTV_CLEAR, 0),
        (sys::DTV_DELIVERY_SYSTEM, if signal.second { SYS_DVBT2 } else { SYS_DVBT }),
        (sys::DTV_FREQUENCY, signal.frequency.saturating_mul(1000)),
        (sys::DTV_CODE_RATE_LP, signal.fec_low),
        (sys::DTV_CODE_RATE_HP, signal.fec_high),
        (sys::DTV_MODULATION, signal.modulation),
        (sys::DTV_TRANSMISSION_MODE, signal.transmission),
        (sys::DTV_GUARD_INTERVAL, signal.guard),
        (sys::DTV_HIERARCHY, signal.hierarchy),
        (sys::DTV_BANDWIDTH_HZ, bandwidth),
        (sys::DTV_INVERSION, signal.inversion),
    ];
    if signal.second {
        commands.push((sys::DTV_STREAM_ID, signal.stream));
    }
    commands.push((sys::DTV_TUNE, 0));
    commands
}

/// Of a tuner that is in use, without disturbing it.
pub fn signal_of(id: TunerId) -> std::io::Result<Signal> {
    let flags = rustix::fs::OFlags::NONBLOCK.bits() as i32;
    Ok(read_signal(&OpenOptions::new().read(true).custom_flags(flags).open(device_path(id))?))
}

fn read_signal(device: &File) -> Signal {
    let stat = |cmd, scale| sys::get_property(device, cmd).ok().and_then(|data| statistic(&data, scale));
    let relative = |cmd| stat(cmd, SCALE_RELATIVE).map(|v| v as u16).filter(|&v| v != 0);
    // drivers without the newer statistics answer the older calls
    Signal {
        locked: matches!(sys::read_status(device), Ok(status) if status & sys::FE_HAS_LOCK != 0),
        strength: relative(sys::DTV_STAT_SIGNAL_STRENGTH)
            .or_else(|| sys::read_signal_strength(device).ok())
            .unwrap_or(0),
        snr: relative(sys::DTV_STAT_CNR).or_else(|| sys::read_snr(device).ok()).unwrap_or(0),
        snr_db: stat(sys::DTV_STAT_CNR, SCALE_DECIBEL).map(|v| v as f32 / 1000.0),
    }
}

const SCALE_DECIBEL: u8 = 1;
const SCALE_RELATIVE: u8 = 2;

/// One value of a struct dtv_fe_stats: a count, then packed pairs of scale and 64 bit value.
fn statistic(data: &[u8], scale: u8) -> Option<i64> {
    let (&count, stats) = data.split_first()?;
    let stat = stats.as_chunks::<9>().0.iter().take(usize::from(count.min(4))).find(|stat| stat[0] == scale)?;
    stat[1..].try_into().ok().map(i64::from_ne_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_for_both_systems() {
        let mut satellite = Satellite {
            system: System::Dvbs,
            frequency: 11_494_000,
            symbol_rate: 22_000_000,
            vertical: false,
            circular: false,
            modulation: 0,
            fec: 3,
            inversion: 2,
            stream: None,
        };
        let s = tune_commands(&satellite, 1_744_000, true);
        assert_eq!(s, [(2, 0), (17, 5), (3, 1_744_000), (4, 0), (8, 22_000_000), (9, 3), (6, 2), (1, 0)]);
        satellite.system = System::Dvbs2;
        let s2 = tune_commands(&satellite, 1_744_000, true);
        assert_eq!(s2[7..], [(13, 0), (12, 2), (42, u32::MAX), (70, 0), (1, 0)]);
        assert_eq!(tune_commands(&satellite, 1_744_000, false)[7..], [(13, 0), (12, 2), (1, 0)]);
    }

    #[test]
    fn commands_for_cable_and_terrestrial() {
        let cable = Cable { frequency: 330_000, symbol_rate: 6_900_000, modulation: 5, fec: 9, inversion: 2 };
        let expected = [(2, 0), (17, 1), (3, 330_000_000), (4, 5), (8, 6_900_000), (9, 9), (6, 2), (1, 0)];
        assert_eq!(cable_commands(&cable), expected);
        let mut signal = Terrestrial {
            second: false,
            frequency: 650_000,
            bandwidth: 1,
            modulation: 6,
            transmission: 2,
            fec_high: 9,
            fec_low: 9,
            guard: 0,
            hierarchy: 4,
            inversion: 2,
            stream: 3,
        };
        let first = terrestrial_commands(&signal);
        assert_eq!(first[1..4], [(17, 3), (3, 650_000_000), (37, 9)]);
        assert_eq!(first[9..], [(5, 7_000_000), (6, 2), (1, 0)]);
        signal.second = true;
        let second = terrestrial_commands(&signal);
        assert_eq!((second[1], second[11]), ((17, 16), (42, 3)));
    }

    #[test]
    fn statistics() {
        let mut data = vec![2, SCALE_DECIBEL];
        data.extend(12_500i64.to_ne_bytes());
        data.push(SCALE_RELATIVE);
        data.extend(40_000i64.to_ne_bytes());
        assert_eq!(statistic(&data, SCALE_DECIBEL), Some(12_500));
        assert_eq!(statistic(&data, SCALE_RELATIVE), Some(40_000));
        data[0] = 1;
        assert_eq!(statistic(&data, SCALE_RELATIVE), None);
    }
}
