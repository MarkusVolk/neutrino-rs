//! Copies of the whole directory of the settings, made and taken back by `tar`.

use std::ffi::OsStr;
use std::fs;
use std::io::{Error, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// In the directory of the settings: what else is to be saved, one path per line.
const WANTED: &str = "tobackup.conf";

fn tar(args: &[&OsStr]) -> Result<Output> {
    let done = Command::new("tar").args(args).stdin(Stdio::null()).output()?;
    if done.status.success() {
        return Ok(done);
    }
    Err(Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned()))
}

fn wanted(config: &Path) -> Vec<PathBuf> {
    let own = config.join(WANTED);
    let list = fs::read_to_string(&own).unwrap_or_default();
    let paths = list.lines().map(|line| line.split('#').next().unwrap_or_default().trim());
    let paths = paths.filter(|path| path.starts_with('/')).map(PathBuf::from).filter(|path| path.exists());
    std::iter::once(config.to_owned()).chain(paths).collect()
}

pub fn save(config: &Path, file: &Path) -> Result<()> {
    let part = file.with_extension("part");
    // passwords may be in it
    fs::write(&part, "")?;
    fs::set_permissions(&part, fs::Permissions::from_mode(0o600))?;
    // from the root on, so that the names have none
    let paths = wanted(config);
    let names = paths.iter().map(|path| path.strip_prefix("/").unwrap_or(path).as_os_str());
    let args = ["-czf".as_ref(), part.as_os_str(), "-C".as_ref(), "/".as_ref(), "--".as_ref()];
    let done = tar(&args.into_iter().chain(names).collect::<Vec<_>>()).and_then(|_| fs::rename(&part, file));
    if done.is_err() {
        let _ = fs::remove_file(part);
    }
    done
}

/// Whether the file has settings of this program.
pub fn is_ours(config: &Path, file: &Path) -> bool {
    let Ok(list) = tar(&["-tf".as_ref(), file.as_os_str()]) else { return false };
    let settings = config.join("neutrino.conf");
    let settings = settings.strip_prefix("/").unwrap_or(&settings);
    String::from_utf8_lossy(&list.stdout).lines().any(|name| Path::new(name.trim_start_matches("./")) == settings)
}

pub fn restore(file: &Path) -> Result<()> {
    tar(&["-xf".as_ref(), file.as_os_str(), "-C".as_ref(), "/".as_ref()]).map(drop)
}

/// The settings, the tuners and the channels.
pub fn forget(config: &Path) -> Result<()> {
    let zapit = config.join("zapit");
    let mut files = vec![config.join("neutrino.conf")];
    for entry in fs::read_dir(zapit)?.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ending| ending == "conf" || ending == "xml") {
            files.push(path);
        }
    }
    for file in files.iter().filter(|file| file.exists()) {
        fs::remove_file(file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let root = std::env::temp_dir().join(format!("nn-copies-{}", std::process::id()));
        let config = root.join("config");
        fs::create_dir_all(config.join("zapit")).unwrap();
        fs::write(config.join("neutrino.conf"), "a=1\n").unwrap();
        fs::write(config.join("zapit/services.xml"), "x").unwrap();
        fs::write(root.join("more"), "m").unwrap();
        fs::write(config.join(WANTED), format!("# mine\n{}\n/not/there\n", root.join("more").display())).unwrap();
        let file = root.join("a.tar.gz");
        save(&config, &file).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(is_ours(&config, &file) && !is_ours(&root, &file) && !is_ours(&config, &root.join("more")));

        fs::remove_file(root.join("more")).unwrap();
        forget(&config).unwrap();
        assert!(!config.join("neutrino.conf").exists() && !config.join("zapit/services.xml").exists());
        restore(&file).unwrap();
        assert_eq!(fs::read(config.join("neutrino.conf")).unwrap(), b"a=1\n");
        assert!(config.join("zapit/services.xml").exists() && root.join("more").exists());
        assert!(save(&config, &root.join("none/a.tar.gz")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
