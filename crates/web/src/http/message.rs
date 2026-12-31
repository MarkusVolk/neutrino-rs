use crate::text::trim;
use std::collections::BTreeMap;
use std::fs::File;
use std::net::IpAddr;

/// The headers of a request. Names are kept as `Content-Type`, whatever case they came in; the last of a name counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers(BTreeMap<String, String>);

impl Headers {
    pub fn set(&mut self, name: &str, value: &str) {
        self.0.insert(canonical(name), trim(value).into());
    }

    /// Empty without one. The name is given in its canonical case.
    pub fn get(&self, name: &str) -> &str {
        self.0.get(name).map_or("", String::as_str)
    }

    /// The value under a name in any case.
    pub(super) fn known(&self, name: &str) -> Option<&str> {
        self.0.get(&canonical(name)).map(String::as_str)
    }
}

impl<'a> FromIterator<(&'a str, &'a str)> for Headers {
    fn from_iter<T: IntoIterator<Item = (&'a str, &'a str)>>(iter: T) -> Self {
        let mut headers = Self::default();
        iter.into_iter().for_each(|(name, value)| headers.set(name, value));
        headers
    }
}

fn canonical(name: &str) -> String {
    let mut start = true;
    let case = |c: char| {
        let c = if start { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
        start = c == '-';
        c
    };
    name.chars().map(case).collect()
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    /// As it was sent.
    pub uri: String,
    pub headers: Headers,
    /// Empty if it was larger than the limit.
    pub body: Vec<u8>,
    pub too_large: bool,
    pub client: IpAddr,
    /// The address of the box it came to.
    pub local: IpAddr,
    /// It came over HTTPS.
    pub secure: bool,
}

impl Request {
    pub fn is_head(&self) -> bool {
        self.method == "HEAD"
    }
}

#[derive(Debug)]
pub enum Body {
    Bytes(Vec<u8>),
    /// A part of a file.
    File {
        file: File,
        start: u64,
        len: u64,
    },
}

impl Body {
    pub fn len(&self) -> u64 {
        match self {
            Self::Bytes(bytes) => bytes.len() as u64,
            Self::File { len, .. } => *len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    /// Without Date, Content-Length and Connection, which the server adds.
    pub headers: Vec<(&'static str, String)>,
    pub body: Body,
}

impl Response {
    pub fn new(status: u16) -> Self {
        Self { status, headers: Vec::new(), body: Body::Bytes(Vec::new()) }
    }

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = Body::Bytes(body.into());
        self
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| *key == name).map(|(_, value)| value.as_str())
    }

    /// Its body as text, for what is no file.
    pub fn text(&self) -> &str {
        match &self.body {
            Body::Bytes(bytes) => std::str::from_utf8(bytes).unwrap_or_default(),
            Body::File { .. } => "",
        }
    }
}

pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        409 => "Conflict",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        414 => "URI Too Long",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        507 => "Insufficient Storage",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_names_have_no_case() {
        let headers: Headers = [("if-NONE-match", " x "), ("HOST", "a"), ("host", "b")].into_iter().collect();
        assert_eq!((headers.get("If-None-Match"), headers.get("Host"), headers.get("Range")), ("x", "b", ""));
    }
}
