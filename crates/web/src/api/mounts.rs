//! The drives of the box and the shares of other computers.

use super::{Answer, Call, Fields, Problem, items, json, problem};
use crate::http::Response;
use crate::text::trim;
use crate::tv::{Drive, Mount, NoList, NoMount};
use nn_config::lists::{Share, ShareKind};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Size and free bytes of the file system at a directory.
fn space(dir: &Path) -> Option<(u64, u64)> {
    let fs = rustix::fs::statvfs(dir).ok()?;
    Some((fs.f_blocks * fs.f_frsize, fs.f_bavail * fs.f_frsize))
}

fn add_space(out: &mut Value, dir: &Path) {
    if let Some((size, free)) = space(dir) {
        out["size"] = size.into();
        out["free"] = free.into();
    }
}

fn is_writable(dir: &Path) -> bool {
    rustix::fs::access(dir, rustix::fs::Access::WRITE_OK).is_ok()
}

fn is_mounted(call: &Call, dir: &str) -> bool {
    call.site.tv.mounts().iter().any(|mount| mount.point == Path::new(dir))
}

fn share_json(call: &Call, slot: usize, share: &Share) -> Value {
    let dir = Path::new(&share.local_dir);
    let mounted = is_mounted(call, &share.local_dir);
    let options: Vec<&str> = share.options.iter().map(String::as_str).filter(|text| !text.is_empty()).collect();
    let mut out = json!({
        "nr": slot,
        "type": if share.kind == ShareKind::Cifs { "smb" } else { "nfs" },
        "host": share.host,
        "share": share.remote_dir,
        "local_dir": share.local_dir,
        "automount": share.mount_at_start,
        "username": share.user,
        "has_password": call.site.tv.has_password(slot),
        "options": options.join(","),
        "mounted": mounted,
        "managed": true,
        "writable": mounted && is_writable(dir),
    });
    if mounted {
        add_space(&mut out, dir);
    }
    out
}

/// A share that somebody else mounted, shown as it is.
fn foreign_share_json(mount: &Mount) -> Value {
    let nfs = mount.kind.starts_with("nfs");
    let (host, share) = match (nfs, mount.device.strip_prefix("//")) {
        (true, _) => mount.device.split_once(':').unwrap_or((&mount.device, "")),
        (false, Some(rest)) => rest.split_once('/').unwrap_or((rest, "")),
        _ => ("", ""),
    };
    let mut out = json!({"nr": -1, "type": if nfs { "nfs" } else { "smb" }, "host": host, "share": share,
        "local_dir": mount.point.to_string_lossy(), "mounted": true, "managed": false,
        "writable": is_writable(&mount.point)});
    add_space(&mut out, &mount.point);
    out
}

/// Where a desktop mounts what is plugged in.
fn is_removable(point: &Path) -> bool {
    point.to_str().is_some_and(|point| ["/media/", "/run/media/", "/mnt/"].iter().any(|at| point.starts_with(at)))
}

fn is_network(kind: &str) -> bool {
    ["nfs", "nfs4", "cifs", "smb3"].contains(&kind)
}

/// Where a drive is mounted: below /media if it is there, too.
fn point_of(drive: &Drive) -> Option<&PathBuf> {
    drive.points.iter().find(|point| point.starts_with("/media")).or(drive.points.first())
}

pub fn list(call: &Call) -> Answer {
    let tv = &call.site.tv;
    let root = tv.can_mount();
    let drives = tv.drives().into_iter().filter_map(|drive| {
        let point = point_of(&drive);
        // never the partitions the system runs from
        let is_shown = if root { !drive.is_system } else { point.is_some_and(|point| is_removable(point)) };
        let mut out = json!({
            "name": drive.name,
            "label": drive.label,
            "fs": drive.file_system,
            "mounted": drive.mounted,
            "mount_point": point.map_or("".into(), |point| point.to_string_lossy()),
            "writable": point.is_some_and(|point| is_writable(point)),
        });
        if let Some(point) = point {
            add_space(&mut out, point);
        }
        is_shown.then_some(out)
    });
    let shares: Value = if root {
        let shares = tv.shares().into_iter().enumerate().filter(|(_, share)| !share.host.is_empty());
        shares.map(|(slot, share)| share_json(call, slot, &share)).collect()
    } else {
        tv.mounts().iter().filter(|mount| is_network(&mount.kind)).map(foreign_share_json).collect()
    };
    Ok(json(
        200,
        &json!({"drives": drives.collect::<Value>(), "shares": shares, "can_mount": root,
            "record_dir": tv.record_dir().to_string_lossy(), "timeshift_dir": tv.timeshift_dir().to_string_lossy(),
            "can_list_shares": tv.can_list_shares()}),
    ))
}

