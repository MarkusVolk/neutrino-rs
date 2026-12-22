//! What runs on the box, its remote control and its sound.

use super::{Call, did, error, hex, number, ok, text};
use crate::api::found_file;
use crate::http::{Response, SERVER};
use crate::keys::code;
use crate::tv::{Message, Mode, Power, Shot};
use nn_dvb::ChannelId;
use std::fmt::Write;
use std::fs;
use std::thread::sleep;
use std::time::Duration;

pub fn mode(call: &Call) -> Response {
    let out = call.out(false);
    let mode = call.site.tv.mode();
    // the box is in one of the two also while something else runs
    let (name, mode) = match call.has_word("channelsmode") && call.get("channelsmode") != "false" {
        true => ("channelsmode", if call.site.tv.is_radio() { "radio" } else { "tv" }),
        false => ("mode", mode.name()),
    };
    match out.format {
        super::Format::Plain => out.result(mode.into()),
        _ => out.result(out.object("getmode", out.pair(name, mode, false), false)),
    }
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Tv => "tv",
            Self::Radio => "radio",
            Self::WebTv => "webtv",
            Self::WebRadio => "webradio",
            Self::Standby => "standby",
            Self::Playback => "ts",
            Self::Audio => "audio",
            Self::Pictures => "pic",
            Self::Upnp => "upnp",
            Self::AvInput => "avinput",
        }
    }
}

pub fn set_mode(call: &Call) -> Response {
    let tv = &call.site.tv;
    if call.params.is_empty() {
        return error();
    }
    match (call.first(), call.get("record")) {
        ("status", _) => return text(if tv.is_recording() { "on\n" } else { "off\n" }),
        (mode @ ("radio" | "tv"), _) => {
            if !tv.set_mode(mode == "radio") {
                return error();
            }
            // clients read the lists of the new mode right after the answer
            if tv.mode() != Mode::Standby {
                sleep(call.site.mode_time);
            }
        }
        (_, what @ ("start" | "stop")) => return did(tv.record(what == "start")),
        _ => {}
    }
    ok()
}

pub fn zap(call: &Call) -> Response {
    let tv = &call.site.tv;
    let current = tv.current().unwrap_or(ChannelId(0));
    if call.params.is_empty() {
        return text(format!("{current}\n"));
    }
    let digit = |on| text(if on { "1" } else { "0" });
    match call.first() {
        "getpids" => {
            let pids = tv.pids();
            return text(format!("{}\n{}\n", pids.video, pids.audio.first().map_or(0, |track| track.pid)));
        }
        "getallpids" => return all_pids(call),
        "stopplayback" => {
            if tv.is_decoding() {
                return did(tv.set_decoding(false) && tv.set_guide_read(false));
            }
        }
        "startplayback" => {
            if !tv.is_decoding() {
                return did(tv.set_decoding(true) && tv.set_guide_read(true));
            }
        }
        "statusplayback" => return digit(tv.is_decoding()),
        "stopsectionsd" => return did(tv.set_guide_read(false)),
        "startsectionsd" => return did(tv.set_guide_read(true)),
        "statussectionsd" => return digit(tv.is_guide_read()),
        "getallsubchannels" => {
            return text(tv.sub_channels().iter().map(|(id, name)| format!("{id} {name}\n")).collect::<String>());
        }
        _ if !call.get("subchannel").is_empty() => {
            if tv.sub_channels().is_empty() {
                return error();
            }
            if let Some((id, _)) = hex(call.get("subchannel")) {
                return did(tv.zap_sub(ChannelId(id)));
            }
        }
        _ if !call.get("name").is_empty() => match by_name(call, call.get("name")) {
            Some(id) => zap_to(call, id),
            None => return error(),
        },
        // a wrong id is no error here
        id => {
            if let Some((id, _)) = hex(id) {
                zap_to(call, ChannelId(id));
            }
        }
    }
    ok()
}

fn zap_to(call: &Call, id: ChannelId) {
    if call.site.tv.channels().get(id).is_some() {
        call.site.tv.zap(id);
    }
}

/// The first one there of some names with commas between.
pub fn by_name(call: &Call, names: &str) -> Option<ChannelId> {
    let channels = call.site.tv.channels();
    let find = |name: &str| channels.all.values().find(|channel| channel.display_name().eq_ignore_ascii_case(name));
    names.split(',').find_map(find).map(|channel| channel.id)
}

