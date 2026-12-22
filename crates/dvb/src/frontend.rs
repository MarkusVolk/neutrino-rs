//! The tuner: one universal LNB, DVB-S and DVB-S2.

use crate::lists::{Satellite, System, Transponder, Tuning};
use crate::sys::{self, Tone, Voltage};
use crate::{Cancel, Error, Result, TransponderId};
use rustix::io::Errno;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How long the old program waits for a lock.
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(4);

/// Oscillators and the border between the bands, in MHz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lnb {
    pub low: u32,
    pub high: u32,
    pub switch: u32,
}

impl Default for Lnb {
    fn default() -> Self {
        Self { low: 9750, high: 10600, switch: 11700 }
    }
}

impl Lnb {
    /// Intermediate frequency in kHz, and whether it takes the high band.
    fn convert(self, frequency: u32) -> (u32, bool) {
        let high = frequency >= self.switch * 1000;
        let oscillator = if high { self.high } else { self.low };
        (frequency.abs_diff(oscillator * 1000), high)
    }
}

/// The switch between dish and tuner, numbered as in frontend.conf. Only `None` can be tuned with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Diseqc {
    #[default]
    None,
    Mini,
    Smatv,
    V1_0,
    V1_1,
    V1_2,
    Advanced,
    Unicable,
    Unicable2,
}

/// How the tuner is connected, as numbered in frontend.conf. A linked one takes its signal from another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Unused,
    #[default]
    Own,
    Linked,
}

/// What frontend.conf says about one tuner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontendConfig {
    pub mode: Mode,
    pub diseqc: Diseqc,
    /// By orbital position; the others have a universal LNB.
    pub lnbs: HashMap<i16, Lnb>,
}

impl FrontendConfig {
    /// Reads frontend.conf in the ZAPITDIR; the defaults without the file.
    pub fn load(dir: &Path, adapter: u32, number: u32) -> Result<Self> {
        let path = dir.join("frontend.conf");
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Self::parse(&String::from_utf8_lossy(&bytes), adapter, number)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(Error::io(path, e)),
        }
    }

    fn parse(text: &str, adapter: u32, number: u32) -> Self {
        let mut config = Self::default();
        // the key without the adapter is the older one and gives way
        for prefix in [format!("fe{number}_"), format!("fe{adapter}_{number}_")] {
            for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
                let Some(key) = key.trim().strip_prefix(&prefix) else { continue };
                if key == "mode" {
                    config.mode = match value.trim() {
                        "0" => Mode::Unused,
                        "3" | "4" => Mode::Linked,
                        _ => Mode::Own,
                    };
                } else if key == "diseqcType" {
                    config.diseqc = match value.trim() {
                        "1" => Diseqc::Mini,
                        "2" => Diseqc::Smatv,
                        "3" => Diseqc::V1_0,
                        "4" => Diseqc::V1_1,
                        "5" => Diseqc::V1_2,
                        "6" => Diseqc::Advanced,
                        "7" => Diseqc::Unicable,
                        "8" => Diseqc::Unicable2,
                        _ => Diseqc::None,
                    };
                } else if let Some(position) = key.strip_prefix("position_").and_then(|p| p.parse().ok()) {
                    // position, four switch settings, order, the LNB, use in scan, USALS, configured
                    let values: Vec<u32> = value.split(',').map(|v| v.trim().parse().unwrap_or(0)).collect();
                    if let [_, _, _, _, _, _, low, high, switch, _, _, _, ..] = values[..] {
                        config.lnbs.insert(position, Lnb { low, high, switch });
                    }
                }
            }
        }
        config
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signal {
    pub locked: bool,
    /// Relative, 65535 is the best; some drivers use a scale of their own.
    pub strength: u16,
    pub snr: u16,
    pub snr_db: Option<f32>,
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
}

impl Frontend {
    pub fn open(adapter: u32, number: u32, config: FrontendConfig) -> Result<Self> {
        let path = PathBuf::from(format!("/dev/dvb/adapter{adapter}/frontend{number}"));
        let device = open_device(&path)?;
        let capabilities = sys::capabilities(&device).map_err(|e| Error::io(&path, e))?;
        let multistream = capabilities & sys::FE_CAN_MULTISTREAM != 0;
        Ok(Self { device, path, config, multistream, voltage: None, tone: None, tuned: None })
    }

