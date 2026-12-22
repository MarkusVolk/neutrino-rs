//! Which of a channel's tracks to play: by the settings, and by what the viewer had there last.

use crate::memory::Kept;
use crate::psi::{Audio, AudioCodec, Pmt, Subtitle};
use nn_config::{KeyValues, Settings, table};
use std::path::Path;

/// The names the settings give languages by, from the file `iso-codes/iso-639.tab` of the old program.
#[derive(Clone, Debug, Default)]
pub struct Languages {
    /// Both codes of three letters, and the English name.
    list: Vec<([String; 2], String)>,
}

impl Languages {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        std::fs::read(path).map(|bytes| Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    pub fn parse(text: &str) -> Self {
        let entry = |line: &str| {
            let mut rest = line;
            let mut code = || {
                let (word, after) = rest.trim_start().split_once(char::is_whitespace)?;
                rest = after;
                Some(word.to_owned())
            };
            let codes = [code()?, code()?];
            // the code of two letters
            code()?;
            Some((codes, rest.trim().to_owned()))
        };
        Self { list: text.lines().skip_while(|line| line.starts_with('#')).filter_map(entry).collect() }
    }

    /// The name of a code as senders give it; the code itself if nobody knows it.
    pub fn name<'a>(&'a self, code: &'a str) -> &'a str {
        let known = self.list.iter().find(|(codes, _)| codes.iter().any(|known| known.eq_ignore_ascii_case(code)));
        known.map_or(code, |(_, name)| name)
    }

    /// Every name once, for a menu.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|(_, name)| name.as_str())
    }

    fn is(&self, code: &str, name: &str) -> bool {
        self.list
            .iter()
            .any(|(codes, known)| known == name && codes.iter().any(|known| known.eq_ignore_ascii_case(code)))
    }
}

/// What the viewer has set about languages. The first of a list is the dearest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wishes {
    /// The languages decide which track is played.
    pub auto_audio: bool,
    /// By their English names.
    pub audio: [String; 3],
    /// With audio description where there is one, otherwise without.
    pub description: bool,
    /// Dolby Digital rather than another track of the same language.
    pub dolby: bool,
    pub auto_subtitles: bool,
    pub subtitles: [String; 3],
}

impl Wishes {
    pub fn new(settings: &Settings) -> Self {
        let list = |name: &str| [0, 1, 2].map(|at| preference(settings.file(), name, at));
        Self {
            auto_audio: settings.get(table::AUTO_LANG),
            audio: list("pref_lang"),
            description: settings.get(table::AUDIO_DESCRIPTION),
            dolby: settings.get(table::AUDIO_DOLBY_DIGITAL),
            auto_subtitles: settings.get(table::AUTO_SUBS),
            subtitles: list("pref_subs"),
        }
    }
}

fn preference(file: &KeyValues, name: &str, at: usize) -> String {
    const DEFAULTS: [&str; 3] = ["German", "English", "French"];
    file.get(&format!("{name}_{at}")).unwrap_or(DEFAULTS[at]).to_owned()
}

/// The place of the track to play. Languages count most, then what was played there last; the viewer's own
/// choice therefore lasts only for a channel whose languages say nothing. To be asked again when a programme
/// begins, as its tracks may be others.
pub fn audio(tracks: &[Audio], wishes: &Wishes, languages: &Languages, kept: Option<&Kept>) -> Option<usize> {
    let dolby = |track: &Audio| wishes.dolby && matches!(track.codec, AudioCodec::Ac3 | AudioCodec::Eac3);
    // the bare voice of a description is no track of its own
    let whole = || tracks.iter().enumerate().filter(|(_, track)| !track.receiver_mix);
    let by_language = || {
        let score = |(at, track): (usize, &Audio)| {
            let known = |name: &String| !name.is_empty() && languages.is(&track.language, name);
            let rank = wishes.audio.iter().position(known)?;
            let described = track.description == wishes.description;
            Some(((3 - rank) * 4 + usize::from(described) * 2 + usize::from(dolby(track)), at))
        };
        // of equal ones the first
        whole().filter_map(score).min_by_key(|&(score, at)| (std::cmp::Reverse(score), at)).map(|(_, at)| at)
    };
    let kept = || tracks.iter().position(|track| kept.is_some_and(|kept| kept.audio == track.pid));
    (wishes.auto_audio && tracks.len() > 1)
        .then(by_language)
        .flatten()
        .or_else(|| whole().find(|(_, track)| dolby(track)).map(|(at, _)| at))
        .or_else(kept)
        .or((!tracks.is_empty()).then_some(0))
}

