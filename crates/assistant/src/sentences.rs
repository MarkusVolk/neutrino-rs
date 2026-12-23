//! Sentences the assistant understands by itself, for a box without a language model. They are German and English.

use crate::Tv;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    Help,
    Status,
    Zap,
    Guide,
    Tonight,
    Find,
    Record,
    Remind,
    Timers,
    Forget,
    Louder,
    Quieter,
    Volume,
    Mute,
    Unmute,
    Standby,
    Channels,
}

/// A star stands for what the wish is about. The first sentence that fits counts, so of two that could both fit the
/// longer one comes first.
#[rustfmt::skip]
const SENTENCES: &[(Wish, &[&str])] = &[
    (Wish::Help, &["hilfe", "befehle", "was kannst du", "help", "commands", "what can you do"]),
    (Wish::Mute, &["ton aus", "ton ausschalten", "stumm", "stummschalten", "mute"]),
    (Wish::Unmute, &["ton an", "ton ein", "ton einschalten", "ton wieder an", "unmute"]),
    (Wish::Louder, &["lauter", "mach lauter", "louder", "volume up"]),
    (Wish::Quieter, &["leiser", "mach leiser", "quieter", "volume down"]),
    (Wish::Volume, &["lautstärke auf *", "lautstärke *", "volume to *", "volume *"]),
    (Wish::Standby, &["standby", "ausschalten", "schalte aus", "schalt aus", "gute nacht", "turn off", "switch off", "power off", "good night"]),
    (Wish::Timers, &["timer", "timerliste", "timer anzeigen", "zeige timer", "zeig timer", "geplante aufnahmen", "was wird aufgenommen", "timers", "show timers", "list timers"]),
    (Wish::Forget, &["lösche timer *", "lösch timer *", "timer * löschen", "delete timer *", "remove timer *", "cancel timer *"]),
    (Wish::Channels, &["sender", "senderliste", "kanäle", "kanalliste", "welche sender gibt es", "channels", "channel list", "list channels", "sender mit *", "suche sender *", "kanäle mit *", "channels with *"]),
    (Wish::Status, &["status", "was läuft", "was läuft gerade", "was läuft jetzt", "was läuft da", "was läuft danach", "was kommt gerade", "was kommt jetzt", "was kommt danach", "was kommt als nächstes", "what's on", "whats on", "what is on", "what's on now", "what is on now", "what's next", "whats next", "what is next"]),
    (Wish::Tonight, &["heute abend", "was kommt heute abend", "was läuft heute abend", "tonight", "what's on tonight", "what is on tonight", "was kommt heute abend auf *", "was kommt heute abend im *", "was läuft heute abend auf *", "was läuft heute abend im *", "what's on tonight on *", "what is on tonight on *"]),
    (Wish::Guide, &["epg", "programm", "programmübersicht", "guide", "was läuft gerade auf *", "was läuft jetzt auf *", "was läuft gerade im *", "was läuft jetzt im *", "was läuft auf *", "was läuft im *", "was kommt gerade auf *", "was kommt gerade im *", "was kommt auf *", "was kommt im *", "programm von *", "programm auf *", "epg von *", "epg for *", "epg *", "guide for *", "what's on on *", "what is on on *", "what's on *", "whats on *", "what is on *"]),
    (Wish::Record, &["nimm das auf", "nimm das hier auf", "nimm die sendung auf", "nimm auf", "aufnehmen", "das aufnehmen", "aufnahme", "record", "record this", "record that", "nimm * auf", "aufnahme von *", "* aufnehmen", "record *"]),
    (Wish::Remind, &["erinnere mich an *", "erinner mich an *", "remind me of *", "remind me about *"]),
    (Wish::Find, &["suche nach *", "such nach *", "suche *", "such *", "finde *", "wann kommt *", "wann läuft *", "search for *", "search *", "find *", "when is * on", "when is *"]),
    (Wish::Zap, &["schalte um auf *", "schalte um zu *", "schalte auf *", "schalte zu *", "schalt um auf *", "schalt auf *", "schalt zu *", "umschalten auf *", "wechsle auf *", "wechsle zu *", "wechsel auf *", "wechsel zu *", "gehe auf *", "gehe zu *", "geh auf *", "geh zu *", "* einschalten", "kanal *", "switch to *", "change to *", "go to *", "zap to *", "tune to *", "put on *", "watch *", "channel *"]),
];

/// Said for a channel without being its name.
const OTHER_NAMES: [(&str, &str); 5] =
    [("ersten", "das erste"), ("erste", "das erste"), ("ard", "das erste"), ("zweiten", "zdf"), ("zweite", "zdf")];
/// Words that say nothing.
const FILLERS: [&str; 4] = ["bitte", "mal", "doch", "please"];
const ARTICLES: [&str; 6] = ["das ", "dem ", "den ", "der ", "die ", "the "];
const VOLUME_STEP: i64 = 10;
const FEW_PROGRAMMES: i64 = 6;

/// What is to be done.
#[derive(Debug, PartialEq)]
pub enum Command {
    Help,
    Run(&'static str, Map<String, Value>),
}

fn simple(text: &str) -> String {
    let text = text.to_lowercase();
    let text = text.trim_end_matches(|c: char| ".!?".contains(c) || c.is_whitespace());
    let words = text.split(|c: char| c == ',' || c.is_whitespace());
    words.filter(|word| !word.is_empty() && !FILLERS.contains(word)).collect::<Vec<_>>().join(" ")
}

/// What the star stands for, nothing without one.
fn fits<'a>(said: &'a str, sentence: &str) -> Option<&'a str> {
    let Some((head, tail)) = sentence.split_once('*') else { return (said == sentence).then_some("") };
    said.strip_prefix(head)?.strip_suffix(tail).filter(|about| !about.is_empty())
}

