use rustix::fs::{Mode, fchmod};
use rustix::io::Errno;
use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// As many links as the old program follows.
const MAX_LINKS: usize = 16;

/// Replaces a file as a whole: after a power cut there is the old one or the new one. A link stays, the file
/// behind it is replaced.
pub fn write(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    let target = follow(path)?;
    let mut side = target.clone().into_os_string();
    side.push(".new");
    let side = PathBuf::from(side);
    let result = fill(&side, data, mode).and_then(|()| fs::rename(&side, &target));
    if result.is_err() {
        let _ = fs::remove_file(&side);
        return result;
    }
    let dir = target.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    match File::open(dir)?.sync_all() {
        // some network and user space file systems cannot do that for a directory
        Err(e) if matches!(Errno::from_io_error(&e), Some(Errno::INVAL | Errno::NOTSUP | Errno::NOSYS)) => Ok(()),
        done => done,
    }
}

fn fill(side: &Path, data: &[u8], mode: u32) -> Result<()> {
    // one that was left behind may have other rights or be a link
    match fs::remove_file(side) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(side)?;
    file.write_all(data)?;
    match fchmod(&file, Mode::from_raw_mode(mode)) {
        // FAT and exFAT have no rights; what they show comes from the mount
        Ok(()) | Err(Errno::PERM | Errno::NOTSUP | Errno::NOSYS) => {}
        Err(e) => return Err(e.into()),
    }
    file.sync_all()
}

fn follow(path: &Path) -> Result<PathBuf> {
    let mut target = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        match fs::read_link(&target) {
            // a relative link counts from its own directory, an absolute one replaces it
            Ok(link) => target = target.parent().unwrap_or(Path::new("")).join(link),
            Err(_) => return Ok(target),
        }
    }
    Err(Error::other("too many links"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn replaces_the_file_behind_a_link() {
        let dir = std::env::temp_dir().join(format!("nn-config-atomic-{}", std::process::id()));
        fs::create_dir_all(dir.join("real")).unwrap();
        let (link, real) = (dir.join("link"), dir.join("real/file"));
        fs::write(&real, "old").unwrap();
        fs::write(dir.join("real/file.new"), "left behind").unwrap();
        symlink("real/file", &link).unwrap();
        write(&link, b"new", 0o644).unwrap();
        assert_eq!(fs::read(&real).unwrap(), b"new");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o644);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_dir(dir.join("real")).unwrap().count(), 1);

        symlink("loop", dir.join("loop")).unwrap();
        assert!(write(&dir.join("loop"), b"", 0o644).is_err());
        assert!(write(&dir.join("none/file"), b"", 0o644).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
