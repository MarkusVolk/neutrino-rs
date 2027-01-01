//! A programme of the guide in the media libraries of its broadcasters, by the public index of MediathekViewWeb.

use crate::webchannels::curl;
use nn_epg::Entry;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

const INDEX: &str = "https://mediathekviewweb.de/api/query";
const MOST: usize = 60;
/// Seconds between the guide and the library that still mean the same broadcast. It is less for a short programme, as
/// the one before has the same name.
const NEAR: std::ops::RangeInclusive<i64> = 10 * 60..=30 * 60;
/// Seconds. What has the same name and is shorter may be the edition of another day.
const FILM: i64 = 60 * 60;
/// So much of the name of an episode has to be there, in percent.
const EPISODE: usize = 60;
/// Seconds two copies of the same film may differ by.
const SAME: i64 = 60;
/// So much of what the library says has to be in the guide for a show of the same name to be the same, in percent.
const TEXT: usize = 50;
/// Words that name no episode.
const PLAIN: [&str; 4] = ["folge", "teil", "staffel", "episode"];
/// Other versions of a film, which are only played if the viewer picks them.
const VERSIONS: [&str; 13] = [
    "(ad)",
    "(dgs)",
    "(omu)",
    "(ov)",
    "audiodeskription",
    "hörfassung",
    "gebärden",
    "klare sprache",
    "originalversion",
    "originalfassung",
    "untertitel",
    "trailer",
    "teaser",
];

/// Broadcasters that show much of it in their own country only.
const AT_HOME: [&str; 2] = ["ORF", "SRF"];

/// What the guide says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub channel: String,
    pub title: String,
    /// The short text, which often begins with a line for the name of the episode.
    pub episode: String,
    /// The long text.
    pub about: String,
    pub start: i64,
    /// Seconds.
    pub length: i64,
}

impl Wanted {
    pub fn new(channel: String, entry: &Entry, episode: String, about: String) -> Self {
        let length = entry.duration.into();
        Self { channel, title: entry.title.clone(), episode, about, start: entry.start, length }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    /// The series.
    pub topic: String,
    pub channel: String,
    pub about: String,
    pub start: i64,
    pub length: Duration,
    pub address: String,
}

/// What was found; `sure` is the one that is meant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub sure: Option<Hit>,
    /// It cannot be another edition of a show, so that it may take the place of a recording.
    pub is_certain: bool,
    pub all: Vec<Hit>,
}

pub fn look(wanted: &Wanted) -> Result<Found, String> {
    let mut hits = Vec::new();
    for query in queries(&wanted.title) {
        hits = read(&ask(&query).map_err(|e| e.to_string())?).ok_or("no answer that can be read")?;
        let gone = gone(&hits);
        let mut places = 0..;
        hits.retain(|_| places.next().is_some_and(|at| !gone.contains(&at)));
        hits = without_copies(hits);
        if !hits.is_empty() {
            break;
        }
    }
    Ok(sort(wanted, hits))
}

/// The series that was asked for comes first, and an episode of it says so.
fn sort(wanted: &Wanted, mut hits: Vec<Hit>) -> Found {
    let (sure, is_certain) = match pick(wanted, &hits) {
        Some((hit, is_certain)) => (Some(hit.address.clone()), is_certain),
        None => (None, false),
    };
    let title = words(&wanted.title);
    let is_other = |hit: &Hit| words(&hit.topic) != title && !hit.title.starts_with(&wanted.title);
    hits.sort_by_cached_key(|hit| (is_version(hit), is_away(wanted, hit), is_other(hit)));
    for hit in &mut hits {
        if title.is_subset(&words(&hit.topic)) && !title.is_subset(&words(&hit.title)) {
            hit.title = format!("{}: {}", hit.topic, hit.title);
        }
    }
    let sure = sure.and_then(|address| hits.iter().find(|hit| hit.address == address).cloned());
    Found { sure, is_certain, all: hits }
}

/// What to ask for: the title, and then only its beginning.
fn queries(title: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut depth = 0_u32;
    for c in title.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let clean = |text: &str| {
        let text: String = text.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' }).collect();
        text.split_whitespace().filter(|word| *word != "-").collect::<Vec<_>>().join(" ")
    };
    let mut queries = vec![clean(&plain)];
    let first = [" - ", " – ", ": "].iter().filter_map(|by| plain.split_once(by)).map(|(first, _)| first);
    queries.extend(first.min_by_key(|first| first.len()).map(clean));
    queries.retain(|query| !query.is_empty());
    queries.dedup();
    queries
}

