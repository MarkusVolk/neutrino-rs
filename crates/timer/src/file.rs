//! timerd.conf. The number at the end of a key is the timer it belongs to.

use crate::timer::{Action, State, Target, Timer, Tracks, moment};
use crate::{Repeat, Timers};
use nn_config::KeyValues;
use nn_dvb::ChannelId;

const IDS: &str = "IDS";
const LEAD: &str = "EXTRA_TIME_START";
const LAG: &str = "EXTRA_TIME_END";
/// Before and after a recording, in seconds, where the file says nothing.
const MARGIN: i64 = 300;

const KEYS: [&str; 20] = [
    "EVENT_TYPE",
    "EVENT_STATE",
    "PREVIOUS_STATE",
    "EVENT_REPEAT",
    "ANNOUNCE_TIME",
    "ALARM_TIME",
    "STOP_TIME",
    "REPEAT_COUNT",
    "STANDBY_ON",
    "EVENT_INFO_EPG_ID",
    "EVENT_INFO_EPG_STARTTIME",
    "EVENT_INFO_CHANNEL_ID",
    "EVENT_INFO_APIDS",
    "REC_DIR",
    "EPG_TITLE",
    "EPG_TITLE_GIVEN",
    "RECORDING_SAFETY",
    "EPG_AUTO_ADJUST",
    "MESSAGE",
    "NAME",
];

/// What a file holds, before the clock tells which of the timers are still ahead.
#[derive(Debug, Default)]
pub(crate) struct Loaded {
    pub lead: i64,
    pub lag: i64,
    pub timers: Vec<Timer>,
    /// Keys of nobody.
    pub rest: KeyValues,
}

pub(crate) fn read(file: &KeyValues) -> Loaded {
    // the old program cut texts in the middle of a letter, and a whole text is not lost for that
    let text = KeyValues::parse(String::from_utf8_lossy(&file.to_bytes()).as_bytes());
    let margin = |key| text.get(key).map_or(MARGIN, |value| moment(number(value)));
    let ids: Vec<&str> = text.get(IDS).unwrap_or("").split(',').map(str::trim).collect();
    let timers = ids.iter().filter_map(|id| timer(&text, id)).collect();

    let mut rest = file.clone();
    for key in text.keys() {
        if let Some((name, id)) = split(key)
            && (KEYS.contains(&name) || ids.contains(&id))
        {
            rest.remove(key);
        }
    }
    Loaded { lead: margin(LEAD), lag: margin(LAG), timers, rest }
}

/// None for a kind that is not kept: unknown, never used, or an immediate recording of another version.
fn timer(file: &KeyValues, id: &str) -> Option<Timer> {
    let get = |name: &str| file.get(&format!("{name}_{id}"));
    let int = |name: &str| get(name).map_or(0, number);
    let text = |name: &str| get(name).unwrap_or("").trim_end_matches(char::REPLACEMENT_CHARACTER).to_string();
    let flag = |name: &str| get(name).is_some_and(|value| value != "false" && value != "0");
    let or_true = |name: &str| get(name).is_none_or(|value| number(value) != 0);
    let target = || Target {
        channel: ChannelId(int("EVENT_INFO_CHANNEL_ID") as u64),
        epg_id: int("EVENT_INFO_EPG_ID") as u64,
        epg_start: moment(int("EVENT_INFO_EPG_STARTTIME")),
        tracks: Tracks(int("EVENT_INFO_APIDS") as u8),
        dir: text("REC_DIR"),
        title: text("EPG_TITLE"),
        title_given: flag("EPG_TITLE_GIVEN"),
        margins: or_true("RECORDING_SAFETY"),
        adjust: or_true("EPG_AUTO_ADJUST"),
    };
    let mut action = match int("EVENT_TYPE") {
        1 => Action::Shutdown,
        3 => Action::Zap(target()),
        4 => Action::Standby(flag("STANDBY_ON")),
        5 => Action::Record(target()),
        6 => Action::Remind(text("MESSAGE")),
        7 => Action::Sleep,
        8 => Action::Plugin(text("NAME")),
        _ => return None,
    };
    action.cut_texts();
    let record = matches!(action, Action::Record(_));
    let own =
        |key: &str| split(key).filter(|(name, of)| *of == id && !KEYS.contains(name)).map(|(name, _)| name.into());
    Some(Timer {
        id: 0,
        state: State::from_number(int("EVENT_STATE")),
        previous: State::from_number(int("PREVIOUS_STATE")),
        announce: moment(int("ANNOUNCE_TIME")),
        alarm: moment(int("ALARM_TIME")),
        stop: if record { moment(int("STOP_TIME")) } else { 0 },
        repeat: Repeat::from_number(int("EVENT_REPEAT")),
        count: int("REPEAT_COUNT").try_into().unwrap_or(0),
        action,
        extra: file.keys().filter_map(|key| Some((own(key)?, file.get(key)?.into()))).collect(),
    })
}

