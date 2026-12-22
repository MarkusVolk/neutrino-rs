//! A picture beside each game: from the collections of the libretro project or from the stores GOG and Steam.

use crate::picture;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const COLLECTIONS: &str = "libretro-thumbnails";
/// The best kind of picture first.
const KINDS: [&str; 2] = ["Named_Boxarts", "Named_Titles"];
/// After this the list of a collection is asked for again.
const LIST_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
/// Nothing else is loaded for a store, whatever its answer says.
const HOSTS: [&str; 3] =
    ["https://images.gog-statics.com/", "https://images.gog.com/", "https://shared.steamstatic.com/"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub title: String,
    /// The picture gets its name.
    pub file: PathBuf,
    /// Collections or stores, tried in turn, with commas between.
    pub sources: String,
}

/// The names of the pictures of one kind, and by what is left of them.
#[derive(Default)]
struct List {
    names: HashSet<String>,
    loose: HashMap<String, Vec<String>>,
}

/// As the collections name their files.
fn file_title(title: &str) -> String {
    title.chars().map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c }).collect()
}

/// The letters and digits of a title, without its version and its article.
fn loose_title(title: &str) -> String {
    let short = title.split(['(', '[']).next().unwrap_or_default().to_ascii_lowercase().replace('\'', "");
    let short = short.strip_prefix("disneys ").unwrap_or(&short);
    short.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| *word != "the").collect()
}

impl List {
    fn new(text: &str) -> Self {
        let mut list = Self::default();
        for name in text.lines().filter_map(|line| line.strip_suffix(".png")).filter(|name| !name.is_empty()) {
            list.names.insert(name.to_owned());
            list.loose.entry(loose_title(name)).or_default().push(name.to_owned());
        }
        // what is left of a name without letters fits everything
        list.loose.remove("");
        list
    }

    /// The name of the picture for a title.
    fn find(&self, title: &str) -> Option<&str> {
        if let Some(exact) = self.names.get(&file_title(title)) {
            return Some(exact);
        }
        // one with two names is in the collection under one of them
        let of_region = |names: &'_ Vec<String>| {
            let regions = ["(World", "(Europe", "(USA"].into_iter();
            regions.filter_map(|region| names.iter().position(|name| name.contains(region))).next().unwrap_or(0)
        };
        let names = title.split(" / ").chain([title]).find_map(|part| self.loose.get(&loose_title(part)))?;
        Some(&names[of_region(names)])
    }
}

fn escaped(text: &str) -> String {
    let byte = |b: u8| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }
    };
    text.bytes().map(byte).collect()
}

fn is_png(data: &[u8]) -> bool {
    data.starts_with(b"\x89PNG")
}

fn is_jpeg(data: &[u8]) -> bool {
    data.starts_with(b"\xff\xd8\xff")
}

/// Loads an address with the program of this name.
fn load(address: &str) -> io::Result<Vec<u8>> {
    let mut command = Command::new("curl");
    command.args(["-sSfLg", "--compressed", "--proto", "=https", "--connect-timeout", "20", "--max-time", "60"]);
    command.args(["--max-filesize", "64M", "-A", "neutrino-rs", "--url", address]);
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output()?;
    if output.status.success() { Ok(output.stdout) } else { Err(ErrorKind::NotFound.into()) }
}

type Load<'l> = &'l dyn Fn(&str) -> io::Result<Vec<u8>>;

/// Fetches one cover after the other.
pub struct Fetcher<'l> {
    /// The directory of the games, where the lists of the collections are kept.
    base: PathBuf,
    lists: HashMap<String, List>,
    load: Load<'l>,
}