fn ask(query: &str) -> io::Result<Vec<u8>> {
    let question = json!({
        "queries": [{ "fields": ["title", "topic"], "query": query }],
        "sortBy": "timestamp", "sortOrder": "desc", "future": true, "offset": 0, "size": MOST,
    });
    let mut command = curl(INDEX, 20, "8M");
    command.args(["-H", "Content-Type: text/plain", "--data-binary", "@-"]);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let Some(mut input) = child.stdin.take() {
        // if it does not take it, it says why
        let _ = input.write_all(question.to_string().as_bytes());
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim_end().to_owned()))
}

/// The index keeps what the broadcasters have taken away. Who does not answer in time may still have it.
fn gone(hits: &[Hit]) -> HashSet<usize> {
    let mut command = Command::new("curl");
    command.args(["-sgLI", "--parallel", "--proto", "=http,https", "--max-redirs", "10", "--max-time", "5"]);
    command.args(["-A", "neutrino-rs", "-w", "%{urlnum} %{http_code}\n"]);
    for hit in hits {
        command.args(["-o", "/dev/null", "--url", &hit.address]);
    }
    let answer = if hits.is_empty() { Ok(Vec::new()) } else { command.output().map(|output| output.stdout) };
    answer.map(|answer| missing(&String::from_utf8_lossy(&answer))).unwrap_or_default()
}

/// The numbers of the addresses that do not exist.
fn missing(answer: &str) -> HashSet<usize> {
    let lines = answer.lines().filter_map(|line| line.split_once(' '));
    lines.filter(|(_, code)| ["404", "410"].contains(code)).filter_map(|(at, _)| at.parse().ok()).collect()
}

/// Several broadcasters offer the same one.
fn without_copies(all: Vec<Hit>) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    for hit in all {
        if !hits.iter().any(|known| known.title == hit.title && seconds(known).abs_diff(seconds(&hit)) < 5) {
            hits.push(hit);
        }
    }
    hits
}

fn read(answer: &[u8]) -> Option<Vec<Hit>> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let mut hits: Vec<Hit> = Vec::new();
    for entry in answer["result"]["results"].as_array()? {
        let text = |name: &str| entry[name].as_str().unwrap_or_default().trim().to_owned();
        let is_address = |address: &String| address.starts_with("https://") || address.starts_with("http://");
        let Some(address) = [text("url_video_hd"), text("url_video")].into_iter().find(is_address) else { continue };
        hits.push(Hit {
            title: text("title"),
            topic: text("topic"),
            channel: text("channel"),
            about: text("description"),
            start: entry["timestamp"].as_i64().unwrap_or(0),
            length: Duration::from_secs(entry["duration"].as_u64().unwrap_or(0)),
            address,
        });
    }
    Some(hits)
}

fn seconds(hit: &Hit) -> i64 {
    hit.length.as_secs() as i64
}

fn is_version(hit: &Hit) -> bool {
    let name = format!("{} {}", hit.title, hit.topic).to_lowercase();
    VERSIONS.iter().any(|version| name.contains(version))
}

/// It may not be shown here.
fn is_away(wanted: &Wanted, hit: &Hit) -> bool {
    AT_HOME.iter().any(|name| hit.channel.starts_with(name) && !wanted.channel.starts_with(name))
}

fn words(text: &str) -> HashSet<String> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| word.chars().count() > 2);
    words.map(str::to_lowercase).collect()
}

/// Which part or episode a title names.
fn numbers(text: &str) -> Vec<&str> {
    let numbers = text.split(|c: char| !c.is_ascii_digit()).filter(|number| !number.is_empty());
    numbers.map(|number| number.trim_start_matches('0')).collect()
}

/// Where and when it was made is no name of an episode.
fn is_origin(line: &str) -> bool {
    let is_year = |word: &str| word.len() == 4 && (word.starts_with("19") || word.starts_with("20"));
    is_film(line) || numbers(line).into_iter().any(is_year)
}

fn is_film(line: &str) -> bool {
    line.split(|c: char| !c.is_alphanumeric()).any(|word| word.to_lowercase().ends_with("film"))
}

/// All that names the programme and its episode is in what names the hit.
fn has_all(wanted: &Wanted, episode: &str, hit: &Hit) -> bool {
    let known = words(&format!("{} {}", hit.topic, hit.title));
    let named = numbers(&hit.title);
    let has = |word: &String| PLAIN.contains(&word.as_str()) || known.contains(word);
    words(&wanted.title).iter().chain(&words(episode)).all(has)
        && numbers(episode).iter().all(|number| named.contains(number))
}

/// A film has one edition only; of a show the texts have to agree.
fn is_same_edition(wanted: &Wanted, hit: &Hit) -> bool {
    if is_film(wanted.episode.lines().next().unwrap_or_default()) {
        return true;
    }
    let (about, known) = (words(&hit.about), words(&format!("{} {}", wanted.episode, wanted.about)));
    !about.is_empty() && about.intersection(&known).count() * 100 / about.len() >= TEXT
}