    /// Tunes and waits for the lock.
    pub fn tune(&mut self, transponder: &Transponder, timeout: Duration, cancel: &Cancel) -> Result<()> {
        self.start(transponder)?;
        self.wait_lock(transponder.id, timeout, cancel)
    }

    /// Whether the transponder is tuned and still received.
    pub fn is_tuned(&self, id: TransponderId) -> bool {
        self.tuned == Some(id) && !self.lost_lock()
    }

    pub fn lost_lock(&self) -> bool {
        !matches!(sys::read_status(&self.device), Ok(status) if status & sys::FE_HAS_LOCK != 0)
    }

    pub fn signal(&self) -> Signal {
        let device = &self.device;
        let stat = |cmd, scale| sys::get_property(device, cmd).ok().and_then(|data| statistic(&data, scale));
        let relative = |cmd| stat(cmd, SCALE_RELATIVE).map(|v| v as u16).filter(|&v| v != 0);
        // drivers without the newer statistics answer the older calls
        Signal {
            locked: !self.lost_lock(),
            strength: relative(sys::DTV_STAT_SIGNAL_STRENGTH)
                .or_else(|| sys::read_signal_strength(device).ok())
                .unwrap_or(0),
            snr: relative(sys::DTV_STAT_CNR).or_else(|| sys::read_snr(device).ok()).unwrap_or(0),
            snr_db: stat(sys::DTV_STAT_CNR, SCALE_DECIBEL).map(|v| v as f32 / 1000.0),
        }
    }

    /// Makes the next zap tune again: what is locked is not the transponder, or delivers nothing.
    pub(crate) fn forget(&mut self) {
        self.tuned = None;
    }

    /// Sets the LNB and gives the transponder to the driver.
    pub(crate) fn start(&mut self, transponder: &Transponder) -> Result<()> {
        let Tuning::Satellite(satellite) = &transponder.tuning else {
            return Err(Error::Unsupported("cable or terrestrial transponder"));
        };
        match self.config.mode {
            Mode::Own => {}
            Mode::Unused => return Err(Error::Unsupported("tuner that is not used")),
            Mode::Linked => return Err(Error::Unsupported("linked tuner")),
        }
        if self.config.diseqc != Diseqc::None {
            return Err(Error::Unsupported("DiSEqC"));
        }
        if satellite.stream.is_some() && !self.multistream {
            return Err(Error::Unsupported("multistream transponder"));
        }
        self.tuned = None;
        let lnb = self.config.lnbs.get(&transponder.position).copied().unwrap_or_default();
        let (frequency, high) = lnb.convert(satellite.frequency);

        // the tone rides on the voltage, so it is off while that changes
        self.set_tone(Tone::Off, 20)?;
        self.set_voltage(if satellite.vertical { Voltage::V13 } else { Voltage::V18 }, 100)?;
        self.set_tone(if high { Tone::On } else { Tone::Off }, 15)?;

        // a lock of the last transponder may still be queued
        while let Ok(_) | Err(Errno::OVERFLOW) = sys::event_status(&self.device) {}
        self.done(sys::set_properties(&self.device, &tune_commands(satellite, frequency, self.multistream)))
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
    fn config_keys_old_and_new() {
        let text = "fe0_position_192=192,-1,-1,-1,0,0,9000,10000,11000,1,0,1\n\
                    fe0_position_130=130,-1,-1,-1,0,0,5150,5150,0,1,0,1\n\
                    fe0_0_position_192=192,-1,-1,-1,0,0,9750,10750,11800,1,0,1\n\
                    fe0_0_position_-300=short,1\n\
                    fe1_diseqcType=3\n\
                    fe1_mode=0\nfe0_1_mode=3\n";
        let config = FrontendConfig::parse(text, 0, 0);
        assert_eq!(config.diseqc, Diseqc::None);
        assert_eq!(config.lnbs[&192], Lnb { low: 9750, high: 10750, switch: 11800 });
        assert_eq!(config.lnbs[&130], Lnb { low: 5150, high: 5150, switch: 0 });
        assert_eq!(config.lnbs.len(), 2);
        assert_eq!(config.mode, Mode::Own);
        let second = FrontendConfig::parse(text, 0, 1);
        assert_eq!((second.diseqc, second.mode), (Diseqc::V1_0, Mode::Linked));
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
    fn commands_for_both_systems() {
        let mut satellite = Satellite {
            system: System::Dvbs,
            frequency: 11_494_000,
            symbol_rate: 22_000_000,
            vertical: false,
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
