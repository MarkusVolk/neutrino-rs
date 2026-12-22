//! Which streams of a channel are recorded.

use nn_dvb::psi::{Audio, AudioCodec, Pmt, Stream, VideoCodec};
use nn_dvb::ts::is_stream_pid;

/// So many streams besides the video.
pub const MAX_STREAMS: usize = 10;

/// Kinds of audio as bits, in settings and timers. Without any bit a timer means the settings.
pub const STANDARD: u8 = 1;
pub const OTHERS: u8 = 2;
pub const DOLBY: u8 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub audio: u8,
    pub teletext: bool,
    pub subtitles: bool,
}

impl Selection {
    /// With the audio of a timer, which 0 leaves to the settings.
    pub fn with_audio(self, audio: u8) -> Self {
        Self { audio: if audio == 0 { self.audio } else { audio }, ..self }
    }

    /// The PIDs in the order they are taken: video, clock, audio, teletext, subtitles.
    pub fn pids(&self, pmt: &Pmt) -> Vec<u16> {
        let video = pmt.video.map(|(pid, _)| pid);
        let mut others = vec![pmt.pcr];
        others.extend(self.tracks(pmt).iter().map(|track| track.pid));
        let extra = |wanted: bool, is: fn(&Stream) -> bool| {
            pmt.streams.iter().filter(move |stream| wanted && is(stream)).map(|stream| stream.pid)
        };
        others.extend(extra(self.teletext, Stream::is_teletext).take(1));
        others.extend(extra(self.subtitles, Stream::is_subtitle));

        let mut pids: Vec<u16> = Vec::new();
        for pid in video.into_iter().chain(others) {
            // the clock often is in the video or, on the radio, in the sound
            if is_stream_pid(pid) && !pids.contains(&pid) && pids.len() < MAX_STREAMS + usize::from(video.is_some()) {
                pids.push(pid);
            }
        }
        pids
    }

    /// Never empty for a channel with sound.
    pub fn tracks<'a>(&self, pmt: &'a Pmt) -> Vec<&'a Audio> {
        let dolby = |track: &&Audio| matches!(track.codec, AudioCodec::Ac3 | AudioCodec::Eac3);
        // the lowest PID is taken for the main sound
        let standard = pmt.audio.iter().filter(|track| !dolby(track)).min_by_key(|track| track.pid);
        let is_standard = |track: &&Audio| standard.is_some_and(|standard| standard.pid == track.pid);
        // where there is no Dolby, the main sound stands in for it
        let missing = self.audio & DOLBY != 0 && !pmt.audio.iter().any(|track| dolby(&track));
        let wanted = |track: &&Audio| match (dolby(track), is_standard(track)) {
            (true, _) => self.audio & DOLBY != 0,
            (_, true) => missing || self.audio & STANDARD != 0,
            _ => self.audio & OTHERS != 0,
        };
        let tracks: Vec<_> = pmt.audio.iter().filter(wanted).collect();
        if tracks.is_empty() { standard.or(pmt.audio.first()).into_iter().collect() } else { tracks }
    }
}

/// The numbers of the xml file.
pub fn video_type(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::Mpeg2 => 0,
        VideoCodec::H264 => 1,
        VideoCodec::Hevc => 6,
    }
}

pub fn audio_type(codec: AudioCodec) -> u32 {
    match codec {
        AudioCodec::Ac3 => 0,
        AudioCodec::Mpeg => 1,
        AudioCodec::Dts => 2,
        AudioCodec::Lpcm => 6,
        AudioCodec::Aac => 8,
        AudioCodec::AacLatm => 9,
        AudioCodec::Eac3 => 0x22,
    }
}

