use std::collections::BTreeMap;
use std::io::{ErrorKind, Result};
use std::path::Path;

/// A file of `key=value` lines. Keys nobody knows stay in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyValues {
    // bytes that are no UTF-8 have to survive as well, hence no String
    entries: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl KeyValues {
    /// None without a file.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(Self::parse(&bytes))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let mut entries = BTreeMap::new();
        for line in bytes.split(|&b| b == b'\n') {
            if let Some(at) = line.iter().position(|&b| b == b'=') {
                entries.insert(line[..at].to_vec(), line[at + 1..].to_vec());
            }
        }
        Self { entries }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (key, value) in &self.entries {
            bytes.extend_from_slice(key);
            bytes.push(b'=');
            bytes.extend_from_slice(value);
            bytes.push(b'\n');
        }
        bytes
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::write(path, &self.to_bytes(), 0o644)
    }

    /// None for a value that is no UTF-8 as well.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key.as_bytes()).and_then(|value| std::str::from_utf8(value).ok())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key.as_bytes())
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().filter_map(|key| std::str::from_utf8(key).ok())
    }

    /// Whether that changed anything.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        debug_assert!(!key.contains(['=', '\n']));
        // a line break would make a line of its own out of the rest
        let value = value.replace(['\n', '\r'], " ").into_bytes();
        if self.entries.get(key.as_bytes()) == Some(&value) {
            return false;
        }
        self.entries.insert(key.into(), value);
        true
    }

    pub fn remove(&mut self, key: &str) -> bool {
        self.entries.remove(key.as_bytes()).is_some()
    }

    /// The value goes to a new key, unless that has one already.
    pub(crate) fn rename(&mut self, from: &str, to: &str) {
        if let Some(value) = self.entries.remove(from.as_bytes()) {
            self.entries.entry(to.into()).or_insert(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_as_the_old_program_takes_them() {
        let text = b"no equals sign\n#a=b # c\n k=1\nk=2\nk=3=4\r\nempty=\n\xff=\xfe\nlast=5";
        let file = KeyValues::parse(text);
        assert_eq!((file.get("#a"), file.get(" k"), file.get("k")), (Some("b # c"), Some("1"), Some("3=4\r")));
        assert_eq!((file.get("empty"), file.get("last"), file.get("none")), (Some(""), Some("5"), None));
        assert_eq!(file.to_bytes(), b" k=1\n#a=b # c\nempty=\nk=3=4\r\nlast=5\n\xff=\xfe\n");
        assert_eq!(KeyValues::parse(&file.to_bytes()), file);
    }

    #[test]
    fn changes() {
        let mut file = KeyValues::parse(b"a=1\nb=2\nc=3\n");
        assert!(!file.set("a", "1") && file.set("a", "x\ny=z"));
        assert_eq!(file.get("a"), Some("x y=z"));
        file.rename("a", "b");
        file.rename("c", "d");
        file.rename("none", "e");
        assert_eq!(file.to_bytes(), b"b=2\nd=3\n");
        assert!(file.remove("b") && !file.remove("b"));
    }
}