fn all_pids(call: &Call) -> Response {
    let pids = call.site.tv.pids();
    let mut out = format!("{:05}\n", pids.video);
    let named: Vec<_> = pids.audio.iter().filter(|track| track.component.is_some()).collect();
    // the guide names all or none
    let tracks = if named.is_empty() { pids.audio.iter().collect() } else { named };
    for track in tracks {
        let _ = match track.component.as_deref().filter(|name| !name.is_empty()) {
            Some(name) => {
                let sign = name.chars().next().filter(|c| !c.is_ascii_alphanumeric());
                writeln!(out, "{:05} {}", track.pid, &name[sign.map_or(0, char::len_utf8)..])
            }
            None => {
                let kind = if track.ac3 { " (AC3)" } else { &track.language };
                writeln!(out, "{:05} {} {kind}", track.pid, track.language)
            }
        };
    }
    if pids.audio.is_empty() {
        out.push_str("0\n");
    }
    for (pid, name) in [(pids.teletext, "vtxt"), (pids.pmt, "pmt"), (pids.pcr, "pcr")] {
        if pid != 0 {
            let _ = writeln!(out, "{pid:05} {name}");
        }
    }
    text(out)
}

pub fn signal(call: &Call) -> Response {
    let Some(signal) = call.site.tv.signal() else { return error() };
    let mut out = String::new();
    for (name, title, value) in
        [("sig", "SIG", signal.strength), ("snr", "SNR", signal.quality), ("ber", "BER", signal.errors)]
    {
        if call.first().is_empty() {
            let _ = writeln!(out, "{title}: {value:3}");
        } else if call.first() == name {
            let _ = writeln!(out, "{value:3}");
        }
    }
    text(out)
}

pub fn standby(call: &Call) -> Response {
    let tv = &call.site.tv;
    if call.params.is_empty() {
        return text(if tv.mode() == Mode::Standby { "on\n" } else { "off\n" });
    }
    let cec = call.get("cec") != "off";
    match call.first() {
        "on" => did(tv.standby(true, cec)),
        "off" => did(tv.standby(false, cec)),
        _ => error(),
    }
}

pub fn power(call: &Call) -> Response {
    if !call.params.is_empty() {
        return error();
    }
    did(call.site.tv.power(match call.name {
        "shutdown" => Power::Shutdown,
        "reboot" => Power::Reboot,
        _ => Power::Restart,
    }))
}

pub fn date(call: &Call) -> Response {
    if !call.params.is_empty() {
        return error();
    }
    let surroundings = call.site.access.surroundings();
    let now = surroundings.local(surroundings.now());
    text(format!("{:02}.{:02}.{:04}\n", now.day, now.month, now.year))
}

pub fn time(call: &Call) -> Response {
    let surroundings = call.site.access.surroundings();
    let (seconds, now) = (surroundings.now(), surroundings.local(surroundings.now()));
    match call.first() {
        "rawtime" => text(format!("{seconds}\n")),
        _ if call.params.is_empty() => text(format!("{:02}:{:02}:{:02}\n", now.hour, now.minute, now.second)),
        _ => error(),
    }
}

pub fn info(call: &Call) -> Response {
    let tv = &call.site.tv;
    if call.params.is_empty() {
        return text(concat!("Neutrino ", env!("CARGO_PKG_VERSION"), "\n"));
    }
    match call.first() {
        "streaminfo" => {
            let picture = tv.picture();
            let size = format!("{}x{}", picture.width, picture.height);
            text(format!("{size}\n{}\n{}\n{}\n", picture.format, picture.rate, tv.sound()))
        }
        "version" => version(call),
        "httpdversion" => text("3"),
        "nhttpd_version" => {
            let version = SERVER.split([' ', '/']).nth(1).unwrap_or_default();
            text(format!("{version}\n"))
        }
        "hwinfo" => {
            let (model, mac) = (tv.model(), tv.mac_address().to_ascii_lowercase());
            text(format!("{} {} ({})\nMAC:{mac}\n", model.vendor, model.name, model.chipset))
        }
        _ => error(),
    }
}

pub fn box_info(call: &Call) -> Response {
    let model = call.site.tv.model();
    text(format!("vendor={}\nboxname={}\nboxarch={}\n", model.vendor, model.name, model.chipset))
}

pub fn os_info(call: &Call) -> Response {
    let file = fs::read_to_string(call.site.root.join("etc/os-release")).unwrap_or_default();
    let lines: String = file.lines().filter(|line| !line.is_empty()).map(|line| format!("{line}\n")).collect();
    if lines.is_empty() { error() } else { text(lines) }
}

pub fn version(call: &Call) -> Response {
    let files = ["etc/image-version", ".version"];
    let file = files.iter().find_map(|name| found_file(&call.site.root.join(name), "text/plain"));
    file.unwrap_or_else(|| super::plain(404, "text/html"))
}

pub fn reload(call: &Call) -> Response {
    let tv = &call.site.tv;
    did(match call.name {
        "reloadsetup" => tv.reload_settings(),
        "reloadplugins" => tv.reload_plugins(),
        _ => tv.reload_channels(!call.get("hardreload").is_empty()),
    })
}

