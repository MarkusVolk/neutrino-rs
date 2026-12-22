use crate::text::{decode, trim};
use std::collections::BTreeMap;

/// The parameters of a request, sorted by name. Each is found under its position as well, so that a lone word is `1`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Params(BTreeMap<String, String>);

impl Params {
    /// Adds those of a query. One that comes again is added to the first with a comma.
    pub fn parse(&mut self, query: &str) {
        for part in query.split('&') {
            let name = match part.split_once('=') {
                Some((name, value)) => {
                    let (name, value) = (decode(name), decode(value));
                    let known = self.0.entry(name.clone()).or_default();
                    if !known.is_empty() {
                        known.push(',');
                    }
                    known.push_str(trim(&value));
                    name
                }
                None => trim(&decode(part)).into(),
            };
            let position = (self.0.len() + 1).to_string();
            self.0.insert(position, name);
        }
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.0.insert(name.into(), value.into());
    }

    /// Empty without one.
    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).map_or("", String::as_str)
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }
}

/// The parts of an address, decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub path: String,
    /// As it was sent.
    pub query: String,
    /// The last part of the path, `index.html` for a directory.
    pub file: String,
}

impl Url {
    pub fn new(uri: &str) -> Self {
        let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
        let path = decode(path).trim_matches(['\r', '\n']).to_owned();
        let file = path.rsplit('/').next().unwrap_or_default();
        let file = if file.is_empty() || path.len() == 1 { "index.html" } else { file }.to_owned();
        Self { path, query: query.into(), file }
    }

    pub fn params(&self) -> Params {
        let mut params = Params::default();
        if !self.query.is_empty() {
            params.parse(&self.query);
        }
        params
    }

    /// What stands behind the last dot, empty without one.
    pub fn extension(&self) -> &str {
        self.file.rsplit_once('.').map_or("", |(_, extension)| extension)
    }
}

/// The fields of a multipart form; files in it are left out.
pub fn form_fields(content_type: &str, body: &[u8], params: &mut Params) {
    let Some(boundary) = attribute(content_type, "boundary") else { return };
    let mark = format!("--{boundary}");
    let body = String::from_utf8_lossy(body);
    for part in body.split(mark.as_str()).skip(1) {
        // the last mark has two more dashes
        let Some(part) = part.strip_prefix("\r\n") else { return };
        let Some((head, value)) = part.split_once("\r\n\r\n") else { continue };
        let mut lines = head.split("\r\n").filter_map(|line| line.split_once(':'));
        let Some((_, about)) = lines.find(|(name, _)| name.eq_ignore_ascii_case("content-disposition")) else {
            continue;
        };
        if let Some(name) = attribute(about, "name").filter(|_| attribute(about, "filename").is_none()) {
            params.set(&name, trim(&decode(value.strip_suffix("\r\n").unwrap_or(value))));
        }
    }
}

/// `name=value` or `name="value"` behind a semicolon.
fn attribute(text: &str, wanted: &str) -> Option<String> {
    let mut parts = text.split(';').skip(1).filter_map(|part| part.split_once('='));
    let (_, value) = parts.find(|(name, _)| trim(name).eq_ignore_ascii_case(wanted))?;
    Some(trim(value).trim_matches('"').to_owned()).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(query: &str) -> Vec<(String, String)> {
        let mut params = Params::default();
        params.parse(query);
        params.iter().map(|(a, b)| (a.into(), b.into())).collect()
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|&(a, b)| (a.into(), b.into())).collect()
    }

    #[test]
    fn query() {
        assert_eq!(params("KEY_OK"), pairs(&[("1", "KEY_OK")]));
        // the position counts what is stored so far
        assert_eq!(params("a=1&b"), pairs(&[("2", "a"), ("3", "b"), ("a", "1")]));
        assert_eq!(params("a=x+y&a=%7a"), pairs(&[("2", "a"), ("3", "a"), ("a", "x y,z")]));
        assert_eq!(params("a=&a=1"), pairs(&[("2", "a"), ("3", "a"), ("a", "1")]));
        assert_eq!(params("a=b=c"), pairs(&[("2", "a"), ("a", "b=c")]));
    }

    #[test]
    fn urls() {
        let parts = |uri| {
            let url = Url::new(uri);
            (url.path.clone(), url.query.clone(), url.file.clone(), url.extension().to_owned())
        };
        let own = |a: &str, b: &str, c: &str, d: &str| (a.into(), b.into(), c.into(), d.into());
        assert_eq!(parts("/"), own("/", "", "index.html", "html"));
        assert_eq!(parts("/a%20b/c.tar.gz?x=%20"), own("/a b/c.tar.gz", "x=%20", "c.tar.gz", "gz"));
        assert_eq!(parts("/dir/"), own("/dir/", "", "index.html", "html"));
        assert_eq!(parts("/a.b/name"), own("/a.b/name", "", "name", ""));
        assert_eq!(parts(""), own("", "", "index.html", "html"));
        // a mark that is sent encoded belongs to the path
        assert_eq!(parts("/a%3Fb"), own("/a?b", "", "a?b", ""));
        assert!(Url::new("/x?").params().is_empty());
    }

    #[test]
    fn forms() {
        let body = "--B\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nx+y\r\n\
                    --B\r\nContent-Disposition: form-data; name=\"f\"; filename=\"n\"\r\n\r\ndata\r\n--B--\r\n";
        let mut params = Params::default();
        form_fields("multipart/form-data; boundary=B", body.as_bytes(), &mut params);
        assert_eq!((params.get("a"), params.len()), ("x y", 1));
        for (kind, body) in [("multipart/form-data", body), ("m; boundary=B", "--B"), ("m; boundary=C", body)] {
            let mut params = Params::default();
            form_fields(kind, body.as_bytes(), &mut params);
            assert!(params.is_empty());
        }
    }
}
