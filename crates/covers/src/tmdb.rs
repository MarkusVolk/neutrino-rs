//! The posters of The Movie Database.

use crate::title::plain;
use crate::{Net, escaped};
use serde_json::Value;

const API: &str = "https://api.themoviedb.org/3/search";
const PICTURES: &str = "https://image.tmdb.org/t/p";
// numbers of their genres
const DOCUMENTARY: i64 = 99;
const NEWS: i64 = 10763;

/// What the owner of the box has given us to ask with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub key: String,
    /// The language of the titles, two letters.
    pub language: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub address: String,
    pub is_series: bool,
    /// The title it was found by.
    pub name: String,
    pub is_documentary: bool,
    pub is_news: bool,
    /// When the film came out.
    pub year: Option<u32>,
}

impl Access {
    fn ask(&self, net: &Net, what: &str, title: &str, year: Option<u32>) -> Vec<Value> {
        let year = year.map(|year| format!("&year={year}")).unwrap_or_default();
        let (key, language, title) = (escaped(&self.key), escaped(&self.language), escaped(title));
        let address = format!("{API}/{what}?api_key={key}&language={language}&query={title}{year}");
        let answer = net.json(&address);
        answer.and_then(|answer| answer["results"].as_array().cloned()).unwrap_or_default()
    }

    /// Only a result with this very title counts.
    fn search(&self, net: &Net, what: &str, title: &str, year: Option<u32>, german: bool) -> Option<Found> {
        let wanted = plain(title);
        let results = self.ask(net, what, title, year);
        results.iter().take(10).find_map(|result| {
            let text = |key: &str| result[key].as_str().filter(|text| !text.is_empty());
            let kind = text("media_type").unwrap_or(if what == "tv" { "tv" } else { "movie" });
            if !matches!(kind, "movie" | "tv") || german && text("original_language") != Some("de") {
                return None;
            }
            let mut names = ["title", "name", "original_title", "original_name"].into_iter().filter_map(text);
            names.find(|name| plain(name) == wanted)?;
            // the wide one is the same for all episodes, too
            let poster = text("poster_path").map(|path| format!("{PICTURES}/w342{path}"));
            let genres: Vec<i64> = result["genre_ids"].as_array()?.iter().filter_map(Value::as_i64).collect();
            Some(Found {
                address: poster.or_else(|| text("backdrop_path").map(|path| format!("{PICTURES}/w780{path}")))?,
                is_series: kind == "tv",
                name: title.to_owned(),
                is_documentary: genres.contains(&DOCUMENTARY),
                is_news: genres.contains(&NEWS),
                year: text("release_date").and_then(|date| date.get(..4)?.parse().ok()),
            })
        })
    }

    pub fn find(&self, net: &Net, title: &str, year: Option<u32>) -> Option<Found> {
        let title = match title.rsplit_once('(') {
            Some((before, brackets)) if !before.is_empty() && brackets.contains(')') => before,
            _ => title,
        };
        let title = title.trim_end();
        if plain(title).is_empty() {
            return None;
        }
        let film = year.and_then(|year| self.search(net, "movie", title, Some(year), false));
        if let Some(found) = film.or_else(|| self.search(net, "multi", title, None, false)) {
            return Some(found);
        }
        // a series before or after the title of its episode
        let halves = match title.split_once(": ") {
            Some((series, _)) => Some([series, ""]),
            None => [" - ", " – "].iter().find_map(|dash| title.split_once(dash)).map(|(a, b)| [a, b]),
        };
        if let Some(halves) = halves.filter(|[first, _]| first.len() >= 3) {
            let mut halves = halves.into_iter().filter(|half| half.len() >= 3);
            return halves.find_map(|half| self.search(net, "tv", half, None, false));
        }
        self.beginning(net, title)
    }

    /// A film of a series, under its name: the longest beginning of the title that names one.
    fn beginning(&self, net: &Net, title: &str) -> Option<Found> {
        const SMALL: [&str; 10] = ["einer", "eine", "ein", "the", "der", "die", "das", "den", "dem", "des"];
        let words: Vec<&str> = title.split_whitespace().collect();
        (1..words.len().min(7)).rev().find_map(|count| {
            let series = words[..count].join(" ");
            let first = plain(&series);
            // one word alone names a series too easily: only a German one
            if count == 1 && (first.chars().count() < 4 || SMALL.contains(&first.as_str())) {
                return None;
            }
            self.search(net, "tv", &series, None, count == 1)
        })
    }
}
