//! The rules that tell episodes from films and one episode from another. DVB has no mark for either.

/// Longer than this no episode runs, in minutes.
const EPISODE: u32 = 70;

/// The group of a genre, 0 if it is unknown.
pub fn genre_group(genre: u8) -> u8 {
    if (0x10..0xb0).contains(&genre) { genre >> 4 } else { 0 }
}

/// Education and science, or the documentary among the news.
pub fn is_documentary(genre: u8) -> bool {
    genre_group(genre) == 9 || genre == 0x23
}

/// The series a programme belongs to: the one it was given, or its title if the guide numbers it. Nothing else says so.
pub fn series_of<'a>(series: &'a str, is_episode: bool, title: &'a str) -> &'a str {
    if series.is_empty() && is_episode { without_part(title) } else { series }
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The title without the number of its part in brackets at the end.
pub fn without_part(title: &str) -> &str {
    let Some((name, part)) = title.rsplit_once(" (") else { return title };
    let Some(part) = part.strip_suffix(')') else { return title };
    let is_number =
        part.contains(|c: char| c.is_ascii_digit()) && part.chars().all(|c| c.is_ascii_digit() || "SE/ ".contains(c));
    if is_number && !name.is_empty() { name } else { title }
}

/// The parts of a second title, which bars keep apart.
fn info_parts(info: &str) -> impl Iterator<Item = &str> {
    info.split(['║', '|']).map(|part| part.trim_matches(' ')).filter(|part| !part.is_empty())
}

/// The number in brackets that is all of a part.
fn in_brackets(part: &str) -> Option<&str> {
    part.strip_prefix('(')?.strip_suffix(')').filter(|number| is_digits(number))
}

/// Season and episode at the begin of a text in lower case: the rest behind both numbers.
fn after_numbers(text: &str) -> Option<&str> {
    let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = text.strip_prefix('s')?;
    let season = digits(rest);
    let rest = rest[season..].trim_start_matches(' ').strip_prefix('e').filter(|_| season > 0)?;
    Some(&rest[digits(rest)..]).filter(|after| after.len() < rest.len())
}

/// The guide numbers the programme: by season and episode, by a number in brackets as a part of the second title, or
/// by the number of a part in the title. A film in parts runs longer.
pub fn is_numbered(title: &str, info1: &str, info2: &str, minutes: u32) -> bool {
    if minutes <= EPISODE && without_part(title) != title {
        return true;
    }
    for text in [info1, info2] {
        let text = text.to_ascii_lowercase();
        let begins_word = |at: usize| !text[..at].ends_with(|c: char| c.is_ascii_alphanumeric());
        for word in ["staffel", "folge", "episode", "season"] {
            for (at, _) in text.match_indices(word).filter(|(at, _)| begins_word(*at)) {
                let rest = &text[at + word.len()..];
                if rest.starts_with(' ') && rest.trim_start_matches(' ').starts_with(|c: char| c.is_ascii_digit()) {
                    return true;
                }
            }
        }
        if text.match_indices('s').any(|(at, _)| begins_word(at) && after_numbers(&text[at..]).is_some()) {
            return true;
        }
    }
    info_parts(info1).any(|part| in_brackets(part).is_some())
}

/// Letters and digits in lower case, for comparing names. Dashes, quotes and bars beyond ASCII go, too.
fn plain(text: &str) -> String {
    let is_sign = |c| matches!(c, '\u{a0}'..='\u{bf}' | '\u{2000}'..='\u{207f}' | '\u{2500}'..='\u{257f}');
    let keep = |c: &char| if c.is_ascii() { c.is_ascii_alphanumeric() } else { !is_sign(*c) };
    text.chars().filter(keep).map(|c| c.to_ascii_lowercase()).collect()
}

/// A year, an age, a country or a line that ends with a year: no name of an episode.
fn is_aside(part: &str) -> bool {
    let is_year = |text: &str| text.len() == 4 && is_digits(text);
    is_year(part)
        || part.rsplit_once(' ').is_some_and(|(before, year)| !before.is_empty() && is_year(year))
        || part.strip_suffix('+').is_some_and(is_digits)
        || part.len() <= 3 && part.bytes().all(|b| b.is_ascii_uppercase())
}

/// What tells one episode from another: the title behind the series, and from the second title the number and the
/// first part that is no aside and does not name the series again. Without a number there the one of the title counts.
pub fn episode_name(title: &str, series: &str, info: &str) -> String {
    let base = without_part(title);
    let mut name = "";
    if !series.is_empty()
        && let Some(rest) = base.strip_prefix(series)
    {
        let rest = rest.trim_start_matches(' ');
        let rest = [":", "-", "–"].iter().find_map(|sign| rest.strip_prefix(sign)).unwrap_or(rest);
        name = rest.trim_start_matches(' ');
    }
    let mut number = "";
    let (title_plain, series_plain) = (plain(title), plain(series));
    for part in info_parts(info) {
        if let Some(of_part) = in_brackets(part) {
            number = if number.is_empty() { of_part } else { number };
        } else if after_numbers(&part.to_ascii_lowercase()) == Some("") {
            number = if number.is_empty() { part } else { number };
        } else if name.is_empty() && !is_aside(part) {
            let part_plain = plain(part);
            let names_series = !series_plain.is_empty() && part_plain.contains(&series_plain);
            if !part_plain.contains(&title_plain) && !names_series {
                name = part;
            }
        }
    }
    if number.is_empty() && base != title {
        number = title[base.len()..].trim_start_matches(" (").trim_end_matches(')');
    }
    let number = if is_digits(number) { format!("#{number}") } else { number.to_owned() };
    match (number.as_str(), name) {
        ("", name) => name.into(),
        (number, "") => number.into(),
        (number, name) => format!("{number} · {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_and_numbers() {
        for (title, without) in [("Title (3)", "Title"), ("Title (S1/E2)", "Title"), ("Title (3/4)", "Title")] {
            assert_eq!(without_part(title), without);
        }
        for title in ["Title", "Title (a)", "Title ()", " (3)", "Title (3) x", "Title(3)", "Title ( / )"] {
            assert_eq!(without_part(title), title);
        }
        for (title, info1, info2, minutes) in [
            ("Title (3)", "", "", 70),
            ("Title", "Staffel 2", "", 90),
            ("Title", "", "x, folge  12", 90),
            ("Title", "Name S01 E05", "", 0),
            ("Title", "s1e5", "", 0),
            ("Title", "Name ║ (7) ║ 2020", "", 0),
        ] {
            assert!(is_numbered(title, info1, info2, minutes), "{title} {info1} {info2}");
        }
        for (title, info1, info2, minutes) in [
            ("Title (3)", "", "", 71),
            ("Title", "Vorfolge 2", "Folge", 0),
            ("Title", "Folge2", "", 0),
            ("Title", "as1e5 s1", "s 1 e 5", 0),
            ("Title", "in (7) parts", "(7)", 0),
        ] {
            assert!(!is_numbered(title, info1, info2, minutes), "{title} {info1} {info2}");
        }
    }

    #[test]
    fn names_of_episodes() {
        for (title, series, info, name) in [
            ("Series: The Name", "Series", "", "The Name"),
            ("Series – Name (3)", "Series", "", "#3 · Name"),
            ("Series", "Series", "The Name | S01 E05 | 2020", "S01 E05 · The Name"),
            ("Series", "", "(12) | Series, more | Other", "#12 · Other"),
            ("Series", "Series", "DEU | 12+ | Film, 2019 | 2020", ""),
            ("Title (S1/E2)", "", "", "S1/E2"),
            ("Series", "Series", "S01 E05 more", "S01 E05 more"),
        ] {
            assert_eq!(episode_name(title, series, info), name, "{title} {info}");
        }
    }

    #[test]
    fn genres() {
        assert_eq!([0x0f, 0x10, 0x9f, 0xaf, 0xb0].map(genre_group), [0, 1, 9, 10, 0]);
        assert_eq!([0x90, 0x23, 0x20, 0x33].map(is_documentary), [true, true, false, false]);
    }
}
