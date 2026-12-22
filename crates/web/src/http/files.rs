use super::SERVER;
use super::message::{Body, Headers, Response};
use super::params::Url;
use crate::date::{Date, parse_http};
use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::{Read, Seek};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// Files up to this size get a tag made from their content; recordings are not read for that.
const TAG_LIMIT: u64 = 1 << 20;
const TAGS: usize = 256;
/// The pages load nothing from elsewhere and are not shown inside of others.
const OWN_PAGES: &str = "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; \
                         frame-ancestors 'none'; base-uri 'none'; form-action 'self'";
const HOSTED: &str = "/hosted";

/// The files of the web interface and those the user puts beside them.
#[derive(Debug, Default)]
pub struct Files {
    /// The web interface itself.
    pub own: PathBuf,
    /// Looked into before it.
    pub replacing: PathBuf,
    /// What is below `/hosted/`.
    pub hosted: PathBuf,
    /// The type of each extension; no other files are sent.
    pub types: HashMap<String, String>,
    pub tags: Tags,
}

#[derive(Debug, Default)]
pub struct Tags(Mutex<HashMap<Version, String>>);

/// What tells one content of a file from another without reading it.
#[derive(Debug, PartialEq, Eq, Hash)]
struct Version {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
}

/// The part of a file somebody asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Range {
    Whole,
    /// First byte and length.
    Part(u64, u64),
    /// Nothing of the file lies in it.
    Outside,
}

impl Range {
    /// One that cannot be read is ignored, of several the first is served.
    pub fn parse(header: &str, size: u64) -> Self {
        let Some(range) = header.strip_prefix("bytes=") else { return Self::Whole };
        let (first, last) = match range.split_once('-') {
            Some((first, last)) => (first.trim(), number(last)),
            None => return Self::Whole,
        };
        let part = |first: u64, last: u64| {
            let last = last.min(size.saturating_sub(1));
            if first >= size { Self::Outside } else { Self::Part(first, last - first + 1) }
        };
        match (first, first.parse(), last) {
            ("", _, Some(0)) => Self::Outside,
            ("", _, Some(len)) => part(size.saturating_sub(len), u64::MAX),
            (_, Ok(first), None) => part(first, u64::MAX),
            (_, Ok(first), Some(last)) if first <= last => part(first, last),
            _ => Self::Whole,
        }
    }
}

/// The number a text begins with.
fn number(text: &str) -> Option<u64> {
    let text = text.trim_start();
    text[..text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len())].parse().ok()
}

impl Files {
    /// Reads a list of `extension:type`, with commas between.
    pub fn parse_types(list: &str) -> HashMap<String, String> {
        let pairs = list.split(',').filter_map(|item| item.split_once(':'));
        pairs.map(|(extension, kind)| (extension.trim().into(), kind.trim().into())).collect()
    }

    /// None if there is no such file or if it is not for sending.
    pub fn answer(&self, url: &Url, headers: &Headers) -> Option<Response> {
        let kind = self.types.get(url.extension()).filter(|kind| !kind.is_empty())?;
        let (path, is_own, is_packed) = self.find(url)?;
        // a pipe must not hold up the thread
        let mut file =
            File::options().read(true).custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32).open(path).ok()?;
        let about = file.metadata().ok().filter(Metadata::is_file)?;
        let tag = (about.len() <= TAG_LIMIT).then(|| self.tags.of(&mut file, &about)).flatten();
        // files of an image all carry one time; when they came onto the box is the later one
        let modified = about.mtime().max(about.ctime());
        let page = |status| {
            let mut page = plain(status, kind);
            if is_own {
                page = page.with("Content-Security-Policy", OWN_PAGES).with("X-Frame-Options", "DENY");
            }
            if is_packed {
                page = page.with("Content-Encoding", "gzip");
            }
            match &tag {
                Some(tag) => page.with("ETag", tag),
                None => page.with("Last-Modified", Date::new(modified).http()),
            }
        };
        let known = match &tag {
            // the date says nothing then, see above
            Some(tag) => matches(headers.get("If-None-Match"), tag),
            // any other date is that of another file, also a later one
            None => parse_http(headers.get("If-Modified-Since")) == Some(modified),
        };
        if known {
            return Some(page(304));
        }
        let size = about.len();
        Some(match Range::parse(headers.get("Range"), size) {
            Range::Outside => plain(416, "text/html").with("Content-Range", format!("bytes */{size}")),
            Range::Whole => {
                let mut whole = page(200).with("Accept-Ranges", "bytes");
                whole.body = Body::File { file, start: 0, len: size };
                whole
            }
            Range::Part(start, len) => {
                let range = format!("bytes {start}-{}/{size}", start + len - 1);
                let mut part = page(206).with("Accept-Ranges", "bytes").with("Content-Range", range);
                part.body = Body::File { file, start, len };
                part
            }
        })
    }

    /// The path, whether it belongs to the web interface, and whether it is the packed form of what was asked for.
    fn find(&self, url: &Url) -> Option<(PathBuf, bool, bool)> {
        let mut path = url.path.clone();
        if path.is_empty() || path.ends_with('/') {
            path.push_str(&url.file);
        }
        if path.contains(['\\', '\0']) || path.split('/').any(|part| part == "..") {
            return None;
        }
        let path = if path.starts_with('/') { path } else { format!("/{path}") };
        let (roots, path) = match path.strip_prefix(HOSTED) {
            Some(rest) if rest.starts_with('/') => (vec![&self.hosted], rest),
            _ => (vec![&self.replacing, &self.own], path.as_str()),
        };
        for root in roots.into_iter().filter(|root| !root.as_os_str().is_empty()) {
            for packed in [false, true] {
                let end = if packed { ".gz" } else { "" };
                let file = root.join(format!("{}{end}", path.trim_start_matches('/')));
                if readable(&file) {
                    return Some((file, root == &self.own, packed));
                }
            }
        }
        None
    }
}