/// The one that is meant, and whether that is certain: of the same broadcast, of the same episode, or the only film of
/// this name.
fn pick<'a>(wanted: &Wanted, hits: &'a [Hit]) -> Option<(&'a Hit, bool)> {
    let slack = (wanted.length / 4).max(8 * 60);
    let fits = |hit: &&Hit| !is_version(hit) && !is_away(wanted, hit) && (seconds(hit) - wanted.length).abs() <= slack;
    let hits: Vec<_> = hits.iter().filter(fits).collect();
    let away = |hit: &&&Hit| (hit.start - wanted.start).abs();
    let near = wanted.length.clamp(*NEAR.start(), *NEAR.end());
    if let Some(hit) = hits.iter().filter(|hit| away(hit) < near).min_by_key(away) {
        return Some((hit, true));
    }
    let title = words(&wanted.title);
    let line = wanted.episode.lines().next().filter(|line| !is_origin(line)).unwrap_or_default();
    let mut episode = words(line);
    episode.retain(|word| !title.contains(word) && !PLAIN.contains(&word.as_str()));
    if !episode.is_empty() {
        let shared = |hit: &&&Hit| words(&hit.title).intersection(&episode).count() * 100 / episode.len();
        if let Some(hit) = hits.iter().filter(|hit| shared(hit) >= EPISODE).max_by_key(shared) {
            return Some((hit, has_all(wanted, line, hit)));
        }
    }
    let is_named = |hit: &&&Hit| words(&hit.title) == title && numbers(&hit.title) == numbers(&wanted.title);
    let named: Vec<_> = hits.iter().filter(is_named).filter(|_| !title.is_empty()).collect();
    let first = named.first()?;
    let is_same = |hit: &&&Hit| seconds(hit) >= FILM && (seconds(hit) - seconds(first)).abs() <= SAME;
    (named.len() == 1 || named.iter().all(is_same)).then(|| (**first, is_same_edition(wanted, first)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_798_740_000;

    fn hit(title: &str, minutes: u64, start: i64) -> Hit {
        Hit { title: title.into(), length: Duration::from_secs(minutes * 60), start, ..Hit::default() }
    }

    fn wanted(title: &str, episode: &str, minutes: i64) -> Wanted {
        Wanted { title: title.into(), episode: episode.into(), start: START, length: minutes * 60, ..Wanted::default() }
    }

    fn meant<'a>(wanted: &Wanted, hits: &'a [Hit]) -> Option<&'a Hit> {
        pick(wanted, hits).map(|(hit, _)| hit)
    }

    #[test]
    fn what_is_asked_for() {
        assert_eq!(queries("Ein Herz und eine Seele (12/25)"), ["Ein Herz und eine Seele"]);
        assert_eq!(queries("heute-show spezial - Das war's"), ["heute-show spezial Das war s", "heute-show spezial"]);
        assert_eq!(queries("Queen: Rock - Live"), ["Queen Rock Live", "Queen"]);
        assert!(queries("(1)").is_empty());
    }

    #[test]
    fn which_one_is_meant() {
        let day = 86_400;
        let hits =
            [hit("Part A", 45, START + day), hit("Part B", 44, START + 300), hit("Sea and Sand", 43, START - day)];
        assert_eq!(meant(&wanted("Coast", "", 45), &hits), Some(&hits[1]));
        let later = Wanted { start: START + 9 * day, ..wanted("Coast", "Sea and Sand. Coast", 45) };
        assert_eq!(meant(&later, &hits), Some(&hits[2]));
        assert_eq!(meant(&Wanted { episode: "Hills".into(), ..later }, &hits), None);
        // only a piece of it
        assert_eq!(meant(&wanted("Coast", "", 90), &hits), None);
    }

    #[test]
    fn the_series_comes_first() {
        let of = |topic: &str, title: &str| Hit { topic: topic.into(), address: title.into(), ..hit(title, 90, 0) };
        let hits =
            vec![of("Films", "How Coast was made"), of("Coast", "Hills (Originalversion)"), of("Coast", "Hills")];
        let found = sort(&wanted("Coast", "Hills\nFrance 2014", 90), hits);
        let titles: Vec<_> = found.all.iter().map(|hit| hit.title.as_str()).collect();
        assert_eq!(titles, ["Coast: Hills", "How Coast was made", "Coast: Hills (Originalversion)"]);
        assert_eq!(found.sure.unwrap().title, "Coast: Hills");
    }

    #[test]
    fn not_from_abroad() {
        let abroad = Hit { channel: "ORF".into(), ..hit("The Film", 90, START) };
        let here = Hit { channel: "3Sat".into(), ..hit("The Film", 90, 0) };
        let hits = [abroad, here];
        let film = wanted("The Film", "", 90);
        assert_eq!(meant(&film, &hits), Some(&hits[1]));
        assert_eq!(sort(&film, hits.to_vec()).all[1].channel, "ORF");
        assert_eq!(meant(&Wanted { channel: "ORF1 HD".into(), ..film }, &hits), Some(&hits[0]));
    }

    #[test]
    fn films_by_their_name() {
        let old = 1000;
        let film = [hit("The Film", 90, old), hit("The Film (Audiodeskription)", 90, old)];
        assert_eq!(meant(&wanted("The Film", "Drama 1999", 95), &film), Some(&film[0]));
        assert_eq!(meant(&wanted("The Film", "", 95), &film[1..]), None);
        // which of two is not known
        let two = [hit("The Film", 90, old), hit("The Film", 97, old)];
        assert_eq!(meant(&wanted("The Film", "", 95), &two), None);
        let copies = [hit("The Film", 90, old), hit("The Film", 91, 2 * old)];
        assert_eq!(meant(&wanted("The Film", "", 95), &copies), Some(&copies[0]));
        // the news of other days, or of an hour ago
        let news = [hit("News", 15, START - 86_400), hit("News", 15, START - 1200), hit("News", 15, old)];
        assert_eq!(meant(&wanted("News", "", 15), &news), None);
        let parts = [hit("The Film · Coast (2/2)", 44, old), hit("The Film · Coast (1/2)", 49, old)];
        assert_eq!(meant(&wanted("The Film - Coast (1/2)", "Drama 1999", 50), &parts), Some(&parts[1]));
        assert_eq!(meant(&wanted("The Film - Coast (02/2)", "", 50), &parts), Some(&parts[0]));
        assert_eq!(meant(&wanted("The Film - Coast", "", 50), &parts), None);
    }

    #[test]
    fn another_edition_is_not_certain() {
        let show = [Hit { about: "Guests sing songs of Bavaria".into(), ..hit("The Show", 90, 1000) }];
        let is_certain = |episode: &str, about: &str| {
            pick(&Wanted { about: about.into(), ..wanted("The Show", episode, 90) }, &show).unwrap().1
        };
        assert!(!is_certain("Best of brass", "Tonight with a choir and more songs."));
        assert!(!is_certain("", ""));
        assert!(is_certain("Best of brass", "Many guests sing the songs of Bavaria."));
        assert!(is_certain("Spielfilm Deutschland 1960", ""));
        let is_certain = |title: &str, episode: &str, hit: Hit| {
            pick(&wanted(title, episode, 45), &[hit]).is_some_and(|(_, is_certain)| is_certain)
        };
        let of = |topic: &str, title: &str| Hit { topic: topic.into(), ..hit(title, 45, 1000) };
        assert!(is_certain("Craft", "How to make mustard", of("Craft", "How to make mustard")));
        assert!(!is_certain("Craft", "How to make mustard", of("Craft", "How to make butter")));
        assert!(!is_certain("The Quiz - Christmas", "The hardest quiz", of("The Quiz", "The hardest quiz")));
        assert!(!is_certain("Concerts", "Concerto No. 1", of("Concerts", "Concerto No. 4")));
        assert!(!is_certain(
            "Anne - The Search",
            "Fernsehfilm Deutschland 2021",
            hit("Anne - Fernsehfilm Deutschland 2013", 45, 0)
        ));
        // a number alone names no episode
        let other = [hit("Folge 7: Sheep", 45, 1000)];
        assert_eq!(pick(&wanted("Farm", "Folge 8", 45), &other), None);
    }

    #[test]
    fn an_answer() {
        let entry = |title: &str, video: &str, hd: &str| {
            json!({"channel": "ARD", "topic": "T", "title": title, "description": "D", "timestamp": 5, "duration": 60,
                "url_video": video, "url_video_hd": hd})
        };
        let results = json!([
            entry("A", "https://a/s", "https://a/l"),
            entry("A", "https://b/s", ""),
            entry("B", "https://c/s", ""),
            entry("C", "file:///etc/passwd", "")
        ]);
        let all = read(json!({"result": {"results": results}}).to_string().as_bytes()).unwrap();
        assert_eq!(all.len(), 3);
        let hits = without_copies(all);
        let addresses: Vec<_> = hits.iter().map(|hit| hit.address.as_str()).collect();
        assert_eq!(addresses, ["https://a/l", "https://c/s"]);
        assert_eq!((hits[0].start, hits[0].length.as_secs(), hits[0].topic.as_str()), (5, 60, "T"));
        assert!(read(b"<html>").is_none());
    }

    #[test]
    fn what_is_gone() {
        assert_eq!(missing("0 404\n2 200\n1 410\n3 000\n4 403\n5 503\n"), HashSet::from([0, 1]));
        assert!(missing("curl: no").is_empty());
    }
}