fn needs_root(call: &Call) -> Result<(), Problem> {
    match call.site.tv.can_mount() {
        true => Ok(()),
        false => Err(problem(403, "not-permitted", "mounting needs root; mount drives and shares in the desktop")),
    }
}

fn busy_box() -> Problem {
    problem(503, "busy", "the box did not take the change in time")
}

fn wanted_share(call: &Call) -> Result<(usize, Share), Problem> {
    let slot = call.arg().parse().ok().filter(|_| call.arg().len() == 1);
    let share = slot.and_then(|slot: usize| Some((slot, call.site.tv.shares().into_iter().nth(slot)?)));
    let share = share.filter(|(_, share)| !share.host.is_empty());
    share.ok_or_else(|| problem(404, "no-such-share", format!("no share has the number {}", call.arg())))
}

const MEMBERS: [&str; 8] = ["type", "host", "share", "local_dir", "automount", "username", "password", "options"];

/// The share of a request, and its password if that is to change.
fn share_of(body: &Fields) -> Result<(Share, Option<String>), Problem> {
    let (kind, host) = (body.text("type", 8)?, body.text("host", 253)?);
    let (share, local_dir) = (body.text("share", 1024)?, body.text("local_dir", 1024)?);
    let mount_at_start = body.flag("automount", true)?;
    let (user, password) = (body.text("username", 256)?, body.text("password", 256)?);
    let options = body.text("options", 512)?;
    let (host, mut share, local_dir) = (trim(&host), trim(&share), trim(&local_dir));
    let bad = |detail| Err(problem(400, "bad-string", detail));
    let nfs = match kind.as_str() {
        "smb" => false,
        "nfs" => true,
        _ => return Err(problem(400, "not-a-listed-value", "type is smb or nfs")),
    };
    if host.is_empty() || host.contains(['/', '\\', ' ', ',']) {
        return bad("host is a name or an address");
    }
    if nfs && !share.starts_with('/') {
        return bad("an NFS export is a path starting with /");
    }
    if !nfs {
        share = share.trim_start_matches(['/', '\\']);
    }
    if share.is_empty() {
        return bad("share is empty");
    }
    if local_dir.len() < 2 || !local_dir.starts_with('/') || local_dir.contains("..") {
        return bad("local_dir is an absolute path");
    }
    let options = match (options.is_empty(), nfs) {
        (false, _) => options,
        (true, true) => "rw,soft".into(),
        (true, false) => "rw".into(),
    };
    // nobody signs in with a password alone
    let password = if user.is_empty() { Some(String::new()) } else { body.has("password").then_some(password) };
    let share = Share {
        host: host.into(),
        remote_dir: share.into(),
        local_dir: local_dir.into(),
        mount_at_start,
        options: [options, String::new()],
        kind: if nfs { ShareKind::Nfs } else { ShareKind::Cifs },
        user,
        ..Share::empty(0)
    };
    Ok((share, password))
}

