//! The network of the box: what its interfaces have and are to have, WLAN by iwd, Bluetooth by BlueZ.

pub mod bluetooth;
mod bus;
pub mod check;
pub mod hosts;
pub mod interfaces;
pub mod mount;
pub mod proxy;
pub mod setup;
pub mod wlan;

/// Whoever has an access point or a device chooses its name, so only text of it is shown.
fn shown(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}