impl Fetcher<'_> {
    pub fn new(base: PathBuf) -> Self {
        Self { base, lists: HashMap::new(), load: &load }
    }

    /// The new picture; None if there is none to be found.
    pub fn fetch(&mut self, job: &Job) -> Option<PathBuf> {
        let sources = job.sources.split(',').filter(|source| !source.is_empty());
        sources.into_iter().find_map(|source| match source {
            "GOG" | "Steam" => self.search_store(job, source),
            _ => self.search_collection(job, source),
        })
    }

    fn json(&self, address: &str) -> Option<Value> {
        serde_json::from_slice(&(self.load)(address).ok()?).ok()
    }

    /// The names of what is in a directory of a collection, with the numbers of these trees.
    fn tree(&self, collection: &str, tree: &str) -> Option<Vec<(String, String)>> {
        let address = format!("https://api.github.com/repos/{COLLECTIONS}/{}/git/trees/{tree}", escaped(collection));
        let answer = self.json(&address)?;
        let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_owned();
        Some(answer["tree"].as_array()?.iter().map(|entry| (text(entry, "path"), text(entry, "sha"))).collect())
    }

    fn load_list(&self, collection: &str, kind: &str) -> Option<String> {
        let (_, tree) = self.tree(collection, "master")?.into_iter().find(|(path, _)| path == kind)?;
        if tree.is_empty() || !tree.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(self.tree(collection, &tree)?.into_iter().map(|(path, _)| path + "\n").collect())
    }

    /// An old one is better than none.
    fn read_list(&self, collection: &str, kind: &str) -> List {
        let file = self.base.join(format!(".{}.{kind}", file_title(collection)));
        let age = std::fs::metadata(&file).and_then(|data| data.modified()).ok().and_then(|at| at.elapsed().ok());
        if age.is_none_or(|age| age > LIST_AGE)
            && let Some(text) = self.load_list(collection, kind)
        {
            let new = file.with_extension("tmp");
            let kept = std::fs::write(&new, &text).and_then(|()| std::fs::rename(&new, &file));
            if let Err(e) = kept {
                eprintln!("[covers] {}: {e}", file.display());
            }
            return List::new(&text);
        }
        List::new(&std::fs::read_to_string(file).unwrap_or_default())
    }

    fn search_collection(&mut self, job: &Job, collection: &str) -> Option<PathBuf> {
        KINDS.into_iter().find_map(|kind| {
            let key = format!("{collection}/{kind}");
            if !self.lists.contains_key(&key) {
                let list = self.read_list(collection, kind);
                self.lists.insert(key.clone(), list);
            }
            let name = self.lists[&key].find(&job.title)?.to_owned();
            save(job, &self.picture_of(collection, kind, name)?)
        })
    }

    fn picture_of(&self, collection: &str, kind: &str, mut name: String) -> Option<Vec<u8>> {
        // it may be a link to another one
        for _ in 0..3 {
            let file = escaped(&format!("{name}.png"));
            let folder = format!("{COLLECTIONS}/{}/master/{kind}", escaped(collection));
            let data = (self.load)(&format!("https://raw.githubusercontent.com/{folder}/{file}")).ok()?;
            if is_png(&data) {
                return Some(data);
            }
            let link = std::str::from_utf8(&data).ok().filter(|link| link.len() <= 512)?;
            name = link.trim_end().strip_suffix(".png")?.rsplit('/').next()?.to_owned();
        }
        None
    }

    fn search_store(&self, job: &Job, store: &str) -> Option<PathBuf> {
        let address = self.store_cover(store, &job.title)?;
        if !HOSTS.iter().any(|host| address.starts_with(host)) {
            return None;
        }
        let data = (self.load)(&address).ok()?;
        if is_jpeg(&data) || is_png(&data) { save(job, &data) } else { None }
    }

    /// The entry of the very title among what a search has found: it guesses freely, so the title has to be the one the
    /// store has.
    fn exact(&self, address: &str, list: &str, name: &str, title: &str) -> Option<Value> {
        let mut answer = self.json(address)?;
        let wanted = loose_title(title);
        let same = |entry: &Value| entry[name].as_str().is_some_and(|name| loose_title(name) == wanted);
        let found = answer[list].as_array()?.iter().position(|entry| !wanted.is_empty() && same(entry))?;
        Some(answer[list][found].take())
    }

    fn store_cover(&self, store: &str, title: &str) -> Option<String> {
        let query = escaped(title);
        if store == "Steam" {
            let search = format!("https://store.steampowered.com/api/storesearch/?l=english&cc=DE&term={query}");
            let id = self.exact(&search, "items", "name", title)?["id"].as_u64()?;
            let folder = "https://shared.steamstatic.com/store_item_assets/steam/apps";
            return Some(format!("{folder}/{id}/library_600x900.jpg"));
        }
        // what it sells, else what its players wish it sold
        let search = format!("https://catalog.gog.com/v1/catalog?limit=10&query=like:{query}");
        if let Some(entry) = self.exact(&search, "products", "title", title) {
            return entry["coverVertical"].as_str().map(str::to_owned);
        }
        let search = format!("https://gamesdb.gog.com/wishlist/wishlisted_games?limit=10&title={query}");
        let entry = self.exact(&search, "items", "title", title)?;
        let address = entry["vertical_cover"]["url_format"].as_str()?;
        Some(address.replace("{formatter}", "_glx_vertical_cover").replace("{ext}", "jpg"))
    }
}

/// As a small JPEG beside the game, if there is no picture by now.
fn save(job: &Job, data: &[u8]) -> Option<PathBuf> {
    let (got, small) = (job.file.with_extension("cover.tmp"), job.file.with_extension("cover.jpeg"));
    let saved = write(job, data, &got, &small).inspect_err(|e| eprintln!("[covers] {}: {e}", job.title)).ok();
    for file in [got, small] {
        let _ = std::fs::remove_file(file);
    }
    saved
}