/// The subtitles to show without being asked: by the settings, else those that were on when the channel was left.
pub fn subtitle<'a>(pmt: &'a Pmt, wishes: &Wishes, languages: &Languages, kept: Option<&Kept>) -> Option<&'a Subtitle> {
    let wanted = wishes.subtitles.iter().filter(|name| wishes.auto_subtitles && !name.is_empty() && *name != "none");
    let by_language = wanted.filter_map(|name| {
        let speaks = |subtitle: &&Subtitle| languages.is(subtitle.language(), name);
        // pictures look better than teletext
        let pictures = |subtitle: &&Subtitle| matches!(subtitle, Subtitle::Dvb { .. });
        let mut fitting = pmt.subtitles.iter().filter(speaks);
        fitting.clone().find(pictures).or_else(|| fitting.next())
    });
    let was_on = |subtitle: &&Subtitle| {
        kept.is_some_and(|kept| match **subtitle {
            Subtitle::Dvb { pid, .. } => pid == kept.subtitle,
            Subtitle::Teletext { pid, page, .. } => (pid, page) == (kept.teletext, kept.teletext_page),
        })
    };
    by_language.into_iter().next().or_else(|| pmt.subtitles.iter().find(was_on))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "## comment\n#\nger\tdeu\tde\tGerman\neng\teng\ten\tEnglish\nfre fra fr French\n\
                         gre\tell\tel\tGreek, Modern\nbroken\n";

    fn track(pid: u16, codec: AudioCodec, language: &str) -> Audio {
        Audio { pid, codec, language: language.into(), description: false, receiver_mix: false }
    }

    fn wishes() -> Wishes {
        let names = ["German", "English", ""].map(str::to_owned);
        Wishes {
            auto_audio: true,
            audio: names.clone(),
            description: false,
            dolby: false,
            auto_subtitles: true,
            subtitles: names,
        }
    }

    fn kept(audio: u16) -> Kept {
        Kept { audio, ..Default::default() }
    }

    #[test]
    fn language_table() {
        let languages = Languages::parse(TABLE);
        assert_eq!(languages.names().collect::<Vec<_>>(), ["German", "English", "French", "Greek, Modern"]);
        assert_eq!((languages.name("GER"), languages.name("deu")), ("German", "German"));
        assert_eq!((languages.name("ell"), languages.name("qaa")), ("Greek, Modern", "qaa"));
    }

    #[test]
    fn settings_by_default() {
        let path = std::env::temp_dir().join(format!("nn-dvb-{}-no-such-file", std::process::id()));
        let wishes = Wishes::new(&Settings::load(path).unwrap());
        assert_eq!(wishes.audio, ["German", "English", "French"]);
        assert!(wishes.auto_audio && wishes.dolby && !wishes.description && !wishes.auto_subtitles);
    }

    #[test]
    fn language_before_all_else() {
        let languages = Languages::parse(TABLE);
        let mut wishes = wishes();
        let mut tracks = [
            track(1, AudioCodec::Ac3, "fra"),
            track(2, AudioCodec::Mpeg, "eng"),
            track(3, AudioCodec::Mpeg, "Deu"),
            track(4, AudioCodec::Ac3, "ger"),
        ];
        let choose = |tracks: &[Audio], wishes: &Wishes| audio(tracks, wishes, &languages, Some(&kept(2)));
        assert_eq!(choose(&tracks, &wishes), Some(2));
        wishes.dolby = true;
        assert_eq!(choose(&tracks, &wishes), Some(3));
        // a description weighs more than the kind of sound, a voice alone is never taken
        wishes.description = true;
        tracks[2].description = true;
        assert_eq!(choose(&tracks, &wishes), Some(2));
        tracks[2].receiver_mix = true;
        assert_eq!(choose(&tracks, &wishes), Some(3));
        assert_eq!(choose(&tracks[..2], &wishes), Some(1));
    }

    /// ZAP-11
    #[test]
    fn without_a_language_the_kept_track() {
        let languages = Languages::parse(TABLE);
        let mut wishes = wishes();
        let tracks = [
            track(1, AudioCodec::Mpeg, "fra"),
            track(2, AudioCodec::Mpeg, ""),
            Audio { description: true, receiver_mix: true, ..track(3, AudioCodec::Ac3, "deu") },
            track(4, AudioCodec::Eac3, "mis"),
        ];
        let choose = |wishes: &Wishes, pid| audio(&tracks, wishes, &languages, Some(&kept(pid)));
        assert_eq!((choose(&wishes, 2), choose(&wishes, 9)), (Some(1), Some(0)));
        wishes.dolby = true;
        assert_eq!(choose(&wishes, 2), Some(3));
        assert_eq!(audio(&[], &wishes, &languages, None), None);
        // with languages switched off they do not matter
        let german = [track(1, AudioCodec::Mpeg, "eng"), track(2, AudioCodec::Mpeg, "deu")];
        let off = Wishes { auto_audio: false, dolby: false, ..wishes };
        assert_eq!(audio(&german, &off, &languages, None), Some(0));
    }

    #[test]
    fn subtitles() {
        let languages = Languages::parse(TABLE);
        let text = |language: &str, page| Subtitle::Teletext {
            pid: 20,
            language: language.into(),
            page,
            hearing_impaired: false,
        };
        let picture = |pid, language: &str| Subtitle::Dvb {
            pid,
            language: language.into(),
            kind: 0x10,
            composition: 1,
            ancillary: 1,
        };
        let subtitles = vec![text("deu", 0x150), picture(30, "eng"), picture(31, "deu")];
        let mut pmt = Pmt { subtitles, ..Default::default() };
        let mut wishes = wishes();
        assert_eq!(subtitle(&pmt, &wishes, &languages, None), Some(&pmt.subtitles[2]));
        pmt.subtitles.pop();
        // the dearer language even if only as teletext
        assert_eq!(subtitle(&pmt, &wishes, &languages, None), Some(&pmt.subtitles[0]));
        wishes.subtitles[0] = "none".into();
        assert_eq!(subtitle(&pmt, &wishes, &languages, None), Some(&pmt.subtitles[1]));
        wishes.auto_subtitles = false;
        assert_eq!(subtitle(&pmt, &wishes, &languages, Some(&kept(1))), None);
        let on = Kept { teletext: 20, teletext_page: 0x150, ..kept(1) };
        assert_eq!(subtitle(&pmt, &wishes, &languages, Some(&on)), Some(&pmt.subtitles[0]));
    }
}