/// `old` is the share it takes the place of.
fn store(call: &Call, old: Option<(usize, Share)>) -> Answer {
    let tv = &call.site.tv;
    let body = call.body(&MEMBERS, &["type", "host", "share", "local_dir"])?;
    let (mut share, password) = share_of(&body)?;
    let is_same_dir = old.as_ref().is_some_and(|(_, old)| old.local_dir == share.local_dir);
    if !is_same_dir && is_mounted(call, &share.local_dir) {
        return Err(problem(409, "in-use", format!("{} already holds a mount", share.local_dir)));
    }
    if old.as_ref().is_some_and(|(_, old)| is_mounted(call, &old.local_dir)) {
        return Err(problem(409, "mounted", "unmount the share before changing it"));
    }
    // two requests at a time must not take the same slot
    let _one = call.site.lock_settings();
    let shares = tv.shares();
    let slot = match &old {
        Some((slot, _)) => *slot,
        None => shares
            .iter()
            .position(|share| share.host.is_empty())
            .ok_or_else(|| problem(409, "no-free-entry", format!("all {} shares are in use", shares.len())))?,
    };
    share.mac = shares[slot].mac.clone();
    // a new share does not begin with the password of one that was there
    let password = if old.is_none() { Some(password.unwrap_or_default()) } else { password };
    if !tv.set_share(slot, &share, password.as_deref()) {
        return Err(busy_box());
    }
    Ok(json(if old.is_none() { 201 } else { 200 }, &share_json(call, slot, &share)))
}

pub fn share_new(call: &Call) -> Answer {
    needs_root(call)?;
    store(call, None)
}

pub fn share_set(call: &Call) -> Answer {
    needs_root(call)?;
    store(call, Some(wanted_share(call)?))
}

/// Where the recordings go when the mount that holds them goes away: to the first other drive below /media. Without
/// one that is refused, so the box never records into an empty directory of its own flash.
fn other_place(call: &Call, dir: &Path) -> Result<Option<PathBuf>, Problem> {
    let tv = &call.site.tv;
    if !tv.record_dir().starts_with(dir) && !tv.timeshift_dir().starts_with(dir) {
        return Ok(None);
    }
    let drives = tv.drives();
    let mut points = drives.iter().filter_map(point_of);
    let other = points.find(|point| point.starts_with("/media") && !point.starts_with(dir) && !dir.starts_with(point));
    let other = other.ok_or_else(|| {
        let detail = format!("recordings go to {} and no other drive is mounted to take them", dir.display());
        problem(409, "no-other-drive", detail)
    })?;
    Ok(Some(other.join("movies")))
}

/// A real recording keeps the drive or the share; a timeshift alone is ended.
fn set_free(call: &Call, dir: &Path) -> Result<(), Problem> {
    let tv = &call.site.tv;
    if tv.record_dir().starts_with(dir) || tv.timeshift_dir().starts_with(dir) {
        if tv.is_recording() {
            return Err(problem(409, "busy", format!("a recording writes to {}", dir.display())));
        }
        tv.stop_timeshift();
    }
    Ok(())
}

/// Tells the box the new place of the recordings, and the client if there is one.
fn moved(call: &Call, place: Option<PathBuf>) -> Answer {
    let Some(place) = place else { return Ok(Response::new(204)) };
    if !call.site.tv.set_record_dir(&place) {
        return Err(busy_box());
    }
    Ok(json(200, &json!({"record_dir": call.site.tv.record_dir().to_string_lossy()})))
}

pub fn share_delete(call: &Call) -> Answer {
    needs_root(call)?;
    let (slot, share) = wanted_share(call)?;
    let dir = Path::new(&share.local_dir);
    let place = other_place(call, dir)?;
    if is_mounted(call, &share.local_dir) {
        set_free(call, dir)?;
        if !call.site.tv.unmount(dir) {
            return Err(problem(409, "busy", "the share is still in use and cannot be unmounted"));
        }
    }
    let answer = moved(call, place)?;
    match call.site.tv.set_share(slot, &Share::empty(slot), Some("")) {
        true => Ok(answer),
        false => Err(busy_box()),
    }
}

pub fn share_mount(call: &Call) -> Answer {
    needs_root(call)?;
    let (slot, share) = wanted_share(call)?;
    call.site.tv.mount_share(slot).map_err(|(why, text)| match why {
        NoMount::AlreadyMounted => problem(409, "in-use", text),
        NoMount::NotSupported => problem(501, "not-supported", text),
        NoMount::Timeout => problem(503, "mount-failed", text),
        NoMount::Failed => problem(409, "mount-failed", text),
    })?;
    Ok(json(200, &share_json(call, slot, &share)))
}

