use crate::streams::Selection;
use nn_config::{Settings, table};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What the settings say about recordings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub directory: PathBuf,
    pub timeshift_directory: PathBuf,
    pub template: String,
    pub channel_directories: bool,
    pub selection: Selection,
    /// Bytes between reading and writing.
    pub buffer: usize,
    /// Bytes for the demux, see `nn_dvb::ts::PacketReader::open`.
    pub demux_buffer: usize,
}

impl Options {
    pub fn from_settings(settings: &Settings) -> Self {
        let megabytes = |value: i64| usize::try_from(value).unwrap_or(1) << 20;
        let directory = PathBuf::from(settings.get(table::NETWORK_NFS_RECORDINGDIR));
        Self {
            timeshift_directory: timeshift_directory(&directory, &settings.get(table::TIMESHIFTDIR)),
            directory,
            template: settings.get(table::RECORDINGMENU_FILENAME_TEMPLATE),
            channel_directories: settings.get(table::RECORDING_SAVE_IN_CHANNELDIR),
            selection: Selection {
                audio: settings.get(table::RECORDING_AUDIO_PIDS_DEFAULT) as u8,
                teletext: settings.get(table::RECORDINGMENU_STREAM_VTXT_PID),
                subtitles: settings.get(table::RECORDINGMENU_STREAM_SUBTITLE_PIDS),
            },
            buffer: megabytes(settings.get(table::RECORDING_BUFSIZE)),
            demux_buffer: megabytes(settings.get(table::RECORDING_BUFSIZE_DMX)),
        }
    }
}

/// Never the directory of the recordings itself: what is left there at the start is deleted.
fn timeshift_directory(recordings: &Path, own: &str) -> PathBuf {
    if own.is_empty() || Path::new(own) == recordings { recordings.join(".timeshift") } else { own.into() }
}

/// The rules of `timeshift::Timeshift`.
impl From<&Settings> for crate::timeshift::Rules {
    fn from(settings: &Settings) -> Self {
        let seconds = |value: i64| Duration::from_secs(value.unsigned_abs());
        let auto = settings.get(table::TIMESHIFT_AUTO);
        Self { auto: (auto > 0).then(|| seconds(auto)), limit: seconds(settings.get(table::TIMESHIFT_HOURS) * 3600) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_the_timeshift_directory() {
        let options = Options::from_settings(&Settings::load("/nonexistent").unwrap());
        assert_eq!((options.buffer, options.demux_buffer), (4 << 20, 2 << 20));
        assert_eq!(options.selection, Selection { audio: 5, teletext: true, subtitles: true });
        assert_eq!(options.timeshift_directory, options.directory.join(".timeshift"));
        assert_eq!(options.template, crate::names::DEFAULT_TEMPLATE);
        assert_eq!(timeshift_directory(Path::new("/r"), "/r/"), Path::new("/r/.timeshift"));
        assert_eq!(timeshift_directory(Path::new("/r"), "/t"), Path::new("/t"));
    }
}