fn number(text: &str) -> Option<i64> {
    let is_one = text.len() <= 5 && text.bytes().all(|b| b.is_ascii_digit());
    text.parse().ok().filter(|_| is_one)
}

/// The channel that was meant: the name of one may begin with what looks like an article.
fn channel(said: &str, tv: &dyn Tv) -> String {
    let other = |said: &str| OTHER_NAMES.iter().find(|(name, _)| *name == said).map(|(_, channel)| *channel);
    if let Some(channel) = other(said) {
        return channel.into();
    }
    let rest = ARTICLES.iter().find_map(|article| said.strip_prefix(article)).filter(|_| !tv.has_channel(said));
    match rest {
        Some(rest) if tv.has_channel(rest) => rest,
        Some(rest) => other(rest).unwrap_or(said),
        None => said,
    }
    .into()
}

pub fn understand(text: &str, tv: &dyn Tv) -> Option<Command> {
    let said = simple(text);
    let all = SENTENCES.iter().flat_map(|(wish, sentences)| sentences.iter().map(move |sentence| (*wish, *sentence)));
    let found = all.into_iter().find_map(|(wish, sentence)| Some((wish, fits(&said, sentence)?)));
    // nothing but a channel is the wish to see it
    let (wish, about) = found.or_else(|| tv.has_channel(&said).then_some((Wish::Zap, &*said)))?;
    let mut input = Map::new();
    let mut set = |name: &str, value: Value| drop(input.insert(name.into(), value));
    let tool = match wish {
        Wish::Help => return Some(Command::Help),
        Wish::Status => "tv_status",
        Wish::Zap => {
            set("channel", channel(about, tv).into());
            "tv_zap"
        }
        Wish::Guide | Wish::Tonight => {
            if wish == Wish::Tonight {
                set("from", tv.tonight().into());
            }
            if !about.is_empty() {
                set("channel", channel(about, tv).into());
            }
            set("limit", FEW_PROGRAMMES.into());
            "tv_epg"
        }
        Wish::Find => {
            set("query", about.into());
            "tv_epg_search"
        }
        Wish::Record | Wish::Remind => {
            set("kind", if wish == Wish::Record { "record" } else { "zap" }.into());
            if !about.is_empty() {
                set("title", about.into());
            }
            "tv_timer_add"
        }
        Wish::Timers => "tv_timers",
        Wish::Forget => {
            set("id", number(about)?.into());
            "tv_timer_remove"
        }
        Wish::Louder | Wish::Quieter => {
            let by = if wish == Wish::Louder { VOLUME_STEP } else { -VOLUME_STEP };
            set("percent", (tv.volume() + by).clamp(0, 100).into());
            "tv_volume"
        }
        Wish::Volume => {
            // with or without the unit
            set("percent", number(about.split([' ', '%']).next()?)?.into());
            "tv_volume"
        }
        Wish::Mute | Wish::Unmute => {
            set("mute", (wish == Wish::Mute).into());
            "tv_volume"
        }
        Wish::Standby => "tv_standby",
        Wish::Channels => {
            if !about.is_empty() {
                set("query", about.into());
            }
            "tv_channels"
        }
    };
    Some(Command::Run(tool, input))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Box;

    fn told(text: &str) -> Option<(&'static str, String)> {
        match understand(text, &Box::default())? {
            Command::Help => Some(("help", String::new())),
            Command::Run(tool, input) => Some((tool, Value::Object(input).to_string())),
        }
    }

    #[test]
    fn sentences_and_what_they_mean() {
        for (text, tool, input) in [
            ("Schalte bitte um auf ZDF!", "tv_zap", r#"{"channel":"zdf"}"#),
            ("switch to the zdf", "tv_zap", r#"{"channel":"zdf"}"#),
            ("Schalte auf das Erste", "tv_zap", r#"{"channel":"das erste"}"#),
            ("Schalt auf ARD", "tv_zap", r#"{"channel":"das erste"}"#),
            ("ZDF", "tv_zap", r#"{"channel":"zdf"}"#),
            ("Was läuft?", "tv_status", "{}"),
            ("was läuft heute Abend im Zweiten", "tv_epg", r#"{"channel":"zdf","from":"2026-12-23 20:00","limit":6}"#),
            ("Wann kommt Tatort", "tv_epg_search", r#"{"query":"tatort"}"#),
            ("Nimm Tatort auf", "tv_timer_add", r#"{"kind":"record","title":"tatort"}"#),
            ("nimm das auf", "tv_timer_add", r#"{"kind":"record"}"#),
            ("remind me of the news", "tv_timer_add", r#"{"kind":"zap","title":"the news"}"#),
            ("Lösche Timer 5", "tv_timer_remove", r#"{"id":5}"#),
            ("lauter", "tv_volume", r#"{"percent":100}"#),
            ("mach mal leiser", "tv_volume", r#"{"percent":85}"#),
            ("Lautstärke auf 40 %", "tv_volume", r#"{"percent":40}"#),
            ("Ton aus.", "tv_volume", r#"{"mute":true}"#),
            ("gute Nacht", "tv_standby", "{}"),
            ("Sender mit sport", "tv_channels", r#"{"query":"sport"}"#),
            ("Hilfe", "help", ""),
        ] {
            assert_eq!(told(text), Some((tool, input.into())), "{text}");
        }
    }

    #[test]
    fn anything_else_is_not_guessed() {
        for text in ["", "Wie wird das Wetter?", "lösche timer morgen", "lautstärke hoch", "123456"] {
            assert_eq!(told(text), None, "{text}");
        }
    }
}