fn readable(path: &Path) -> bool {
    rustix::fs::access(path, rustix::fs::Access::READ_OK).is_ok()
}

/// An answer with the headers that all have outside of `/api`.
pub(crate) fn plain(status: u16, kind: &str) -> Response {
    Response::new(status)
        .with("Content-Type", kind)
        .with("Cache-Control", "no-cache")
        .with("Server", SERVER)
        .with("X-Content-Type-Options", "nosniff")
        .with("Referrer-Policy", "same-origin")
}

impl Tags {
    fn of(&self, file: &mut File, about: &Metadata) -> Option<String> {
        let modified = (about.mtime(), about.mtime_nsec());
        let key = Version { device: about.dev(), inode: about.ino(), size: about.len(), modified };
        if let Some(tag) = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return Some(tag.clone());
        }
        let mut content = Vec::with_capacity(about.len() as usize);
        file.take(TAG_LIMIT + 1).read_to_end(&mut content).ok()?;
        file.rewind().ok()?;
        if content.len() as u64 != about.len() {
            return None;
        }
        // FNV-1a
        let hash = content
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3));
        let tag = format!("\"{:x}-{hash:016x}\"", about.len());
        let mut tags = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if tags.len() >= TAGS {
            tags.clear();
        }
        tags.insert(key, tag.clone());
        Some(tag)
    }
}

