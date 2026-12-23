//! Titles as the guide, the media libraries and TMDB write them.

use nn_record::episodes::without_part;

/// In lower case, without what stands between the words.
pub fn words(text: &str) -> String {
    let lower = text.to_lowercase();
    lower.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The same without the blanks.
pub fn plain(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn without_article(words: &str) -> &str {
    match words.split_once(' ') {
        Some(("der" | "die" | "das", rest)) => rest,
        _ => words,
    }
}

/// Without what follows in brackets.
pub fn before_brackets(title: &str) -> &str {
    title.split(" (").next().unwrap_or(title)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Match {
    #[default]
    No,
    /// One begins with the other, or ends with it after a dash.
    Part,
    Same,
}

/// Whether a library means the programme of this title by this name.
pub fn compare(name: &str, title: &str) -> Match {
    let (n, t) = (words(without_part(name)), words(without_part(title)));
    if n.is_empty() || t.is_empty() {
        return Match::No;
    }
    if without_article(&n) == without_article(&t) {
        return Match::Same;
    }
    let goes_on = |long: &'_ str, short: &str| -> Option<String> {
        long.strip_prefix(short)?.strip_prefix(' ').map(str::to_owned)
    };
    if let Some(rest) = goes_on(&n, &t) {
        // another part of it
        return if rest.bytes().all(|b| b.is_ascii_digit()) { Match::No } else { Match::Part };
    }
    if n.len() >= 4 && (goes_on(&t, &n).is_some() || goes_on(without_article(&t), &n).is_some()) {
        return Match::Part;
    }
    let last = [" – ", " - "].iter().find_map(|dash| name.rsplit_once(dash));
    match last {
        Some((_, last)) if t.len() >= 10 && words(without_part(last)) == t => Match::Part,
        _ => Match::No,
    }
}

/// The titles a teaser may have, as `plain` leaves them.
pub fn parts(teaser: &str) -> impl Iterator<Item = String> {
    teaser
        .split(" | ")
        .flat_map(|part| part.split(" · "))
        .map(|part| plain(before_brackets(part)))
        .filter(|p| !p.is_empty())
}

/// A series and one of its episodes, if a title names both; `series` is what is known of it.
pub fn episode<'t>(title: &'t str, series: Option<&'t str>) -> Option<(&'t str, &'t str)> {
    let ends = |c: char| c == ' ' || c == ':' || c == '-' || c == '–';
    if let Some(series) = series {
        let rest =
            title.strip_prefix(series).or_else(|| title.strip_suffix(series)).map(|rest| rest.trim_matches(ends));
        if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
            return Some((series, rest));
        }
    }
    title.split_once(": ").filter(|(series, _)| series.len() >= 3)
}

/// The year at the end of the first line.
pub fn year(text: &str) -> Option<u32> {
    let line = text.lines().next()?.trim();
    let (_, last) = line.rsplit_once(' ').filter(|_| line.len() <= 100)?;
    last.parse().ok().filter(|year| last.len() == 4 && (1901..2100).contains(year))
}