/// Leaves the picture in a file, which this server does not hand out.
pub fn screenshot(call: &Call) -> Response {
    let name = call.get("name");
    let is_good = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    let name = if (1..=64).contains(&name.len()) && name.bytes().all(is_good) { name } else { "screenshot" };
    let jpeg = call.get("format") == "jpg";
    let shot = Shot { osd: call.get("osd") != "0", video: call.get("video") != "0", crop: false, jpeg };
    let Ok(picture) = call.site.tv.screenshot(shot) else { return error() };
    let file = call.site.root.join(format!("tmp/{name}.{}", if jpeg { "jpg" } else { "png" }));
    match nn_config::write(&file, &picture, 0o600) {
        Ok(()) => ok(),
        Err(_) => error(),
    }
}

pub fn volume(call: &Call) -> Response {
    let tv = &call.site.tv;
    if call.params.is_empty() {
        return text(tv.volume().to_string());
    }
    match call.first() {
        "mute" => tv.set_muted(true),
        "unmute" => tv.set_muted(false),
        "status" => return text(if tv.is_muted() { "1" } else { "0" }),
        percent => match percent.parse() {
            Ok(percent @ 0..=100) => tv.set_volume(percent),
            _ => return error(),
        },
    }
    ok()
}

pub fn message(call: &Call) -> Response {
    let (popup, note) = (call.get("popup"), call.get("nmsg"));
    let words = if popup.is_empty() { note } else { popup };
    if words.is_empty() {
        return error();
    }
    call.site.tv.message(Message {
        text: words.into(),
        popup: !popup.is_empty(),
        timeout: number(call.get("timeout")).clamp(0, 3600) as u32,
        silent: call.get("nobutton") == "1",
    });
    ok()
}

pub fn remote_control(call: &Call) -> Response {
    let tv = &call.site.tv;
    let is_locked = tv.is_locked();
    match call.first() {
        _ if call.params.is_empty() => return text(if is_locked { "off\n" } else { "on\n" }),
        "status" => return text(if is_locked { "off\n" } else { "on\n" }),
        what @ ("lock" | "unlock") => {
            if is_locked != (what == "lock") {
                return did(tv.set_locked(!is_locked));
            }
        }
        _ => return error(),
    }
    ok()
}

pub fn key(call: &Call) -> Response {
    match code(call.first()).map(|key| call.site.tv.press(key)) {
        Some(Ok(())) => ok(),
        _ => error(),
    }
}

pub fn plugin(call: &Call) -> Response {
    let name = call.get("name");
    if name.is_empty() {
        return error();
    }
    did(call.site.tv.start_plugin(name))
}

pub fn wake(call: &Call) -> Response {
    let mac = if call.first().is_empty() { call.get("mac") } else { call.first() };
    // it is `mac` where the address comes by that name
    let mac = if mac == "mac" { call.get("mac") } else { mac };
    let digits = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit());
    let is_good = mac.split([':', '-']).count() == 6 && mac.split([':', '-']).all(digits);
    if is_good && call.site.tv.wake(mac) { ok() } else { error() }
}

pub fn format(call: &Call) -> Response {
    text(call.site.tv.picture().format)
}

pub fn set_format(call: &Call) -> Response {
    match call.first() {
        "" | "status" => format(call),
        name if ["automatic", "4:3", "14:9", "16:9", "20:9"].contains(&name) && call.site.tv.set_format(name) => ok(),
        _ => error(),
    }
}

pub fn sound(call: &Call) -> Response {
    text(if ["", "info"].contains(&call.first()) { call.site.tv.sound() } else { String::new() })
}

const SYSTEMS: [(u16, &str); 13] = [
    (0x0600, "Irdeto"),
    (0x1700, "Betacrypt"),
    (0x0100, "Seca"),
    (0x0500, "Viaccess"),
    (0x1800, "Nagra"),
    (0x0b00, "Conax"),
    (0x0d00, "Cryptoworks"),
    (0x0900, "Videoguard"),
    (0x2600, "Biss"),
    (0x4a00, "DreCrypt"),
    (0x0e00, "PowerVU"),
    (0x1000, "Tandberg"),
    (0x5600, "Verimatrix"),
];

pub fn crypt(call: &Call) -> Response {
    let mut out = String::new();
    if ["", "info"].contains(&call.first()) {
        let mut ids = call.site.tv.ca_systems();
        ids.sort_unstable();
        for (system, name) in SYSTEMS {
            for id in ids.iter().filter(|id| *id & 0xff00 == system) {
                let _ = writeln!(out, "{name}:{id:x}");
            }
        }
    }
    text(out)
}

/// How long a change of the mode takes.
pub const MODE_TIME: Duration = Duration::from_secs(1);
