use std::fmt;
use std::io;
use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    /// A file or device, and what the system said about it.
    Io {
        path: PathBuf,
        source: io::Error,
    },
    /// A list that is not well-formed, with the place in the file.
    Xml {
        path: PathBuf,
        source: roxmltree::Error,
    },
    /// What was waited for in vain.
    Timeout(&'static str),
    Cancelled,
    /// What the lists or the transponder do not hold.
    NotFound(&'static str),
    /// What this crate cannot do (yet).
    Unsupported(&'static str),
    /// The table that broke its own format.
    Malformed(&'static str),
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: impl Into<io::Error>) -> Self {
        Error::Io { path: path.into(), source: source.into() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Xml { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Timeout(what) => write!(f, "timeout: no {what}"),
            Error::Cancelled => f.write_str("cancelled"),
            Error::NotFound(what) => write!(f, "{what} not found"),
            Error::Unsupported(what) => write!(f, "{what} not supported"),
            Error::Malformed(what) => write!(f, "malformed {what}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            Error::Xml { source, .. } => Some(source),
            _ => None,
        }
    }
}
