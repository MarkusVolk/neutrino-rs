//! The pages of the network volumes: directories of other computers and where they are mounted.

use super::network::{NetOrder, Page, Place};
use super::quick::Order;
use super::setup::{Does, Line, Words};
use super::{Effect, State};
use crate::network::{Hidden, Job, VolumeJob};
use nn_config::lists::{SHARES, Share, ShareKind};
use nn_net::hosts::Host;
use nn_net::mount::{Fault, device};
use nn_ui::{Colour, MenuItem};
use nn_web::tv::Mount;
use std::path::{Path, PathBuf};

/// A text of one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Text {
    Host,
    RemoteDir,
    LocalDir,
    Options(usize),
    User,
    Mac,
}

impl Text {
    pub fn name(self) -> &'static str {
        match self {
            Self::Host => "nfs.ip",
            Self::RemoteDir => "nfs.dir",
            Self::LocalDir => "nfs.localdir",
            Self::Options(_) => "nfs.mount_options",
            Self::User => "nfs.username",
            Self::Mac => "nfs.mac",
        }
    }

    fn of(self, share: &mut Share) -> &mut String {
        match self {
            Self::Host => &mut share.host,
            Self::RemoteDir => &mut share.remote_dir,
            Self::LocalDir => &mut share.local_dir,
            Self::Options(at) => &mut share.options[at],
            Self::User => &mut share.user,
            Self::Mac => &mut share.mac,
        }
    }
}

/// What is wanted on these pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VolumeOrder {
    Open,
    /// The place with this number.
    Slot(usize),
    Mount,
    Unmount(PathBuf),
    /// True once the viewer was asked.
    Clear(bool),
    Mac,
    Find,
    Take(Host),
}

#[derive(Default)]
pub(super) struct Volumes {
    slot: usize,
    mounts: Vec<Mount>,
    /// The search was not left meanwhile.
    pub searches: bool,
}

impl Volumes {
    /// Where the share is mounted now, and whether it is this one that is there.
    fn holder(&self, share: &Share) -> Option<(&Mount, bool)> {
        let point = Path::new(&share.local_dir);
        let mount = self.mounts.iter().rev().find(|mount| mount.point == point)?;
        Some((mount, mount.device == device(share)))
    }
}

/// How it is called in the list.
fn title(share: &Share) -> String {
    if share.host.is_empty() { String::new() } else { device(share) }
}

impl State {
    fn share(&self) -> Share {
        self.settings.shares().swap_remove(self.volumes.slot)
    }

    fn change_volume_settings(&mut self, change: impl FnOnce(&mut Share)) {
        let mut share = self.share();
        change(&mut share);
        self.settings.set_share(self.volumes.slot, &share);
    }

    pub(super) fn volume_order(&mut self, order: VolumeOrder) -> Vec<Effect> {
        let job = |job| Job::Volume(job);
        let ask = |order| Order::Net(NetOrder::Volume(order));
        match order {
            VolumeOrder::Open => {
                let mut effects = self.show_form(Page::Volumes);
                effects.push(Effect::Network(job(VolumeJob::Look)));
                effects
            }
            VolumeOrder::Slot(slot) => {
                self.volumes.slot = slot;
                self.show_form(Page::Volume)
            }
            VolumeOrder::Mount => {
                let share = Box::new(self.share());
                let password = Share::password_key(self.volumes.slot);
                self.net_busy("volume.mounting", job(VolumeJob::Mount { share, password: Hidden(password) }))
            }
            VolumeOrder::Unmount(point) => vec![Effect::Network(job(VolumeJob::Unmount(point)))],
            VolumeOrder::Clear(false) => {
                let text = format!("{}\n{}", title(&self.share()), self.text("volume.clear_ask"));
                self.ask(&text, false, ask(VolumeOrder::Clear(true)))
            }
            VolumeOrder::Clear(true) => {
                let slot = self.volumes.slot;
                self.settings.set_share(slot, &Share::empty(slot));
                self.renew_forms(true);
                let mut effects = self.refresh();
                effects.push(Effect::Secret(Share::password_key(slot), Hidden(String::new())));
                effects
            }
            VolumeOrder::Mac => self.net_busy("nfs.mac_refresh", job(VolumeJob::Mac(self.share().host))),
            VolumeOrder::Find => {
                self.volumes.searches = true;
                self.net_busy("volume.searching", job(VolumeJob::Find))
            }
            VolumeOrder::Take(host) => {
                self.change_volume_settings(|share| {
                    share.host = if host.name.is_empty() { host.address.to_string() } else { host.name };
                    // names of the home network do not work everywhere, the address does
                    if nn_net::mount::address_of(&share.host).is_none() {
                        share.host = host.address.to_string();
                    }
                    share.kind = if host.smb { ShareKind::Cifs } else { ShareKind::Nfs };
                });
                self.renew_forms(true);
                self.refresh()
            }
        }
    }

