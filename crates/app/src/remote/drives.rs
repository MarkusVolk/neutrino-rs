//! Drives, shares, and what only the old interface asks for.

use super::{Remote, lock};
use crate::network;
use crate::state::Effect;
use crate::sysinfo::mounts;
use nn_config::lists::{SHARES, Share, Sources};
use nn_dvb::ChannelId;
use nn_net::mount::{self, Fault};
use nn_web::tv::*;
use std::fs;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};

/// The packet that wakes a computer.
fn magic(mac: &str) -> Option<Vec<u8>> {
    let mac: Vec<u8> = mac.split([':', '-']).map(|part| u8::from_str_radix(part, 16).ok()).collect::<Option<_>>()?;
    (mac.len() == 6).then(|| [vec![0xff; 6], mac.repeat(16)].concat())
}

impl Remote {
    /// Waits until it is done, for a while.
    fn turn_drive(&self, name: &str, on: bool) -> bool {
        let wanted = name.to_owned();
        if !self.act(move |state| state.turn_drive(&wanted, on)).unwrap_or(false) {
            return false;
        }
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let now = self.drives().into_iter().find(|drive| drive.name == name).map(|drive| drive.mounted);
            if now == Some(on) {
                return true;
            }
        }
        false
    }
}

impl Drives for Remote {
    fn can_mount(&self) -> bool {
        mount::is_allowed()
    }

    fn mounts(&self) -> Vec<Mount> {
        let shares = self.shares();
        let fstab = fs::read_to_string("/etc/fstab").unwrap_or_default();
        let known: Vec<_> = mounts(&fstab).map(|mount| mount.point).collect();
        let is_share = |mount: &Mount| {
            shares.iter().any(|share| !share.host.is_empty() && mount.point == Path::new(&share.local_dir))
        };
        let now = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        mounts(&now)
            .map(|mount| Mount { is_known: known.contains(&mount.point) || is_share(&mount), ..mount })
            .collect()
    }

    fn drives(&self) -> Vec<Drive> {
        let drive = |device: &nn_drives::Device| Drive {
            name: device.name.clone(),
            label: device.label.clone(),
            file_system: device.fs.clone(),
            mounted: device.is_mounted(),
            points: device.points.clone(),
            is_system: device.is_of_system(),
        };
        let list = move |host: &mut dyn super::Host| {
            let drives = &host.state().drives().0;
            drives.iter().filter(|device| device.has_files()).map(drive).collect()
        };
        self.ask(list).unwrap_or_default()
    }

    fn mount_drive(&self, name: &str) -> bool {
        self.turn_drive(name, true)
    }

    fn unmount_drive(&self, name: &str) -> bool {
        self.turn_drive(name, false)
    }

    fn shares(&self) -> Vec<Share> {
        self.ask(|host| host.settings().shares()).unwrap_or_default()
    }

    fn has_password(&self, slot: usize) -> bool {
        lock(&self.secrets).get(&Share::password_key(slot)).is_some()
    }

    fn set_share(&self, slot: usize, share: &Share, password: Option<&str>) -> bool {
        if slot >= SHARES {
            return false;
        }
        if let Some(password) = password
            && let Err(e) = lock(&self.secrets).set(&Share::password_key(slot), password)
        {
            eprintln!("[remote] {e}");
            return false;
        }
        let share = share.clone();
        let saved = self.ask(move |host| {
            host.settings().set_share(slot, &share);
            host.settings_changed()
        });
        saved.unwrap_or(false)
    }

    fn mount_share(&self, slot: usize) -> Result<(), (NoMount, String)> {
        let failed = || (NoMount::Failed, "there is no such share".to_owned());
        let share = self.shares().into_iter().nth(slot).ok_or_else(failed)?;
        let password = lock(&self.secrets).get(&Share::password_key(slot)).unwrap_or_default();
        network::mount_share(&share, &password).map_err(|fault| {
            let kind = match fault {
                Fault::InUse => NoMount::AlreadyMounted,
                Fault::NotSupported => NoMount::NotSupported,
                Fault::NoAnswer => NoMount::Timeout,
                _ => NoMount::Failed,
            };
            (kind, fault.to_string())
        })
    }

