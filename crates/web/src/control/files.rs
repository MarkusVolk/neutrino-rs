//! Directories, films and shares.

use super::out::Out;
use super::{Call, error, number, text};
use crate::http::Response;
use crate::tv::NoMount;
use nn_config::lists::{Share, ShareKind};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

/// So deep are directories looked into; a link cannot lead round in circles, it is not followed.
const DEPTH: usize = 32;

pub fn space(call: &Call) -> Response {
    let out = call.out(false);
    let path = if call.get("path").is_empty() { "/" } else { call.get("path") };
    let Ok(fs) = rustix::fs::statfs(path) else { return out.error("statfs failed") };
    let id = rustix::fs::statvfs(path).map_or(0, |fs| fs.f_fsid);
    let list = [
        ("path", path.into()),
        ("f_type", format!("{:#x}", fs.f_type)),
        ("f_bsize", fs.f_bsize.to_string()),
        ("f_blocks", fs.f_blocks.to_string()),
        ("f_bfree", fs.f_bfree.to_string()),
        ("f_bavail", fs.f_bavail.to_string()),
        ("f_files", fs.f_files.to_string()),
        ("f_ffree", fs.f_ffree.to_string()),
        ("f_fsid", format!("{:#x}, {:#x}", id as u32, (id >> 32) as u32)),
        ("f_namelen", fs.f_namelen.to_string()),
    ];
    let list: String = list.iter().map(|(name, value): &(&str, String)| out.pair(name, value, true)).collect();
    out.result(out.object("statfs", list + &out.pair("f_frsize", fs.f_frsize.to_string(), false), false))
}

/// The directories of films the parameters ask for.
fn wanted(call: &Call) -> Vec<PathBuf> {
    let (dir, tv) = (call.get("dir"), &call.site.tv);
    let mut dirs = if ["moviedir", "allmoviedirs"].contains(&dir) { tv.movie_dirs() } else { Vec::new() };
    if ["recordingdir", "allmoviedirs"].contains(&dir) {
        dirs.push(tv.record_dir());
    }
    dirs
}

/// Files and directories; hidden directories are left out.
fn read(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_file() => files.push(entry.path()),
            Ok(kind) if kind.is_dir() && !entry.file_name().as_encoded_bytes().starts_with(b".") => {
                dirs.push(entry.path());
            }
            _ => {}
        }
    }
    (files, dirs)
}

fn dirs_below(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if depth > 0 {
        for dir in read(dir).1 {
            found.push(dir.clone());
            dirs_below(&dir, depth - 1, found);
        }
    }
}

pub fn dirs(call: &Call) -> Response {
    let out = call.out(true);
    let mut dirs = Vec::new();
    for dir in wanted(call) {
        dirs.push(dir.clone());
        if call.get("subdirs") == "true" {
            dirs_below(&dir, DEPTH, &mut dirs);
        }
    }
    let items = dirs.iter().map(|dir| out.pair("dir", out.value(&dir.to_string_lossy()), false));
    out.result(out.array("dirs", out.items("item", items), false))
}

/// On a drive or a share, or where the recordings are.
fn is_open(call: &Call, dir: &Path) -> bool {
    let Ok(real) = dir.canonicalize() else { return false };
    let records = call.site.tv.record_dir().canonicalize();
    real.starts_with("/media") || real.starts_with("/mnt") || records.is_ok_and(|records| real.starts_with(records))
}

fn films_in(out: Out, dir: &Path, depth: usize, found: &mut Vec<String>) {
    let (files, dirs) = read(dir);
    for file in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let size = fs::metadata(&file).map_or(0, |about| about.len());
        found.push(
            out.pair("title", out.value(&name), true)
                + &out.pair("path", out.value(&file.to_string_lossy()), true)
                + &out.pair("size", size.to_string(), false),
        );
    }
    if depth > 0 {
        dirs.iter().for_each(|dir| films_in(out, dir, depth - 1, found));
    }
}

pub fn movies(call: &Call) -> Response {
    let out = call.out(false);
    let depth = if call.get("subdirs") == "false" { 0 } else { DEPTH };
    let mut dirs = wanted(call);
    let dir = Path::new(call.get("dir"));
    if dir.is_absolute() && is_open(call, dir) {
        dirs.push(dir.into());
    }
    let mut found = Vec::new();
    dirs.iter().for_each(|dir| films_in(out, dir, depth, &mut found));
    out.result(out.array("movies", out.items("item", found), false))
}

pub fn shares(call: &Call) -> Response {
    let tv = &call.site.tv;
    let shares = tv.shares();
    let action = call.get("action");
    if action.is_empty() {
        let mounts = tv.mounts();
        let mut out = String::new();
        for (slot, share) in shares.iter().enumerate() {
            let is_mounted = !share.host.is_empty() && mounts.iter().any(|m| m.point == Path::new(&share.local_dir));
            let _ = writeln!(
                out,
                "{slot}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                if share.kind == ShareKind::Cifs { "cifs" } else { "nfs" },
                share.host,
                share.remote_dir,
                share.local_dir,
                u8::from(share.mount_at_start),
                u8::from(is_mounted),
                share.user,
                share.options[0],
                share.options[1],
                share.mac
            );
        }
        return text(out);
    }
    let slot = Some(call.get("nr")).filter(|nr| !nr.is_empty()).and_then(|nr| usize::try_from(number(nr)).ok());
    let Some((slot, share)) = slot.and_then(|slot| Some((slot, shares.get(slot)?))) else { return error() };
    text(match action {
        "set" => return set_share(call, slot),
        "mount" if share.host.is_empty() || share.local_dir.is_empty() => {
            "The entry has no server or no local directory.\n"
        }
        "mount" => match tv.mount_share(slot) {
            Ok(()) => "ok\n",
            Err((NoMount::AlreadyMounted, _)) => "Already mounted.\n",
            Err((NoMount::NotSupported, _)) => "This system cannot mount that type of share.\n",
            Err((NoMount::Timeout, _)) => "The server did not answer in time.\n",
            Err((NoMount::Failed, _)) => "Mounting failed. Check server, share, user and password.\n",
        },
        "umount" if tv.unmount(Path::new(&share.local_dir)) => "ok\n",
        "umount" => "Unmounting failed. Is the share still in use?\n",
        _ => return error(),
    })
}

fn set_share(call: &Call, slot: usize) -> Response {
    let names = ["ip", "dir", "local_dir", "username", "options1", "options2", "mac", "password", "type", "automount"];
    if names.iter().any(|name| call.get(name).chars().any(|c| c.is_ascii_control())) {
        return error();
    }
    let value = |name| call.get(name).to_owned();
    let share = Share {
        host: value("ip"),
        mac: value("mac"),
        remote_dir: value("dir"),
        local_dir: value("local_dir"),
        mount_at_start: number(call.get("automount")) != 0,
        options: [value("options1"), value("options2")],
        kind: if call.get("type") == "cifs" { ShareKind::Cifs } else { ShareKind::Nfs },
        user: value("username"),
    };
    // it stays without a new one, but not without a name
    let password = Some(call.get("password")).filter(|password| !password.is_empty() || share.user.is_empty());
    let _one = call.site.lock_settings();
    if call.site.tv.set_share(slot, &share, password) { text("ok\n") } else { error() }
}
