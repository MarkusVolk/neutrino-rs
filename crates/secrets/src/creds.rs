use crate::Store;
use std::fs::{self, DirBuilder, Permissions};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Files sealed by systemd-creds, with the TPM or the key of the host.
pub struct SystemdCreds {
    dir: PathBuf,
    program: PathBuf,
}

impl SystemdCreds {
    /// None without systemd-creds.
    pub fn new(dir: impl Into<PathBuf>) -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        let program = std::env::split_paths(&path).map(|dir| dir.join("systemd-creds")).find(|p| p.is_file())?;
        Some(Self::with_program(dir, program))
    }

    pub(crate) fn with_program(dir: impl Into<PathBuf>, program: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), program: program.into() }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.cred"))
    }

    fn command(&self, verb: &str, name: &str) -> Command {
        let mut command = Command::new(&self.program);
        if !rustix::process::geteuid().is_root() {
            command.arg("--user");
        }
        command.arg(verb).arg(format!("--name=neutrino-{name}")).stderr(Stdio::null());
        command
    }
}

impl Store for SystemdCreds {
    fn name(&self) -> &'static str {
        "systemd-creds"
    }

    fn load(&self, name: &str) -> Option<String> {
        let path = self.path(name);
        if !path.exists() {
            return None;
        }
        let output = self.command("decrypt", name).arg(path).arg("-").stdin(Stdio::null()).output().ok()?;
        if !output.status.success() {
            eprintln!("[secrets] systemd-creds cannot open {name}");
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }

    fn store(&self, name: &str, value: &str) -> Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.dir)?;
        let path = self.path(name);
        let side = path.with_extension("cred.tmp");
        let mut child = self.command("encrypt", name).arg("-").arg(&side).stdin(Stdio::piped()).spawn()?;
        // closed at the end of the statement, which ends the input
        let written = child.stdin.take().expect("piped").write_all(value.as_bytes());
        let status = child.wait()?;
        let result = written
            .and_then(|()| if status.success() { Ok(()) } else { Err(Error::other(status.to_string())) })
            .and_then(|()| fs::set_permissions(&side, Permissions::from_mode(0o600)))
            .and_then(|()| fs::rename(&side, &path));
        if result.is_err() {
            let _ = fs::remove_file(&side);
        }
        result
    }

    fn remove(&self, name: &str) -> Result<()> {
        match fs::remove_file(self.path(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