    fn unmount(&self, point: &Path) -> bool {
        mount::unmount(point, false).inspect_err(|e| eprintln!("[remote] {}: {e}", point.display())).is_ok()
    }

    fn find_hosts(&self) -> Result<Vec<Host>, String> {
        let hosts = nn_net::hosts::find().ok_or("the box has no IPv4 network")?;
        let host = |host: nn_net::hosts::Host| Host {
            address: host.address.to_string(),
            name: host.name,
            smb: host.smb,
            nfs: host.nfs,
        };
        Ok(hosts.into_iter().map(host).collect())
    }

    fn can_list_shares(&self) -> bool {
        false
    }

    fn list_shares(&self, _: &str, _: bool, _: &str, _: &str) -> Result<Vec<(String, String)>, (NoList, String)> {
        Err((NoList::NotSupported, "this version cannot list shares yet".into()))
    }
}

/// What the program cannot do yet answers with false or nothing.
impl Extras for Remote {
    fn set_mode(&self, radio: bool) -> bool {
        self.act(move |state| {
            let effects = state.set_radio(radio);
            (state.is_radio() == radio, effects)
        })
        .unwrap_or(false)
    }

    fn record(&self, on: bool) -> bool {
        self.act(move |state| state.record_current(on)).unwrap_or(false)
    }

    fn is_decoding(&self) -> bool {
        self.ask(|host| host.state().streams().known).unwrap_or(false)
    }

    fn set_decoding(&self, _: bool) -> bool {
        false
    }

    fn is_guide_read(&self) -> bool {
        true
    }

    fn set_guide_read(&self, on: bool) -> bool {
        on
    }

    fn volume(&self) -> u8 {
        self.ask(|host| host.state().volume()).unwrap_or(0)
    }

    fn is_muted(&self) -> bool {
        self.ask(|host| host.state().is_muted()).unwrap_or(false)
    }

    fn set_volume(&self, percent: u8) {
        self.act(move |state| ((), state.set_volume(percent)));
    }

    fn set_muted(&self, on: bool) {
        self.act(move |state| ((), state.set_muted(on)));
    }

    fn is_locked(&self) -> bool {
        self.ask(|host| host.state().is_locked()).unwrap_or(false)
    }

    fn set_locked(&self, on: bool) -> bool {
        self.act(move |state| (true, state.set_locked(on))).unwrap_or(false)
    }

    fn picture(&self) -> Picture {
        let (width, height) = self.ask(|host| host.reception()).and_then(|on| on.size).unwrap_or_default();
        Picture { width: width as u32, height: height as u32, rate: "unknown", format: "unknown" }
    }

    fn set_format(&self, _: &str) -> bool {
        false
    }

    /// Nobody knows how many channels it has, nor its rate.
    fn sound(&self) -> String {
        let streams = self.ask(|host| host.state().streams()).unwrap_or_default();
        let on = streams.audio.iter().find(|sound| sound.selected);
        on.map_or(String::new(), |sound| sound.codec.to_uppercase())
    }

    fn ca_systems(&self) -> Vec<u16> {
        self.ask(|host| host.state().encryption().to_vec()).unwrap_or_default()
    }

    fn pids(&self) -> Pids {
        self.ask(|host| host.state().pids()).unwrap_or_default()
    }

    /// Not every driver counts errors.
    fn signal(&self) -> Option<Signal> {
        let [strength, quality] = self.ask(|host| host.reception())?.signal?.map(u32::from);
        Some(Signal { strength, quality, errors: 0 })
    }

    fn sub_channels(&self) -> Vec<(ChannelId, String)> {
        Vec::new()
    }

    fn zap_sub(&self, _: ChannelId) -> bool {
        false
    }

