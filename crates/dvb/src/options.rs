//! The settings of zapit.conf that tuning goes by. The last channels in the same file belong to `memory`.

use crate::tuners::integer;
use crate::{Error, Result};
use nn_config::KeyValues;
use std::path::Path;
use std::time::Duration;

pub(crate) const FILE: &str = "zapit.conf";

/// Where the dish stands, for a motor that is told an angle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Site {
    /// Degrees, north positive.
    pub latitude: f64,
    /// Degrees, east positive.
    pub longitude: f64,
    /// How often a command to the motor is sent again.
    pub repeats: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// How long to wait for a lock.
    pub lock_timeout: Duration,
    /// How often a zap that failed is tried again.
    pub retries: u32,
    /// The pause before the same channel is started again.
    pub rezap: Duration,
    /// Never two channels on one tuner.
    pub one_channel_per_tuner: bool,
    /// 1 writes channel names into ubouquets.xml, 2 into bouquets.xml.
    pub write_names: u32,
    /// A scan reads the PIDs of each channel as well.
    pub scan_pids: bool,
    /// Whether changes in the services of the running transponder are looked for.
    pub follow_services: bool,
    /// Then, and in a scan, services count that only the PAT has.
    pub unlisted_services: bool,
    pub site: Site,
}

impl Default for Options {
    fn default() -> Self {
        Self::read(&KeyValues::default())
    }
}

impl Options {
    /// Reads zapit.conf in the ZAPITDIR; the defaults without the file.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        let file = KeyValues::load(&path).map_err(|e| Error::io(path, e))?;
        Ok(Self::read(&file.unwrap_or_default()))
    }

    /// A value out of its range counts as missing.
    pub fn read(file: &KeyValues) -> Self {
        let value = |name: &str, range: std::ops::RangeInclusive<i32>, default: i32| {
            file.get(name).map(integer).filter(|value| range.contains(value)).unwrap_or(default) as u32
        };
        let degrees = |name: &str| {
            let number = file.get(name).and_then(|text| text.trim().parse::<f64>().ok());
            number.filter(|value| value.abs() <= 180.0).unwrap_or(0.0)
        };
        let latitude = degrees("gotoXXLatitude");
        let longitude = degrees("gotoXXLongitude");
        let north = value("gotoXXLaDirection", 0..=1, 1) == 1;
        let east = value("gotoXXLoDirection", 0..=1, 0) == 0;
        Self {
            lock_timeout: Duration::from_millis(u64::from(value("feTimeout", 1..=36_000, 40)) * 100),
            retries: value("feRetries", 0..=1000, 1),
            rezap: Duration::from_secs(value("rezapTimeout", 0..=3600, 1).into()),
            one_channel_per_tuner: value("noSameFE", 0..=1, 0) == 1,
            write_names: value("writeChannelsNames", 0..=3, 3),
            scan_pids: file.get("scanPids").is_some_and(|text| text == "true" || integer(text) == 1),
            follow_services: value("scanSDT", 0..=2, 0) != 0,
            unlisted_services: value("scanSDT", 0..=2, 0) == 2,
            site: Site {
                latitude: if north { latitude } else { -latitude },
                longitude: if east { longitude } else { -longitude },
                repeats: value("repeatUsals", 0..=100, 0),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_ranges() {
        let options = Options::default();
        assert_eq!((options.lock_timeout, options.retries), (Duration::from_secs(4), 1));
        assert_eq!((options.write_names, options.one_channel_per_tuner), (3, false));
        let text = b"feTimeout=0\nfeRetries=3\nnoSameFE=1\nwriteChannelsNames=9\ngotoXXLatitude=33.500000\n\
                     gotoXXLongitude=200\ngotoXXLaDirection=0\ngotoXXLoDirection=1\nrepeatUsals=2\n";
        let options = Options::read(&KeyValues::parse(text));
        // no time at all would never tune, so it is taken for a mistake
        assert_eq!((options.lock_timeout, options.retries), (Duration::from_secs(4), 3));
        assert_eq!((options.write_names, options.one_channel_per_tuner), (3, true));
        assert_eq!((options.scan_pids, options.follow_services, options.unlisted_services), (false, false, false));
        let options_of = |text: &str| Options::read(&KeyValues::parse(text.as_bytes()));
        let (one, two) = (options_of("scanSDT=1\nscanPids=true"), options_of("scanSDT=2\nscanPids=1"));
        assert_eq!((one.scan_pids, one.follow_services, one.unlisted_services), (true, true, false));
        assert_eq!((two.scan_pids, two.follow_services, two.unlisted_services), (true, true, true));
        assert_eq!(options.site, Site { latitude: -33.5, longitude: 0.0, repeats: 2 });
    }
}
