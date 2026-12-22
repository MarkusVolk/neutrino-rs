//! The table with the titles: `| id | status | title | parent | year | maker | hardware | remarks |`.

use crate::Game;
use std::collections::{BTreeMap, HashSet};

/// Gives the games, which go by their ids, what the table says of them. Those it hides are taken out, and those it does
/// not know unless they are to stay. A table without lines says nothing.
pub fn name(table: &str, unlisted_stay: bool, games: &mut BTreeMap<String, Game>) {
    let mut listed = false;
    let (mut shown, mut hidden) = (HashSet::new(), HashSet::new());
    for line in table.lines().filter_map(|line| line.strip_prefix('|')) {
        listed = true;
        let mut columns = line.split('|').map(str::trim);
        let Some(game) = columns.next().and_then(|id| games.get_mut(id)) else { continue };
        let columns: Vec<_> = columns.collect();
        let [status, title, _, year, maker, hardware, remarks, ..] = columns[..] else { continue };
        if status.contains("NW") || remarks == "BIOS only" || remarks.starts_with("System -") {
            hidden.insert(game.id.clone());
        } else if shown.insert(game.id.clone()) {
            game.title = title.into();
            game.year = year.into();
            game.maker = maker.into();
            game.hardware = hardware.into();
        }
    }
    if listed {
        games.retain(|id, _| shown.contains(id) || (unlisted_stay && !hidden.contains(id)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(table: &str, unlisted_stay: bool) -> Vec<String> {
        let game = |id: &str| (id.to_owned(), Game { id: id.into(), title: id.into(), ..Game::default() });
        let mut games = ["a", "b", "c", "d"].map(game).into();
        name(table, unlisted_stay, &mut games);
        games.into_values().map(|game| game.title).collect()
    }

    #[test]
    fn titles_and_what_is_hidden() {
        let table = "text\n+---+\n|name|status|full name|parent|year|company|hardware|remarks|\n\
                     | a | D NW | Not yet | | 1 | m | h | |\n| a | | First | | 1 | m | h / i | |\n\
                     |a||Second||2|m|h||\n|b|NW|Broken||1|m|h||\n|c||Short|\n";
        assert_eq!(named(table, false), ["First"]);
        // a line that is too short says nothing
        assert_eq!(named(table, true), ["First", "c", "d"]);
        assert_eq!(named("no table\n", false), ["a", "b", "c", "d"]);
    }
}
