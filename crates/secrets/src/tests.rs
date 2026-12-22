use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

struct Dir(PathBuf);

impl Dir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nn-secrets-{test}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn sealed(&self) -> SealedFile {
        SealedFile::new(self.0.join("secrets.conf"), self.0.join("var/secrets.key"))
    }

    fn text(&self) -> String {
        fs::read_to_string(self.0.join("secrets.conf")).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_sealed_file() {
    let dir = Dir::new("sealed");
    let store = dir.sealed();
    assert_eq!(store.load("a"), None);
    store.remove("a").unwrap();
    store.store("a", "pässword=1").unwrap();
    store.store("b", "x").unwrap();
    assert_eq!((store.load("a").as_deref(), store.load("b").as_deref()), (Some("pässword=1"), Some("x")));
    assert!(dir.text().starts_with("a=enc1:") && !dir.text().contains("ssword"));
    for file in ["secrets.conf", "var/secrets.key"] {
        assert_eq!(fs::metadata(dir.0.join(file)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    store.remove("b").unwrap();
    assert_eq!(store.load("b"), None);

    // another key opens nothing, a broken one is not replaced
    fs::write(dir.0.join("var/secrets.key"), [7; 32]).unwrap();
    assert_eq!(store.load("a"), None);
    fs::write(dir.0.join("var/secrets.key"), "short").unwrap();
    assert!(store.store("a", "new").is_err());
    assert!(dir.text().starts_with("a=enc1:"));
}

/// Sealed by the old program's way with openssl: key 0..31, nonce 0..11.
#[test]
fn a_value_of_the_old_program() {
    let dir = Dir::new("known");
    fs::create_dir(dir.0.join("var")).unwrap();
    fs::write(dir.0.join("var/secrets.key"), std::array::from_fn::<u8, 32, _>(|n| n as u8)).unwrap();
    fs::write(dir.0.join("secrets.conf"), "k=enc1:AAECAwQFBgcICQoLIGe+fqyIVxyCl17zkEax7KPm6TBWkA==\n").unwrap();
    assert_eq!(dir.sealed().load("k").as_deref(), Some("geheim"));
}

#[test]
fn the_sample() {
    let dir = Dir::new("sample");
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/data/files/secrets.conf");
    fs::copy(sample, dir.0.join("secrets.conf")).unwrap();
    let store = dir.sealed();
    assert_eq!(store.load("network_nfs_password_0").as_deref(), Some("plain-example"));
    assert_eq!((store.load("assistant_stt_key"), store.load("assistant_claude_key")), (None, None));
    assert!(!dir.text().contains("plain-example") && dir.text().contains("assistant_stt_key=enc1:AAAA\n"));
    assert_eq!(store.load("network_nfs_password_0").as_deref(), Some("plain-example"));
}

/// A program in its place shows what is asked of it.
#[test]
fn systemd_creds() {
    let dir = Dir::new("creds");
    let program = dir.0.join("fake");
    let script = "#!/bin/sh\n[ \"$1\" = --user ] && shift\n[ \"$2\" = --name=neutrino-a ] || exit 1\n\
                  case $1 in encrypt) { echo sealed; cat; } > \"$4\" ;; decrypt) tail -n +2 \"$3\" ;; esac\n";
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let store = SystemdCreds::with_program(dir.0.join("credentials"), &program);
    assert_eq!(store.load("a"), None);
    store.store("a", "word").unwrap();
    assert_eq!(store.load("a").as_deref(), Some("word"));
    let file = dir.0.join("credentials/a.cred");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(store.store("b", "word").is_err());
    assert_eq!(fs::read_dir(dir.0.join("credentials")).unwrap().count(), 1);
    store.remove("a").unwrap();
    store.remove("a").unwrap();
    assert!(!file.exists());
}

struct Refuses;

impl Store for Refuses {
    fn name(&self) -> &'static str {
        "refuses"
    }

    fn load(&self, _: &str) -> Option<String> {
        None
    }

    fn store(&self, _: &str, _: &str) -> Result<()> {
        Err(Error::other("no"))
    }

    fn remove(&self, _: &str) -> Result<()> {
        Ok(())
    }
}

#[test]
fn the_best_store_that_takes_it() {
    let (good, worse) = (Dir::new("good"), Dir::new("worse"));
    worse.sealed().store("a", "1").unwrap();
    let mut secrets = Secrets::new(vec![Box::new(Refuses), Box::new(good.sealed()), Box::new(worse.sealed())]);
    assert_eq!(secrets.get("a").as_deref(), Some("1"));
    assert_eq!((good.sealed().load("a").as_deref(), worse.sealed().load("a")), (Some("1"), None));
    secrets.set("a", "2").unwrap();
    assert_eq!((secrets.get("a").as_deref(), good.sealed().load("a").as_deref()), (Some("2"), Some("2")));
    secrets.set("a", "").unwrap();
    assert_eq!((secrets.get("a"), good.sealed().load("a")), (None, None));
    assert!(Secrets::new(vec![Box::new(Refuses)]).set("a", "1").is_err());
}

#[test]
fn out_of_the_settings() {
    let dir = Dir::new("adopt");
    let conf = dir.0.join("neutrino.conf");
    let text = "timer_remotebox_pass_1=one\nassistant_claude_key=\nnetwork_nfs_password_0=two\nlanguage=english\n";
    fs::write(&conf, text).unwrap();
    let mut settings = Settings::load(&conf).unwrap();
    Secrets::new(vec![Box::new(Refuses)]).adopt(&mut settings);
    assert_eq!(settings.file().get("network_nfs_password_0"), Some("two"));

    let mut secrets = Secrets::new(vec![Box::new(dir.sealed())]);
    secrets.adopt(&mut settings);
    assert_eq!(secrets.get("timer_remotebox_pass_1").as_deref(), Some("one"));
    assert_eq!(secrets.get("network_nfs_password_0").as_deref(), Some("two"));
    settings.save().unwrap();
    let saved = fs::read_to_string(&conf).unwrap();
    assert!(!saved.contains("pass_1") && !saved.contains("claude_key") && saved.contains("language=english\n"));
}

#[test]
fn names() {
    for key in ["network_nfs_password_7", "assistant_claude_key", "softupdate_proxypassword"] {
        assert!(is_secret(key), "{key}");
    }
    for key in ["network_nfs_password_x", "assistant_claude_key_2", "network_nfs_recordingdir", "language"] {
        assert!(!is_secret(key), "{key}");
    }
}