    fn edit_bouquets(&self, edit: Edit) -> bool {
        let (dir, shown) = (self.fixed.channel_dir.clone(), self.known().channels.clone());
        self.ask(move |host| {
            // the editor on the screen would write over it
            if host.state().is_editing() {
                return false;
            }
            let lists = host.state().lists().clone();
            let done = super::bouquets::apply(&dir, &shown.bouquets, &lists, edit);
            done.unwrap_or_else(|e| {
                eprintln!("[bouquets] {e}");
                false
            }) && host.reload_lists()
        })
        .unwrap_or(false)
    }

    /// Every change is written at once.
    fn save_bouquets(&self) -> bool {
        true
    }

    /// Nothing changes them but the files.
    fn reload_channels(&self, _: bool) -> bool {
        self.ask(|host| host.reload_lists()).unwrap_or(false)
    }

    fn reload_settings(&self) -> bool {
        let read = self.ask(|host| match host.settings().reload() {
            Ok(()) => host.settings_changed(),
            Err(e) => {
                eprintln!("[settings] {e}");
                false
            }
        });
        read.unwrap_or(false)
    }

    fn reload_plugins(&self) -> bool {
        self.act(|_| (true, vec![Effect::FindPlugins])).unwrap_or(false)
    }

    fn start_plugin(&self, name: &str) -> bool {
        self.begin_plugin(name).is_ok()
    }

    fn set_web_lists(&self, lists: WebLists) -> bool {
        self.act(|state| {
            let lists =
                [(Sources::WebTv, lists.web_tv), (Sources::WebRadio, lists.web_radio), (Sources::Guides, lists.xmltv)];
            let set = lists.into_iter().filter_map(|(of, list)| Some(state.set_sources(of, &list?)));
            (true, set.flatten().collect())
        })
        .unwrap_or(false)
    }

    fn channel_dir(&self) -> PathBuf {
        self.fixed.channel_dir.clone()
    }

    fn movie_dirs(&self) -> Vec<PathBuf> {
        let dir = self.kept().movie_dir.clone();
        if dir.as_os_str().is_empty() { Vec::new() } else { vec![dir] }
    }

    /// Of the network card the box reaches others with.
    fn mac_address(&self) -> String {
        let routes = fs::read_to_string("/proc/net/route").unwrap_or_default();
        let card = routes.lines().skip(1).find_map(|line| {
            let mut words = line.split_whitespace();
            let card = words.next()?;
            (words.next()? == "00000000").then_some(card)
        });
        let read = |card| fs::read_to_string(format!("/sys/class/net/{card}/address")).ok();
        card.and_then(read).map(|text| text.trim().to_owned()).unwrap_or_default()
    }

    fn wake(&self, mac: &str) -> bool {
        let Some(packet) = magic(mac) else { return false };
        let send = || {
            let socket = UdpSocket::bind("0.0.0.0:0")?;
            socket.set_broadcast(true)?;
            socket.send_to(&packet, "255.255.255.255:9")
        };
        send().inspect_err(|e| eprintln!("[remote] {e}")).is_ok()
    }

    fn send_timers(&self, to: &str, by_name: bool, force: bool) -> bool {
        let to = to.to_owned();
        let Some(Some((mut login, timers, margins))) = self.ask(move |host| {
            let state = host.state();
            let login = state.box_named(&to, by_name)?;
            Some((login, state.timers_to_send(), state.margins()))
        }) else {
            return false;
        };
        login.password.0 = lock(&self.secrets).get(&login.password.0).unwrap_or_default();
        let there = timers.iter().filter(|timer| crate::others::send(&login, timer, margins).is_ok() || force);
        let there: Vec<u32> = there.map(|timer| timer.id).collect();
        for id in there {
            self.act(move |state| ((), state.take_timer(id).unwrap_or_default()));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packet_that_wakes() {
        let packet = magic("02:00:00:00:00:0a").unwrap();
        assert_eq!((packet.len(), &packet[..7], packet[101]), (102, &[255, 255, 255, 255, 255, 255, 2][..], 10));
        assert!(magic("02:00").is_none() && magic("02:00:00:00:00:xx").is_none());
    }
}