    // --- what is found out ---

    pub(super) fn volumes_seen(&mut self, mounts: Vec<Mount>) -> Vec<Effect> {
        self.volumes.mounts = mounts;
        self.renew_net()
    }

    pub(super) fn volume_done(&mut self, done: Result<(), Fault>) -> Vec<Effect> {
        let Err(fault) = done else { return Vec::new() };
        let why = match fault {
            Fault::NotSupported => "nfs.mounterror_notsup",
            Fault::InUse => "nfs.localdir_in_use",
            Fault::NotFound => "volume.not_found",
            Fault::NoAnswer => "nfs.mounttimeout",
            Fault::Login => "volume.login",
            Fault::NoShare => "volume.no_share",
            Fault::Other(text) => {
                let text = format!("{}\n{text}", self.text("nfs.mounterror"));
                return self.tell(&text);
            }
        };
        self.tell_of(why)
    }

    pub(super) fn take_mac(&mut self, mac: Option<String>) -> Vec<Effect> {
        let Some(mac) = mac else { return self.tell_of("volume.no_mac") };
        self.change_volume_settings(|share| share.mac = mac);
        self.renew_net()
    }

    /// `is_open`: the viewer still waits.
    pub(super) fn hosts_found(&mut self, hosts: Option<Vec<Host>>, is_open: bool) -> Vec<Effect> {
        if !std::mem::take(&mut self.volumes.searches) || !is_open {
            return Vec::new();
        }
        let hosts = hosts.unwrap_or_default();
        if hosts.is_empty() {
            return self.tell_of("volume.no_hosts");
        }
        let entry = |host: Host| {
            let kinds = [(host.smb, "nfs.type_cifs"), (host.nfs, "nfs.type_nfs")];
            let kinds: Vec<_> = kinds.into_iter().filter(|(has, _)| *has).map(|(_, key)| self.text(key)).collect();
            let name = if host.name.is_empty() { host.address.to_string() } else { host.name.clone() };
            let value = format!("{}  {}", host.address, kinds.join(", "));
            (MenuItem { value, ..MenuItem::entry(name) }, Some(Order::Net(NetOrder::Volume(VolumeOrder::Take(host)))))
        };
        let entries = hosts.into_iter().map(entry).collect();
        let title = self.text("volume.hosts").to_owned();
        self.show_choice(&title, entries, 0)
    }

    // --- the pages ---

    pub(super) fn volume_number(&self, place: Place) -> i64 {
        let share = self.share();
        if place == Place::VolumeKind { (share.kind == ShareKind::Cifs).into() } else { share.mount_at_start.into() }
    }

    pub(super) fn set_volume_number(&mut self, place: Place, number: i64) {
        self.change_volume_settings(|share| match place {
            Place::VolumeKind => share.kind = if number == 0 { ShareKind::Nfs } else { ShareKind::Cifs },
            _ => share.mount_at_start = number != 0,
        });
    }

    pub(super) fn volume_text(&self, text: Text) -> String {
        text.of(&mut self.share()).clone()
    }

    pub(super) fn set_volume_text(&mut self, text: Text, words: &str) {
        self.change_volume_settings(|share| words.trim().clone_into(text.of(share)));
    }

