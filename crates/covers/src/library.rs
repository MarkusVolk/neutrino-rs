//! The open searches of the media libraries of ARD and arte. That of ARD knows the programmes of ZDF, too.

use crate::title::{Match, before_brackets, compare, parts, plain, words};
use crate::{Net, escaped};
use nn_record::episodes::without_part;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const ARD: &str = "https://api.ardmediathek.de/page-gateway";
/// Shorter videos are trailers and clips.
const SHORTEST: i64 = 5 * 60;
/// So long the posters of the rubrics are good for.
const POSTERS_AGE: Duration = Duration::from_secs(24 * 3600);

/// Who has a channel in its library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library {
    Ard,
    Zdf,
    Arte,
}

impl Library {
    pub fn of(channel: &str) -> Option<Self> {
        const ARD: [&str; 17] = [
            "erste",
            "ard",
            "br",
            "hr",
            "mdr",
            "ndr",
            "bremen",
            "rbb",
            "sr",
            "swr",
            "wdr",
            "one",
            "tagesschau24",
            "phoenix",
            "kika",
            "alpha",
            "3sat",
        ];
        let words = words(channel);
        let any = |fits: &dyn Fn(&str) -> bool| words.split(' ').any(fits);
        if any(&|word| word.starts_with("zdf")) {
            Some(Self::Zdf)
        } else if any(&|word| word == "arte") {
            Some(Self::Arte)
        } else {
            any(&|word| ARD.contains(&word)).then_some(Self::Ard)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub address: String,
    pub fits: Match,
    /// A poster of its own, not cut out of a wide picture.
    pub is_upright: bool,
}

fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

fn list<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// The address of a picture of ARD in a width.
fn sized(address: &str, width: u32) -> String {
    if address.contains("{width}") {
        address.replace("{width}", &width.to_string())
    } else if address.contains("w=") {
        address.to_owned()
    } else {
        format!("{address}{}w={width}", if address.contains('?') { '&' } else { '?' })
    }
}

fn picture_of(teaser: &Value, fits: Match) -> Option<Picture> {
    let source = |shape: &str| Some(text(&teaser["images"][shape], "src")).filter(|source| !source.is_empty());
    let (address, is_upright) = match source("aspect3x4") {
        Some(upright) => (sized(upright, 600), true),
        None => (sized(source("aspect16x9")?, 768), false),
    };
    Some(Picture { address, fits, is_upright })
}

fn better(best: &mut Option<Picture>, found: Option<Picture>) {
    if let Some(found) = found.filter(|found| best.as_ref().is_none_or(|best| found.fits > best.fits)) {
        *best = Some(found);
    }
}

/// Shows ("grouping") or single videos ("vod").
fn search(net: &Net, kind: &str, query: &str) -> Vec<Value> {
    let ask = |query: &str| {
        let address = format!("{ARD}/widgets/ard/search/{kind}?pageSize=10&searchString={}", escaped(query));
        net.json(&address).map(|answer| list(&answer, "teasers").to_vec()).unwrap_or_default()
    };
    let found = ask(query);
    // nothing may be found for a title with a hyphen
    if found.is_empty() && query.contains('-') { ask(&query.replace('-', " ")) } else { found }
}

fn is_show(teaser: &Value) -> bool {
    text(teaser, "type") == "show"
}

fn is_long(teaser: &Value) -> bool {
    teaser["duration"].as_i64().unwrap_or(0) >= SHORTEST
}

/// The show of this title, else the video of a programme that is none.
pub fn ard(net: &Net, title: &str) -> Option<Picture> {
    let query = without_part(title);
    let mut best = None;
    for teaser in search(net, "grouping", query).iter().filter(|teaser| is_show(teaser)) {
        let fits = compare(text(teaser, "shortTitle"), query);
        better(&mut best, picture_of(teaser, fits).filter(|_| fits > Match::No));
    }
    if best.as_ref().is_none_or(|best| best.fits < Match::Same) {
        for teaser in search(net, "vod", query).iter().filter(|teaser| is_long(teaser)) {
            let name = text(teaser, "longTitle");
            // a numbered episode after the name of the show
            let show = name.split_once(" - Folge ").map(|(show, _)| show);
            let is_same = |name: &str| compare(name, query) == Match::Same;
            if is_same(before_brackets(name)) || show.is_some_and(is_same) {
                better(&mut best, picture_of(teaser, Match::Same));
            }
        }
    }
    if let Some((show, _)) = query.split_once(": ").filter(|_| best.is_none()) {
        for teaser in search(net, "grouping", show).iter().filter(|teaser| is_show(teaser)) {
            if compare(text(teaser, "shortTitle"), show) == Match::Same {
                better(&mut best, picture_of(teaser, Match::Part));
            }
        }
    }
    best
}

/// The upright poster of an episode on the page of its series, else the picture the search finds.
pub fn ard_episode(net: &Net, series: &str, episode: &str) -> Option<String> {
    let ascii = series.to_ascii_lowercase();
    let slug: Vec<&str> = ascii.split(|c: char| !c.is_ascii_alphanumeric()).filter(|part| !part.is_empty()).collect();
    let wanted = plain(episode);
    if !slug.is_empty() {
        let page = net.json(&format!("{ARD}/pages/ard/editorial/{}?embedded=true", slug.join("-")));
        let widgets = page.as_ref().map_or(&[][..], |page| list(page, "widgets"));
        let found = widgets.iter().flat_map(|widget| list(widget, "teasers")).find_map(|teaser| {
            let title = Some(text(teaser, "longTitle")).filter(|title| !title.is_empty());
            let title = title.unwrap_or(text(teaser, "shortTitle"));
            let picture = picture_of(teaser, Match::Same).filter(|picture| picture.is_upright)?;
            (plain(before_brackets(title)) == wanted).then_some(picture.address)
        });
        if found.is_some() {
            return found;
        }
    }
    // the search does not find every episode by series and title together
    [&format!("{series} {episode}"), episode].iter().find_map(|query| {
        search(net, "vod", query).iter().filter(|teaser| is_long(teaser)).find_map(|teaser| {
            let title = plain(before_brackets(text(teaser, "longTitle")));
            let is_it = title == wanted || title == plain(series) + &wanted;
            let is_of_series = words(text(&teaser["show"], "title")).starts_with(&words(series));
            picture_of(teaser, Match::Same).filter(|_| is_it && is_of_series).map(|picture| picture.address)
        })
    })
}

pub fn arte(net: &Net, title: &str) -> Option<Picture> {
    let address = format!(
        "https://api.arte.tv/api/emac/v4/de/web/pages/SEARCH/?mainZonePage=1&query={}",
        escaped(without_part(title))
    );
    let answer = net.json(&address)?;
    let mut best = None;
    for entry in list(&answer, "zones").iter().flat_map(|zone| list(&zone["content"], "data")) {
        let fits = compare(text(entry, "title"), title);
        let picture = text(&entry["mainImage"], "url");
        if fits > Match::No && picture.contains("__SIZE__") {
            let address = picture.replace("__SIZE__", "300x450");
            better(&mut best, Some(Picture { address, fits, is_upright: true }));
        }
    }
    best
}

/// The posters on the start pages and rubrics of ARD: some thousands, kept for a day, also in a file.
pub struct Posters {
    file: PathBuf,
    read: Option<SystemTime>,
    /// The address, and the titles as `plain` leaves them.
    list: Vec<(String, Vec<String>)>,
}

impl Posters {
    pub fn new(file: PathBuf) -> Self {
        Self { file, read: None, list: Vec::new() }
    }

    pub fn find(&mut self, net: &Net, titles: &[&str]) -> Option<String> {
        self.refresh(net, SystemTime::now());
        let find = |title: &&str| {
            let wanted = plain(title);
            self.list.iter().find(|(_, titles)| titles.contains(&wanted)).map(|(address, _)| address.clone())
        };
        titles.iter().find_map(find)
    }

    fn refresh(&mut self, net: &Net, now: SystemTime) {
        let is_new = |read: SystemTime| now.duration_since(read).is_ok_and(|age| age < POSTERS_AGE);
        if self.read.is_some_and(is_new) {
            return;
        }
        let written = fs::metadata(&self.file).and_then(|meta| meta.modified()).ok().filter(|time| is_new(*time));
        if let Some(written) = written
            && let Ok(text) = fs::read_to_string(&self.file)
        {
            self.list = text.lines().filter_map(line).collect();
            self.read = Some(written);
        }
        if self.read.is_some_and(is_new) && !self.list.is_empty() {
            return;
        }
        // whether or not it works, it is not tried for each recording
        self.read = Some(now);
        let list = load(net);
        if !list.is_empty() {
            self.list = list;
            if let Err(e) = write(&self.file, &self.list) {
                eprintln!("[covers] {}: {e}", self.file.display());
            }
        }
    }
}

fn line(line: &str) -> Option<(String, Vec<String>)> {
    let mut fields = line.split('\t').map(str::to_owned);
    let address = fields.next().filter(|address| !address.is_empty())?;
    Some((address, fields.collect()))
}

fn write(file: &Path, posters: &[(String, Vec<String>)]) -> std::io::Result<()> {
    let line = |(address, titles): &(String, Vec<String>)| format!("{address}\t{}\n", titles.join("\t"));
    let part = file.with_extension("part");
    fs::write(&part, posters.iter().map(line).collect::<String>())?;
    fs::rename(part, file)
}

/// The pages with posters.
fn pages(net: &Net) -> Vec<String> {
    const CHANNELS: [&str; 17] = [
        "ard",
        "daserste",
        "br",
        "hr",
        "mdr",
        "ndr",
        "radiobremen",
        "rbb",
        "sr",
        "swr",
        "wdr",
        "one",
        "tagesschau24",
        "phoenix",
        "kika",
        "alpha",
        "3sat",
    ];
    const KNOWN: [&str; 9] =
        ["filme", "serien", "dokus", "kinderfamilie", "shows_comedy", "kultur", "wissen", "klassik", "sport"];
    let answer = net.json(&format!("{ARD}/pages/ard/compilation/alle-rubriken?embedded=true")).unwrap_or_default();
    let teasers = list(&answer, "widgets").iter().flat_map(|widget| list(widget, "teasers"));
    let mut rubrics: Vec<&str> = Vec::new();
    for teaser in teasers {
        let target = text(&teaser["links"]["target"], "href").split_once("/editorial/").map(|(_, rest)| rest);
        let name = target.map(|rest| rest.split('?').next().unwrap_or(rest));
        let is_name =
            |name: &&str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        rubrics.extend(name.filter(is_name).filter(|name| !rubrics.contains(name)));
    }
    let rubrics = if rubrics.is_empty() { &KNOWN[..] } else { &rubrics };
    let homes = CHANNELS.iter().map(|channel| format!("{channel}/home"));
    homes.chain(rubrics.iter().map(|rubric| format!("ard/editorial/{rubric}"))).collect()
}

fn load(net: &Net) -> Vec<(String, Vec<String>)> {
    let mut posters = Vec::new();
    for page in pages(net) {
        let Some(answer) = net.json(&format!("{ARD}/pages/{page}?embedded=true")) else { continue };
        for teaser in list(&answer, "widgets").iter().flat_map(|widget| list(widget, "teasers")) {
            // the upright picture of a video is cut out of its wide one
            let picture = picture_of(teaser, Match::Same).filter(|picture| picture.is_upright);
            let Some(picture) = picture.filter(|_| text(teaser, "type") != "ondemand") else { continue };
            let mut titles: Vec<String> =
                parts(text(teaser, "longTitle")).chain(parts(text(teaser, "shortTitle"))).collect();
            titles.sort();
            titles.dedup();
            if !titles.is_empty() && !picture.address.contains(['\t', '\n']) {
                posters.push((picture.address, titles));
            }
        }
    }
    posters
}