pub fn share_unmount(call: &Call) -> Answer {
    needs_root(call)?;
    let (_, share) = wanted_share(call)?;
    if !is_mounted(call, &share.local_dir) {
        return Ok(Response::new(204));
    }
    let dir = Path::new(&share.local_dir);
    let place = other_place(call, dir)?;
    set_free(call, dir)?;
    match call.site.tv.unmount(dir) {
        true => moved(call, place),
        false => Err(problem(409, "busy", "the share is still in use")),
    }
}

fn wanted_drive(call: &Call) -> Result<Drive, Problem> {
    let drive = call.site.tv.drives().into_iter().find(|drive| drive.name == call.arg());
    drive.ok_or_else(|| problem(404, "no-such-drive", format!("no drive is called {}", call.arg())))
}

pub fn drive_mount(call: &Call) -> Answer {
    needs_root(call)?;
    let drive = wanted_drive(call)?;
    match call.site.tv.mount_drive(&drive.name) {
        true => Ok(Response::new(204)),
        false => Err(problem(409, "mount-failed", format!("/dev/{} could not be mounted", drive.name))),
    }
}

pub fn drive_unmount(call: &Call) -> Answer {
    needs_root(call)?;
    let drive = wanted_drive(call)?;
    let Some(point) = point_of(&drive) else { return Ok(Response::new(204)) };
    if !point.starts_with("/media") {
        return Err(problem(409, "not-permitted", format!("the system uses {}", point.display())));
    }
    let place = other_place(call, point)?;
    set_free(call, point)?;
    match call.site.tv.unmount_drive(&drive.name) {
        true => moved(call, place),
        false => Err(problem(409, "busy", "the drive is still in use")),
    }
}

pub fn record_dir(call: &Call) -> Answer {
    let path = call.body(&["path"], &["path"])?.text("path", 1024)?;
    let path: PathBuf = Path::new(trim(&path)).components().collect();
    // only onto a drive or a share that is there now
    let is_good = |mount: &Mount| {
        mount.point != Path::new("/")
            && path.starts_with(&mount.point)
            && (is_removable(&mount.point) || is_network(&mount.kind) || mount.is_known)
            && is_writable(&mount.point)
    };
    let tv = &call.site.tv;
    if path.to_string_lossy().contains("..") || !tv.mounts().iter().any(is_good) {
        return Err(problem(400, "bad-string", "path is not on a mounted, writable drive or share"));
    }
    if tv.is_recording() {
        return Err(problem(409, "busy", "a recording is running"));
    }
    moved(call, Some(path))
}

pub fn scan(call: &Call) -> Answer {
    needs_root(call)?;
    let hosts = call.site.tv.find_hosts().map_err(|text| problem(503, "no-network", text))?;
    let hosts =
        hosts.into_iter().map(|host| json!({"ip": host.address, "name": host.name, "smb": host.smb, "nfs": host.nfs}));
    Ok(json(200, &items(hosts)))
}

pub fn browse(call: &Call) -> Answer {
    needs_root(call)?;
    let body = call.body(&["host", "type", "username", "password"], &["host", "type"])?;
    let (host, kind) = (body.text("host", 253)?, body.text("type", 8)?);
    let (user, password) = (body.text("username", 256)?, body.text("password", 256)?);
    if kind != "smb" && kind != "nfs" {
        return Err(problem(400, "not-a-listed-value", "type is smb or nfs"));
    }
    // it goes to a program, which must not take it for an option
    let host = trim(&host);
    if host.is_empty() || host.starts_with('-') || host.contains(['/', '\\', ' ', ',']) {
        return Err(problem(400, "bad-string", "host is a name or an address"));
    }
    let shares = call.site.tv.list_shares(host, kind == "nfs", &user, &password);
    let shares = shares.map_err(|(why, text)| match why {
        NoList::NeedsLogin => problem(409, "login-needed", text),
        NoList::NotSupported => problem(501, "no-share-list", text),
        NoList::Failed => problem(503, "no-share-list", text),
    })?;
    let shares = shares.into_iter().map(|(name, comment)| json!({"name": name, "comment": comment}));
    Ok(json(200, &items(shares)))
}
