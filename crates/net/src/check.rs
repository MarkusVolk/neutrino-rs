//! Whether others can be reached.

use std::process::{Command, Stdio};

/// Asks once and waits two seconds at most.
pub fn answers(host: &str) -> bool {
    // a name must not be taken for an option
    if host.is_empty() || host.starts_with('-') {
        return false;
    }
    let mut command = Command::new("ping");
    command.args(["-c", "1", "-W", "2", host]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.status().is_ok_and(|status| status.success())
}