fn matches(header: &str, tag: &str) -> bool {
    let is_same = |item: &str| item.trim().strip_prefix("W/").unwrap_or(item.trim()) == tag;
    header.trim() == "*" || header.split(',').any(is_same)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    fn files(dir: &TestDir) -> Files {
        dir.write("own/index.html", "page");
        dir.write("own/packed.css.gz", "zipped");
        dir.write("own/both.txt", "own");
        dir.write("own/secret.conf", "x");
        dir.write("other/both.txt", "other");
        dir.write("hosted/film.ts", "0123456789");
        dir.write("outside.txt", "x");
        std::fs::create_dir_all(dir.path().join("own/dir.html")).unwrap();
        Files {
            own: dir.path().join("own"),
            replacing: dir.path().join("other"),
            hosted: dir.path().join("hosted"),
            types: Files::parse_types("html:text/html, css:text/css,txt:text/plain,ts:video/MP2T,gz:application/gzip"),
            tags: Tags::default(),
        }
    }

    fn get(files: &Files, uri: &str, headers: &[(&str, &str)]) -> Option<(Response, String)> {
        let mut answer = files.answer(&Url::new(uri), &headers.iter().copied().collect())?;
        let mut text = String::new();
        if let Body::File { file, start, len } = &mut answer.body {
            file.seek(std::io::SeekFrom::Start(*start)).unwrap();
            file.take(*len).read_to_string(&mut text).unwrap();
        }
        Some((answer, text))
    }

    #[test]
    fn what_is_sent() {
        let dir = TestDir::new();
        let files = files(&dir);
        let (page, text) = get(&files, "/", &[]).unwrap();
        assert_eq!((page.status, text.as_str(), page.header("Content-Type")), (200, "page", Some("text/html")));
        assert!(page.header("Content-Security-Policy").is_some() && page.header("X-Frame-Options") == Some("DENY"));
        assert_eq!(page.header("Last-Modified"), None);
        let (packed, text) = get(&files, "/packed.css", &[]).unwrap();
        assert_eq!((text.as_str(), packed.header("Content-Encoding")), ("zipped", Some("gzip")));
        let (other, text) = get(&files, "/both.txt", &[]).unwrap();
        assert_eq!((text.as_str(), other.header("Content-Security-Policy")), ("other", None));
        assert_eq!(get(&files, "/hosted/film.ts", &[]).unwrap().1, "0123456789");
    }

    #[test]
    fn what_is_refused() {
        let dir = TestDir::new();
        let files = files(&dir);
        let refused = [
            "/secret.conf",
            "/none.html",
            "/dir.html",
            "/../outside.txt",
            "/%2e%2e/outside.txt",
            "/x/..%2f../outside.txt",
            "/hosted/../../outside.txt",
            "/..%5coutside.txt",
            "/index.html%00",
            "/index.html%00.txt",
            "/film.ts",
        ];
        for uri in refused {
            assert!(get(&files, uri, &[]).is_none(), "{uri}");
        }
    }

    #[test]
    fn known_ones_are_not_sent_again() {
        let dir = TestDir::new();
        let files = files(&dir);
        let tag = get(&files, "/", &[]).unwrap().0.header("ETag").unwrap().to_owned();
        assert_eq!(tag, "\"4-038b2a0deba58916\"");
        for known in [tag.clone(), format!("\"x\", W/{tag}"), "*".into()] {
            assert_eq!(get(&files, "/", &[("If-None-Match", &known)]).unwrap().0.status, 304);
        }
        // the date does not count for one with a tag
        let date = [("If-Modified-Since", "Sun, 06 Nov 2094 08:49:37 GMT"), ("If-None-Match", "\"x\"")];
        assert_eq!(get(&files, "/", &date).unwrap().0.status, 200);

        dir.write("own/large.txt", vec![b'x'; TAG_LIMIT as usize + 1]);
        let large = get(&files, "/large.txt", &[]).unwrap().0;
        assert_eq!(large.header("ETag"), None);
        let date = large.header("Last-Modified").unwrap();
        assert_eq!(get(&files, "/large.txt", &[("If-Modified-Since", date)]).unwrap().0.status, 304);
        let later = Date::new(parse_http(date).unwrap() + 60).http();
        assert_eq!(get(&files, "/large.txt", &[("If-Modified-Since", &later)]).unwrap().0.status, 200);
    }

    #[test]
    fn ranges() {
        let dir = TestDir::new();
        let files = files(&dir);
        let part = |range| {
            let (answer, text) = get(&files, "/hosted/film.ts", &[("Range", range)]).unwrap();
            (answer.status, text, answer.header("Content-Range").unwrap_or_default().to_owned())
        };
        let own = |status, text: &str, range: &str| (status, text.to_owned(), range.to_owned());
        assert_eq!(part("bytes=2-4"), own(206, "234", "bytes 2-4/10"));
        assert_eq!(part("bytes=7-"), own(206, "789", "bytes 7-9/10"));
        assert_eq!(part("bytes=0-"), own(206, "0123456789", "bytes 0-9/10"));
        assert_eq!(part("bytes=-3"), own(206, "789", "bytes 7-9/10"));
        assert_eq!(part("bytes=-30"), own(206, "0123456789", "bytes 0-9/10"));
        assert_eq!(part("bytes=5-99"), own(206, "56789", "bytes 5-9/10"));
        assert_eq!(part("bytes=1-2,4-5"), own(206, "12", "bytes 1-2/10"));
        for outside in ["bytes=10-", "bytes=-0", "bytes=10-12"] {
            assert_eq!(part(outside), own(416, "", "bytes */10"));
        }
        for unreadable in ["bytes=5-2", "bytes=x", "bytes=x-1", "lines=1-2", "bytes=-"] {
            assert_eq!(part(unreadable).0, 200, "{unreadable}");
        }
        assert_eq!(Range::parse("bytes=0-", 0), Range::Outside);
    }
}