/// The name of a track with its codec, from the name of the language or the text of the guide.
pub fn track_name(name: &str, codec: AudioCodec) -> String {
    let codec = match codec {
        AudioCodec::Mpeg => return name.to_owned(),
        AudioCodec::Ac3 => " (AC3)",
        AudioCodec::Eac3 => " (EAC3)",
        AudioCodec::Aac => " (AAC)",
        AudioCodec::AacLatm => " (AACP)",
        AudioCodec::Dts => " (DTS)",
        AudioCodec::Lpcm => " (LPCM)",
    };
    if name.contains(codec) { name.to_owned() } else { format!("{name}{codec}").trim_start().to_owned() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use AudioCodec::{Ac3, Dts, Eac3, Mpeg};

    pub const TELETEXT: u8 = 0x56;
    pub const SUBTITLE: u8 = 0x59;

    /// Extra streams are private data with one descriptor.
    pub fn pmt(pcr: u16, video: Option<(u16, VideoCodec)>, audio: &[(u16, AudioCodec)], extra: &[(u16, u8)]) -> Pmt {
        let stream = |kind, pid, info: &[u8]| Stream { kind, pid, info: info.to_vec() };
        let language = [10, 4, b'd', b'e', b'u', 0];
        let streams = (video.iter().map(|&(pid, _)| stream(0x1b, pid, &[])))
            .chain(audio.iter().map(|&(pid, _)| stream(3, pid, &language)))
            .chain(extra.iter().map(|&(pid, tag)| stream(6, pid, &[tag, 1, 0])))
            .collect();
        let track = |&(pid, codec): &(u16, AudioCodec)| {
            let language = "deu".into();
            Audio { pid, codec, language, description: false, receiver_mix: false }
        };
        let audio = audio.iter().map(track).collect();
        Pmt { service: 1, version: 0, pcr, video, audio, scrambled: false, streams, ..Default::default() }
    }

    fn tracks(audio: u8, list: &[(u16, AudioCodec)]) -> Vec<u16> {
        let pmt = pmt(0x1fff, None, list, &[]);
        Selection { audio, ..Default::default() }.tracks(&pmt).iter().map(|track| track.pid).collect()
    }

    #[test]
    fn kinds_of_audio() {
        let all = [(0x103, Mpeg), (0x102, Mpeg), (0x101, Ac3), (0x104, Eac3), (0x105, Dts)];
        assert_eq!(tracks(STANDARD, &all), [0x102]);
        assert_eq!(tracks(OTHERS, &all), [0x103, 0x105]);
        assert_eq!(tracks(DOLBY, &all), [0x101, 0x104]);
        assert_eq!(tracks(STANDARD | DOLBY, &all), [0x102, 0x101, 0x104]);
        assert_eq!(tracks(0xff, &all).len(), 5);
    }

    #[test]
    fn never_silent() {
        assert_eq!(tracks(DOLBY, &[(3, Mpeg), (2, Mpeg)]), [2]);
        assert_eq!(tracks(OTHERS, &[(2, Mpeg)]), [2]);
        assert_eq!(tracks(STANDARD, &[(3, Ac3), (2, Ac3)]), [3]);
        // without Dolby the standard track stands in for it
        assert_eq!(tracks(OTHERS | DOLBY, &[(3, Mpeg), (2, Mpeg)]), [3, 2]);
        assert_eq!(tracks(0, &[(2, Mpeg)]), [2]);
        assert_eq!(tracks(7, &[]), []);
        assert_eq!(Selection { audio: 5, ..Default::default() }.with_audio(0).audio, 5);
        assert_eq!(Selection { audio: 5, ..Default::default() }.with_audio(2).audio, 2);
    }

    #[test]
    fn order_and_number_of_streams() {
        let video = Some((0x100, VideoCodec::H264));
        let all = Selection { audio: 7, teletext: true, subtitles: true };
        let extra = [(0x300, SUBTITLE), (0x200, TELETEXT), (0x201, TELETEXT), (0x301, SUBTITLE), (0x400, 0x42)];
        let channel = pmt(0x1f0, video, &[(0x101, Mpeg)], &extra);
        assert_eq!(all.pids(&channel), [0x100, 0x1f0, 0x101, 0x200, 0x300, 0x301]);
        assert_eq!(Selection { audio: 7, ..Default::default() }.pids(&channel), [0x100, 0x1f0, 0x101]);
        // the clock in the video, in the sound, and none
        assert_eq!(all.pids(&pmt(0x100, video, &[(0x101, Mpeg)], &[])), [0x100, 0x101]);
        assert_eq!(all.pids(&pmt(0x101, video, &[(0x102, Mpeg), (0x101, Mpeg)], &[])), [0x100, 0x101, 0x102]);
        assert_eq!(all.pids(&pmt(0x1fff, None, &[(0x101, Mpeg)], &[])), [0x101]);
        let many: Vec<_> = (0..20).map(|i| (0x500 + i, Mpeg)).collect();
        assert_eq!(all.pids(&pmt(0x1f0, video, &many, &extra)).len(), 1 + MAX_STREAMS);
        assert_eq!(all.pids(&pmt(0x1f0, None, &many, &extra)).len(), MAX_STREAMS);
    }

    #[test]
    fn names_of_tracks() {
        assert_eq!(track_name("German", Ac3), "German (AC3)");
        assert_eq!(track_name("Surround (AC3)", Ac3), "Surround (AC3)");
        assert_eq!((track_name("German", Mpeg), track_name("", Eac3)), ("German".into(), "(EAC3)".into()));
    }
}