fn write(job: &Job, data: &[u8], got: &Path, small: &Path) -> io::Result<PathBuf> {
    // the programs have a directory only for their covers
    if let Some(dir) = job.file.parent().filter(|dir| !dir.exists()) {
        std::fs::create_dir(dir)?;
    }
    std::fs::write(got, data)?;
    let mut command = Command::new("nice");
    command.args(["-n", "19", "ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-i"]).arg(got);
    command.args(["-vf", "scale=300:450:force_original_aspect_ratio=decrease", "-frames:v", "1", "-f", "mjpeg"]);
    let status = command.arg(small).stdin(Stdio::null()).status()?;
    if !status.success() || std::fs::metadata(small)?.len() == 0 {
        return Err(ErrorKind::InvalidData.into());
    }
    if picture(&job.file).is_some() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let to = job.file.with_extension("jpg");
    std::fs::rename(small, &to)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Dir;
    use std::cell::RefCell;

    #[test]
    fn titles_with_little_in_common() {
        assert_eq!(loose_title("Disney's Aladdin (Europe) [!]"), "aladdin");
        assert_eq!(loose_title("The Legend of Zelda: Link's Awakening"), "legendofzeldalinksawakening");
        assert_eq!(loose_title("Theme Hospital, The"), "themehospital");
        assert_eq!(file_title("Tom & Jerry: A/B?"), "Tom _ Jerry_ A_B_");
        assert_eq!(escaped("A b/ü"), "A%20b%2F%C3%BC");
    }

    #[test]
    fn finds_a_title_in_a_list() {
        let list = List::new(
            "Bust-A-Move (Japan).png\nBust-A-Move (USA).png\nBust-A-Move (Europe).png\nTom _ Jerry.png\n\
             R-Type.png\n(1).png\nread.md\n.png\n",
        );
        assert_eq!(list.find("Tom & Jerry"), Some("Tom _ Jerry"));
        assert_eq!(list.find("Puzzle Bobble / Bust A Move (Neo Geo)"), Some("Bust-A-Move (Europe)"));
        assert_eq!(list.find("R-TYPE (World)"), Some("R-Type"));
        assert_eq!(list.find("Puzzle Bobble"), None);
        assert_eq!(list.find("魂斗羅"), None);
    }

    const TREE: &str = r#"{"tree":[{"path":"Named_Boxarts","sha":"ab12"},{"path":"Named_Titles","sha":"../x"}]}"#;

    #[test]
    fn follows_links_in_a_collection_and_keeps_its_list() {
        let dir = Dir::new("collection", &[]);
        let asked = RefCell::new(Vec::new());
        let load = |address: &str| {
            asked.borrow_mut().push(address.to_owned());
            Ok(match address.rsplit('/').next().unwrap() {
                "master" => TREE.into(),
                "ab12" => r#"{"tree":[{"path":"Game (USA).png"}]}"#.into(),
                "Game%20%28USA%29.png" => b"../Named_Boxarts/Other.png".to_vec(),
                "Other.png" => b"\x89PNG...".to_vec(),
                _ => return Err(ErrorKind::NotFound.into()),
            })
        };
        let mut fetcher = Fetcher { base: dir.0.clone(), lists: HashMap::new(), load: &load };
        let name = fetcher.read_list("Some_System", KINDS[0]).find("Game").unwrap().to_owned();
        assert_eq!(fetcher.picture_of("Some_System", KINDS[0], name).unwrap(), b"\x89PNG...");
        assert_eq!(asked.borrow().len(), 4);
        // the list is there now, and the number of the other kind is none
        assert!(fetcher.read_list("Some_System", KINDS[0]).find("Game").is_some());
        assert_eq!(asked.borrow().len(), 4);
        let job = Job { title: "Unknown".into(), file: dir.0.join("a.zip"), sources: "Some_System".into() };
        assert_eq!(fetcher.fetch(&job), None);
        assert_eq!(asked.borrow().last().unwrap().rsplit('/').next(), Some("master"));
    }

    #[test]
    fn only_the_very_title_from_a_store() {
        let load = |address: &str| {
            Ok(if address.contains("steampowered") {
                r#"{"items":[{"name":"Doom 3","id":1},{"name":"DOOM","id":2}]}"#.into()
            } else if address.contains("catalog") {
                r#"{"products":[{"title":"The Dig™","coverVertical":"https://elsewhere/a.jpg"}]}"#.into()
            } else {
                r#"{"items":[{"title":"Doom","vertical_cover":{"url_format":"https://images.gog.com/a{formatter}.{ext}"}}]}"#
                    .into()
            })
        };
        let fetcher = Fetcher { base: PathBuf::new(), lists: HashMap::new(), load: &load };
        let folder = "https://shared.steamstatic.com/store_item_assets/steam/apps";
        assert_eq!(fetcher.store_cover("Steam", "Doom"), Some(format!("{folder}/2/library_600x900.jpg")));
        assert_eq!(fetcher.store_cover("Steam", "Doom 2"), None);
        assert_eq!(
            fetcher.store_cover("GOG", "Doom").as_deref(),
            Some("https://images.gog.com/a_glx_vertical_cover.jpg")
        );
        let job = Job { title: "Dig".into(), file: "/none/a.zip".into(), sources: String::new() };
        assert!(fetcher.store_cover("GOG", "Dig").is_some());
        assert_eq!(fetcher.search_store(&job, "GOG"), None);
    }
}
