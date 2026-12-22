//! Passwords and keys, kept apart from the settings: a copy of the settings holds no usable secret.
//! Names and formats are those of the old program (docs/contracts/files.md, 1.2).

mod creds;
mod sealed;

pub use creds::SystemdCreds;
pub use sealed::SealedFile;

use nn_config::Settings;
use std::collections::HashMap;
use std::io::{Error, Result};

/// A place for secrets.
pub trait Store: Send {
    fn name(&self) -> &'static str;
    /// None without the secret, and for one that cannot be opened.
    fn load(&self, name: &str) -> Option<String>;
    fn store(&self, name: &str, value: &str) -> Result<()>;
    fn remove(&self, name: &str) -> Result<()>;
}

/// Numbered ones end with `_`.
const IN_SETTINGS: &[&str] = &[
    "network_nfs_password_",
    "timer_remotebox_pass_",
    "assistant_mcp_token_",
    "assistant_claude_key",
    "assistant_openai_key",
    "assistant_stt_key",
    "assistant_box_server_token",
    "softupdate_proxypassword",
];

pub struct Secrets {
    /// The best first.
    stores: Vec<Box<dyn Store>>,
    cache: HashMap<String, Option<String>>,
}

impl Secrets {
    pub fn new(stores: Vec<Box<dyn Store>>) -> Self {
        Self { stores, cache: HashMap::new() }
    }

    /// Asks the stores once; that can take a moment.
    pub fn get(&mut self, name: &str) -> Option<String> {
        if let Some(known) = self.cache.get(name) {
            return known.clone();
        }
        let found = self.stores.iter().enumerate().find_map(|(n, store)| Some((n, store.load(name)?)));
        let value = found.map(|(n, value)| {
            // it moves to the best store; if that fails it is still where it was
            if n > 0
                && let Err(e) = self.put(name, &value)
            {
                eprintln!("[secrets] {name}: {e}");
            }
            value
        });
        self.cache.insert(name.to_owned(), value.clone());
        value
    }

    /// An empty value removes the secret.
    pub fn set(&mut self, name: &str, value: &str) -> Result<()> {
        if value.is_empty() {
            for store in &self.stores {
                store.remove(name)?;
            }
            self.cache.insert(name.to_owned(), None);
            return Ok(());
        }
        if self.cache.get(name).is_some_and(|known| known.as_deref() == Some(value)) {
            return Ok(());
        }
        self.put(name, value)?;
        self.cache.insert(name.to_owned(), Some(value.to_owned()));
        Ok(())
    }

    /// Into the best store that takes it, and out of all others.
    fn put(&self, name: &str, value: &str) -> Result<()> {
        let mut last = Error::other("no store for secrets");
        for (n, store) in self.stores.iter().enumerate() {
            match store.store(name, value) {
                Ok(()) => {
                    for (_, other) in self.stores.iter().enumerate().filter(|(other, _)| *other != n) {
                        other.remove(name)?;
                    }
                    return Ok(());
                }
                Err(e) => last = Error::new(e.kind(), format!("{}: {e}", store.name())),
            }
        }
        Err(last)
    }

    /// Takes the secrets out of the settings. One that no store takes stays there.
    pub fn adopt(&mut self, settings: &mut Settings) {
        let keys: Vec<String> = settings.file().keys().filter(|key| is_secret(key)).map(str::to_owned).collect();
        for key in keys {
            let value = settings.file().get(&key).unwrap_or_default().to_owned();
            if !value.is_empty()
                && let Err(e) = self.set(&key, &value)
            {
                eprintln!("[secrets] {key} stays in the settings: {e}");
                continue;
            }
            settings.remove_raw(&key);
        }
    }
}

/// Whether the value of this key must not be shown or handed out.
pub fn is_secret(key: &str) -> bool {
    IN_SETTINGS.iter().any(|name| match key.strip_prefix(name) {
        Some("") => !name.ends_with('_'),
        Some(number) => name.ends_with('_') && number.bytes().all(|b| b.is_ascii_digit()),
        None => false,
    })
}

#[cfg(test)]
mod tests;