fn split(key: &str) -> Option<(&str, &str)> {
    key.rsplit_once('_').filter(|(_, id)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// As the old program reads numbers: what follows them does not matter, and garbage is 0.
fn number(text: &str) -> i64 {
    match text {
        "true" => return 1,
        "false" => return 0,
        _ => {}
    }
    let text = text.trim_start();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let digits = digits.bytes().map_while(|b| b.is_ascii_digit().then(|| i64::from(b - b'0')));
    digits.fold(0i64, |sum, digit| sum.saturating_mul(10).saturating_add(sign * digit))
}

pub(crate) fn write(timers: &Timers) -> KeyValues {
    let mut file = timers.rest.clone();
    file.set(LEAD, &timers.lead.to_string());
    file.set(LAG, &timers.lag.to_string());
    let ids: Vec<String> = timers.timers.iter().map(|timer| timer.id.to_string()).collect();
    if ids.is_empty() {
        file.remove(IDS);
    } else {
        file.set(IDS, &ids.join(","));
    }
    for timer in &timers.timers {
        let mut set = |name: &str, value: &str| {
            file.set(&format!("{name}_{}", timer.id), value);
        };
        for (name, value) in &timer.extra {
            set(name, value);
        }
        let kind = match &timer.action {
            Action::Shutdown => 1,
            Action::Zap(_) => 3,
            Action::Standby(_) => 4,
            Action::Record(_) => 5,
            Action::Remind(_) => 6,
            Action::Sleep => 7,
            Action::Plugin(_) => 8,
        };
        for (name, value) in [
            ("EVENT_TYPE", kind),
            ("EVENT_STATE", timer.state as i64),
            ("PREVIOUS_STATE", timer.previous as i64),
            ("EVENT_REPEAT", timer.repeat.number()),
            ("ANNOUNCE_TIME", timer.announce),
            ("ALARM_TIME", timer.alarm),
            ("STOP_TIME", timer.stop),
            ("REPEAT_COUNT", i64::from(timer.count)),
        ] {
            set(name, &value.to_string());
        }
        match &timer.action {
            Action::Standby(on) => set("STANDBY_ON", &on.to_string()),
            Action::Remind(text) => set("MESSAGE", text),
            Action::Plugin(name) => set("NAME", name),
            Action::Zap(target) | Action::Record(target) => {
                set("EVENT_INFO_EPG_ID", &(target.epg_id as i64).to_string());
                set("EVENT_INFO_EPG_STARTTIME", &target.epg_start.to_string());
                set("EVENT_INFO_CHANNEL_ID", &(target.channel.0 as i64).to_string());
                set("EVENT_INFO_APIDS", &target.tracks.0.to_string());
                set("REC_DIR", &target.dir);
                set("EPG_TITLE", &target.title);
                set("EPG_TITLE_GIVEN", &target.title_given.to_string());
                set("RECORDING_SAFETY", &u8::from(target.margins).to_string());
                set("EPG_AUTO_ADJUST", &u8::from(target.adjust).to_string());
            }
            Action::Shutdown | Action::Sleep => {}
        }
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testworld::FakeWorld;

    fn sample() -> KeyValues {
        KeyValues::parse(include_bytes!("../../../tests/data/files/timerd.conf"))
    }

    /// TIM-01, TIM-04, TIM-05; what is expected stands in tests/data/files/expected.md
    #[test]
    fn a_file_of_the_old_program() {
        let mut timers = Timers::new(Some(sample()));
        assert_eq!(timers.margins(), (120, 600));
        // 2023: number 12 is over, 22, 24 and 25 are nothing that is known
        timers.tick(Some(1_700_000_000), &FakeWorld::default());
        let list: Vec<_> = timers.list().iter().map(|t| (t.id, t.alarm, t.repeat)).collect();
        let (days, soon) = (Repeat::Weekdays(0b1_1001), 2_000_000_000);
        // Monday, Thursday, Friday at 03:46:40, and the clock was at a Tuesday
        let dates = [(1, soon + 60, Repeat::Once), (2, 1_700_102_800, days), (3, soon, Repeat::Once)];
        assert_eq!(list[..3], dates);
        assert_eq!(list[3..], [(4, soon, Repeat::Once), (5, soon, Repeat::Once)]);

        let target = timers.get(1).unwrap().target().unwrap();
        assert_eq!((target.title.as_str(), target.title_given), ("Title #1 of 2", true));
        assert_eq!((target.tracks, target.margins, target.adjust), (Tracks(5), true, true));
        assert_eq!((target.epg_id, target.channel.0 as i64), (1 << 48, -3_999_999_999_999_999));
        let target = timers.get(2).unwrap().target().unwrap();
        assert_eq!((target.margins, target.adjust, target.title_given), (false, false, false));
        assert_eq!(timers.get(2).unwrap().stop, 1_700_106_400);
        assert_eq!(timers.get(3).unwrap().action, Action::Remind("123456789012345678901234567890".into()));
        assert_eq!(timers.get(4).unwrap().action, Action::Plugin("some_plugin".into()));
        assert_eq!(timers.get(5).unwrap().action, Action::Standby(true));

        let file = write(&timers);
        for (key, value) in [
            ("IDS", "1,2,3,4,5"),
            ("EXTRA_TIME_START", "120"),
            ("EVENT_TYPE_1", "5"),
            ("EVENT_INFO_CHANNEL_ID_1", "-3999999999999999"),
            ("EPG_TITLE_GIVEN_1", "true"),
            ("RECORDING_SAFETY_2", "0"),
            ("EVENT_REPEAT_2", "13056"),
            ("STANDBY_ON_5", "true"),
        ] {
            assert_eq!(file.get(key), Some(value), "{key}");
        }
        assert!(!file.keys().any(|key| key.ends_with("_20") || key.ends_with("_12")));
        let again = read(&file);
        let without_ids = |timers: &[Timer]| timers.iter().map(|t| Timer { id: 0, ..t.clone() }).collect::<Vec<_>>();
        assert_eq!(without_ids(&again.timers), without_ids(timers.list()));
    }

    /// TIM-07
    #[test]
    fn margins_without_a_file_or_a_key() {
        let mut timers = Timers::new(None);
        assert_eq!((timers.margins(), timers.changed()), ((300, 300), true));
        assert_eq!(Timers::new(Some(KeyValues::default())).margins(), (300, 300));
        timers.tick(Some(1), &FakeWorld::default());
        assert_eq!(write(&timers).to_bytes(), b"EXTRA_TIME_END=300\nEXTRA_TIME_START=300\n");
    }

    #[test]
    fn what_nobody_knows_stays() {
        let file = b"IDS=7,9\nEVENT_TYPE_7=1\nALARM_TIME_7=50\nNEW_KEY_7=a\nNEW_KEY_9=gone with its timer\nother=b\nBYTES=\xff\n";
        let mut timers = Timers::new(Some(KeyValues::parse(file)));
        timers.tick(Some(1), &FakeWorld::default());
        let file = write(&timers);
        assert_eq!((file.get("NEW_KEY_1"), file.get("other")), (Some("a"), Some("b")));
        assert!(file.to_bytes().windows(9).any(|line| line == b"\nBYTES=\xff\n"));
        assert!(!file.keys().any(|key| key.ends_with("_7") || key.ends_with("_9")));
    }

    #[test]
    fn broken_values() {
        for (text, value) in [(" 12x", 12), ("-5", -5), ("x", 0), ("", 0), ("-", 0), ("true", 1), ("+7\r", 7)] {
            assert_eq!(number(text), value, "{text:?}");
        }
        assert_eq!((number("99999999999999999999"), number("-99999999999999999999")), (i64::MAX, i64::MIN));
        // the last letter is cut in half, and the times are nonsense
        let file = b"IDS=1,1,-3,x\nEVENT_TYPE_1=6\nMESSAGE_1=gr\xc3\xbc\xc3\nANNOUNCE_TIME_1=-9\nEVENT_STATE_1=77\n\
            ALARM_TIME_1=9223372036854775807\nREPEAT_COUNT_1=-1\n";
        let timers = read(&KeyValues::parse(file)).timers;
        assert_eq!((timers.len(), timers[0].announce, timers[0].state), (2, 0, State::Scheduled));
        assert_eq!(timers[0].action, Action::Remind("gr\u{fc}".into()));
        let mut timers = Timers::new(Some(KeyValues::parse(file)));
        for now in [0, i64::from(i32::MAX), 1 << 41] {
            timers.tick(Some(now), &FakeWorld::default());
        }
    }

    /// TIM-06: the old program could not go beyond January 2038
    #[test]
    fn after_2038() {
        let file = KeyValues::parse(b"IDS=1\nEVENT_TYPE_1=1\nALARM_TIME_1=2500000000\n");
        assert_eq!(read(&file).timers[0].alarm, 2_500_000_000);
    }
}
