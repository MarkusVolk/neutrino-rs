use crate::Store;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::prelude::{BASE64_STANDARD, Engine};
use nn_config::KeyValues;
use rustix::rand::{GetRandomFlags, getrandom};
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;

const PREFIX: &str = "enc1:";
const NONCE: usize = 12;
const TAG: usize = 16;

/// A file only its owner can read, its values sealed with a key that lies elsewhere. The box opens them on its
/// own, so root on the box can as well; the seal is for copies of the settings.
pub struct SealedFile {
    file: PathBuf,
    /// Outside the directory of the settings.
    key: PathBuf,
}

impl SealedFile {
    pub fn new(file: impl Into<PathBuf>, key: impl Into<PathBuf>) -> Self {
        Self { file: file.into(), key: key.into() }
    }

    /// None without a key. One that is there but broken is an error: a new one would lose what it sealed.
    fn cipher(&self) -> Result<Option<Aes256Gcm>> {
        match fs::read(&self.key) {
            Ok(key) => Aes256Gcm::new_from_slice(&key).map(Some).map_err(|_| Error::other("the key is broken")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn new_cipher(&self) -> Result<Aes256Gcm> {
        let key = random::<32>()?;
        if let Some(dir) = self.key.parent() {
            fs::create_dir_all(dir)?;
        }
        nn_config::write(&self.key, &key, 0o600)?;
        Ok(Aes256Gcm::new(&key.into()))
    }

    fn seal(&self, value: &str) -> Result<String> {
        let cipher = match self.cipher()? {
            Some(cipher) => cipher,
            None => self.new_cipher()?,
        };
        let nonce = random::<NONCE>()?;
        let sealed = cipher.encrypt(&Nonce::from(nonce), value.as_bytes()).map_err(|_| Error::other("cannot seal"))?;
        Ok(format!("{PREFIX}{}", BASE64_STANDARD.encode([&nonce[..], &sealed].concat())))
    }

    fn open(&self, sealed: &str) -> Option<String> {
        let bytes = BASE64_STANDARD.decode(sealed).ok().filter(|bytes| bytes.len() >= NONCE + TAG)?;
        let (nonce, sealed) = bytes.split_first_chunk::<NONCE>()?;
        let plain = self.cipher().ok()??.decrypt(&Nonce::from(*nonce), sealed).ok()?;
        String::from_utf8(plain).ok()
    }

    fn save(&self, file: &KeyValues) -> Result<()> {
        nn_config::write(&self.file, &file.to_bytes(), 0o600)
    }
}

impl Store for SealedFile {
    fn name(&self) -> &'static str {
        "secrets.conf"
    }

    fn load(&self, name: &str) -> Option<String> {
        let file = KeyValues::load(&self.file).ok()??;
        let text = file.get(name).filter(|text| !text.is_empty())?;
        let Some(sealed) = text.strip_prefix(PREFIX) else {
            // from before the seal
            let value = text.to_owned();
            if let Err(e) = self.store(name, &value) {
                eprintln!("[secrets] {name} is not sealed: {e}");
            }
            return Some(value);
        };
        let value = self.open(sealed);
        if value.is_none() {
            eprintln!("[secrets] {name} cannot be opened: {} is missing or another one", self.key.display());
        }
        value.filter(|value| !value.is_empty())
    }

    fn store(&self, name: &str, value: &str) -> Result<()> {
        let sealed = self.seal(value)?;
        let mut file = KeyValues::load(&self.file)?.unwrap_or_default();
        file.set(name, &sealed);
        self.save(&file)
    }

    fn remove(&self, name: &str) -> Result<()> {
        let mut file = KeyValues::load(&self.file)?.unwrap_or_default();
        if file.remove(name) { self.save(&file) } else { Ok(()) }
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    // up to 256 bytes come whole
    if getrandom(&mut bytes, GetRandomFlags::empty())? != N {
        return Err(Error::other("no random numbers"));
    }
    Ok(bytes)
}