    pub(super) fn volumes_lines(&self) -> Vec<Line> {
        let line = |(slot, share): (usize, Share)| {
            let (value, hint) = match self.volumes.holder(&share).filter(|_| !share.host.is_empty()) {
                Some((_, true)) => (self.text("volume.mounted").to_owned(), String::new()),
                Some((mount, false)) => (
                    self.text("nfs.localdir_in_use").to_owned(),
                    format!("{} {}", self.text("nfs.localdir_in_use_by"), mount.device),
                ),
                None => Default::default(),
            };
            let name = if share.host.is_empty() { self.text("volume.free").to_owned() } else { title(&share) };
            let hint = if hint.is_empty() { self.text("menu.hint_net_nfs_mount").to_owned() } else { hint };
            let item = MenuItem { value, hint, ..MenuItem::entry(name) };
            (item, Does::Do(Order::Net(NetOrder::Volume(VolumeOrder::Slot(slot)))))
        };
        let shares = self.settings.shares();
        debug_assert_eq!(shares.len(), SHARES);
        let mut lines: Vec<_> = shares.iter().cloned().enumerate().map(line).collect();
        let is_ours = |mount: &&Mount| shares.iter().any(|share| Path::new(&share.local_dir) == mount.point);
        let others = self.volumes.mounts.iter().filter(|mount| !is_ours(mount) && is_of_network(mount));
        let others: Vec<_> = others.collect();
        if !others.is_empty() {
            let name = self.text("nfs.active_shares").to_owned();
            lines.push((MenuItem { name, ..MenuItem::separator() }, Does::Nothing));
        }
        for mount in others {
            let value = mount.point.display().to_string();
            lines.push((MenuItem { value, disabled: true, ..MenuItem::entry(&*mount.device) }, Does::Nothing));
        }
        lines
    }

    pub(super) fn volume_lines(&self) -> Vec<Line> {
        let share = self.share();
        let holder = self.volumes.holder(&share);
        let is_mounted = matches!(holder, Some((_, true)));
        let has_host = !share.host.is_empty();
        let hint = "menu.hint_net_nfs_mount";
        let order = |name, colour, order, active: bool| {
            let (item, does) = self.order_line(name, hint, colour, NetOrder::Volume(order));
            (MenuItem { disabled: !active, ..item }, does)
        };
        // what is mounted has to go by the name it was mounted with
        let text = |text: Text| {
            let item = MenuItem { disabled: is_mounted, ..self.named(text.name(), hint) };
            self.words_line(item, Words::Volume(text))
        };
        let now = if is_mounted {
            order("nfs.umount", Colour::Red, VolumeOrder::Unmount(share.local_dir.clone().into()), true)
        } else {
            order("nfs.mountnow", Colour::Red, VolumeOrder::Mount, has_host && holder.is_none())
        };
        let kinds = self.one_of(&[(0, "nfs.type_nfs"), (1, "nfs.type_cifs")]);
        let mut kind = self.value_line(self.named("nfs.type", hint), Place::VolumeKind, kinds);
        kind.0.disabled = is_mounted;
        let password = Words::Secret(Share::password_key(self.volumes.slot), "nfs.password");
        let mut lines = vec![
            now,
            order("volume.search", Colour::Blue, VolumeOrder::Find, !is_mounted),
            (MenuItem::separator(), Does::Nothing),
            kind,
        ];
        lines.extend([Text::Host, Text::RemoteDir, Text::LocalDir].map(text));
        lines.push(self.value_line(self.named("nfs.automount", hint), Place::VolumeAtStart, self.on_off()));
        lines.extend([Text::Options(0), Text::Options(1)].map(text));
        let mut login = [text(Text::User), (self.named("nfs.password", hint), Does::Write(password))];
        for (item, _) in &mut login {
            item.disabled |= share.kind == ShareKind::Nfs;
        }
        lines.extend(login);
        lines.push((MenuItem::separator(), Does::Nothing));
        lines.push(self.words_line(self.named("nfs.mac", hint), Words::Volume(Text::Mac)));
        lines.push(order("nfs.mac_refresh", Colour::Yellow, VolumeOrder::Mac, has_host));
        lines.push(order("volume.clear", Colour::Green, VolumeOrder::Clear(false), has_host && !is_mounted));
        lines
    }
}

fn is_of_network(mount: &Mount) -> bool {
    ["nfs", "nfs4", "cifs", "smb3"].contains(&mount.kind.as_str())
}
