use nn_config::table::{self, *};
use nn_config::{KeyValues, Kind, Settings};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

/// A copy of a sample that may be written to.
struct Copy(PathBuf);

impl Copy {
    fn new(test: &str, sample: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("nn-config-{test}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        if let Some(sample) = sample {
            let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/data/files");
            fs::copy(format!("{data}/{sample}"), dir.join("neutrino.conf")).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join("neutrino.conf")
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_file_of_the_old_program() {
    let copy = Copy::new("old", Some("neutrino.conf"));
    let mut settings = Settings::load(copy.path()).unwrap();
    assert!(!settings.is_first_start());
    assert_eq!(settings.get(LANGUAGE), "deutsch");
    assert_eq!(settings.get(EPG_DIR), "/media/record/epg # beside the recordings");
    assert_eq!(settings.get(VIDEO_MODE), 13);
    assert_eq!((settings.get(EPG_SAVE), settings.get(EPG_SAVE_STANDBY)), (true, false));
    assert_eq!(settings.get(STARTCHANNELTV_ID), -3999999999999999);
    assert_eq!((settings.get(EPG_CACHE_TIME), settings.get(EPG_SEARCH_HISTORY_MAX)), (7, 2));

    settings.set(EPG_CACHE_TIME, 1000);
    settings.save().unwrap();
    let file = KeyValues::load(&copy.path()).unwrap().unwrap();
    let values = ["epg_cache_time", "some_unknown_key", "last_line_without_newline", "network_nfs_dir_0", "#saved"];
    let expected = ["99", "kept", "yes", "/export/a=b", "old # tail stays"];
    assert_eq!(values.map(|key| file.get(key).unwrap()), expected);
    // scripts look for this one
    assert_eq!(file.get("network_nfs_recordingdir"), Some("/media/record/movies"));
    assert!(table::ALL.iter().all(|setting| file.contains(setting.key)));
}

#[test]
fn an_older_file_is_brought_up_to_date() {
    let copy = Copy::new("older", Some("neutrino-old.conf"));
    let settings = Settings::load(copy.path()).unwrap();
    let file = settings.file();
    let expected = [
        ("infobar_casystem_display", "1"),
        ("infobar_casystem_frame", "1"),
        ("ci_pincode_0", "0815"),
        ("screen_StartX_a_0", "40"),
        ("screen_EndX_a_0", "1239"),
        ("youtube_api_key", "made-up-key"),
        ("channellist_epgtext_alignment", "2"),
        ("menu_Head_red", "10"),
    ];
    for (key, value) in expected {
        assert_eq!(file.get(key), Some(value), "{key}");
    }
    let gone = "casystem_display casystem_frame ci_pincode screen_StartX_a_1 screen_EndX_a_1 osd_resolution ttx_font_file \
                youtube_dev_id infobar_cn channellist_epgtext_align_right";
    assert_eq!(gone.split_whitespace().find(|key| file.contains(key)), None);
    assert_eq!(settings.get(FONT_FILE_MONOSPACE), "/usr/share/tuxbox/fonts/tuxtxt.ttf");
}

#[test]
fn a_carriage_return_belongs_to_the_value() {
    let copy = Copy::new("crlf", Some("crlf.conf"));
    assert_eq!(Settings::load(copy.path()).unwrap().get(LANGUAGE), "deutsch\r");
}

#[test]
fn without_a_file() {
    let copy = Copy::new("none", None);
    let mut settings = Settings::load(copy.path()).unwrap();
    assert!(settings.is_first_start());
    settings.set_default(HDMI_CEC_MODE, 3);
    assert_eq!(settings.get(HDMI_CEC_MODE), 3);
    settings.set(HDMI_CEC_MODE, 0);
    settings.reset(HDMI_CEC_MODE);
    settings.save().unwrap();
    let again = Settings::load(copy.path()).unwrap();
    assert_eq!((again.is_first_start(), again.get(HDMI_CEC_MODE)), (false, 3));

    // nothing changed, nothing written
    fs::remove_file(copy.path()).unwrap();
    settings.save().unwrap();
    assert!(!copy.path().exists());
    settings.export(&copy.0.join("copy.conf")).unwrap();
    assert_eq!(KeyValues::load(&copy.0.join("copy.conf")).unwrap().as_ref(), Some(again.file()));
}

#[test]
fn the_table_is_sound() {
    let mut keys = HashSet::new();
    for setting in table::ALL {
        assert!(keys.insert(setting.key), "{} is there twice", setting.key);
        let sound = match setting.kind {
            Kind::Int { default, min, max } => (min..=max).contains(&default),
            Kind::Choice { default, values } => {
                let numbers: HashSet<_> = values.iter().map(|(value, _)| value).collect();
                numbers.len() == values.len() && numbers.contains(&default)
            }
            Kind::Bool { .. } | Kind::Text { .. } => true,
        };
        assert!(sound, "{}", setting.key);
    }
}
