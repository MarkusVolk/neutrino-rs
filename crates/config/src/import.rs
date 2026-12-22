use std::fs;
use std::io::{ErrorKind, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// Takes over the settings of the old program, once: `own` stays as it is when it is there already.
/// The old directory is only read. Returns whether anything was taken.
pub fn import(old: &Path, own: &Path) -> Result<bool> {
    if own.exists() || !old.is_dir() {
        return Ok(false);
    }
    // half a copy must not look like a whole one at the next start
    let part = own.with_extension("part");
    match fs::remove_dir_all(&part) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    copy(old, &part)?;
    // there are passwords in it, and the old program left it open to all
    let web = part.join("nhttpd.conf");
    if web.exists() {
        fs::set_permissions(web, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(part, own)?;
    Ok(true)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    fs::set_permissions(to, fs::metadata(from)?.permissions())?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        // a link may lead anywhere, a socket or pipe has no content
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy(&from, &to)?;
        } else if kind.is_file() || kind.is_symlink() && from.is_file() {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_and_with_modes() {
        let root = std::env::temp_dir().join(format!("nn-import-{}", std::process::id()));
        let (old, own) = (root.join("old"), root.join("own"));
        fs::create_dir_all(old.join("zapit")).unwrap();
        fs::create_dir_all(root.join("own.part/rest")).unwrap();
        fs::write(old.join("neutrino.conf"), "a=1\n").unwrap();
        fs::write(old.join("zapit/secret"), "x").unwrap();
        fs::write(old.join("nhttpd.conf"), "x").unwrap();
        fs::set_permissions(old.join("zapit/secret"), fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&old, old.join("loop")).unwrap();

        assert!(import(&old, &own).unwrap());
        assert_eq!(fs::read(own.join("neutrino.conf")).unwrap(), b"a=1\n");
        assert_eq!(fs::metadata(own.join("zapit/secret")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(own.join("nhttpd.conf")).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!own.join("loop").exists() && !own.join("rest").exists() && !root.join("own.part").exists());

        fs::write(own.join("neutrino.conf"), "a=2\n").unwrap();
        assert!(!import(&old, &own).unwrap());
        assert_eq!(fs::read(own.join("neutrino.conf")).unwrap(), b"a=2\n");
        assert!(!import(&root.join("none"), &root.join("new")).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
}
