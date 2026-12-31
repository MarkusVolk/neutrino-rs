//! The box itself, its remote control and its screen.

use super::{Answer, Call, items, json, problem};
use crate::http::Response;
use crate::keys::{KEYS, code};
use crate::text::trim;
use crate::tv::{Message, Mode, NoScreen, Power, Shot};
use serde_json::{Value, json};
use std::sync::TryLockError;

pub fn info(call: &Call) -> Answer {
    let model = call.site.tv.model();
    let surroundings = call.site.access.surroundings();
    let system = surroundings.system();
    Ok(json(
        200,
        &json!({
            "vendor": model.vendor,
            "model": model.name,
            "chipset": model.chipset,
            "image_version": system.image_version,
            "kernel": system.kernel,
            "hostname": surroundings.host_name(),
            "uptime": system.uptime,
            "memory_total": system.memory_total,
            "memory_free": system.memory_free,
            "root_total": system.root_total,
            "root_free": system.root_free,
            "api_doc": false,
            "mcp": call.site.tv.assistant().enabled,
            "api": {"major": 1, "minor": 0},
        }),
    ))
}

fn done(is_done: bool) -> Answer {
    match is_done {
        true => Ok(Response::new(202)),
        false => Err(problem(501, "not-possible", "this box cannot do that")),
    }
}

pub fn standby(call: &Call) -> Answer {
    Ok(json(200, &json!({"on": call.site.tv.mode() == Mode::Standby})))
}

pub fn set_standby(call: &Call) -> Answer {
    let body = call.body(&["on", "cec"], &["on"])?;
    let (on, cec) = (body.flag("on", false)?, body.flag("cec", true)?);
    done(call.site.tv.standby(on, cec))
}

pub fn message(call: &Call) -> Answer {
    let body = call.body(&["text", "popup", "timeout"], &["text"])?;
    let text = body.text("text", 1024)?;
    let (popup, timeout) = (body.flag("popup", false)?, body.int("timeout")?);
    if trim(&text).is_empty() {
        return Err(problem(400, "bad-string", "text is empty"));
    }
    if !(0..=3600).contains(&timeout) {
        return Err(problem(400, "out-of-range", "timeout is not between 0 and 3600 seconds"));
    }
    call.site.tv.message(Message { text, popup, timeout: timeout as u32, silent: false });
    Ok(Response::new(202))
}

pub fn power(call: &Call) -> Answer {
    let action = call.body(&["action"], &["action"])?.text("action", 16)?;
    done(call.site.tv.power(match action.as_str() {
        "restart" => Power::Restart,
        "reboot" => Power::Reboot,
        "shutdown" => Power::Shutdown,
        _ => return Err(problem(400, "bad-string", "action is not restart, reboot or shutdown")),
    }))
}

pub fn keys(_: &Call) -> Answer {
    Ok(json(200, &items(KEYS.iter().map(|(name, _)| Value::from(*name)))))
}

/// The drawing of the remote control in the web interface, for other clients to show the same one.
pub fn layout(call: &Call) -> Answer {
    let text = std::fs::read(call.site.own_file("remote-layout.json"));
    let text = text.map_err(|_| problem(404, "no-layout", "the web interface is not installed"))?;
    Ok(Response::new(200).with("Content-Type", "application/json").body(text))
}

pub fn key(call: &Call) -> Answer {
    let name = call.body(&["name"], &["name"])?.text("name", 32)?;
    let code = code(&name).ok_or_else(|| problem(400, "no-such-key", "no key with that name"))?;
    call.site.tv.press(code).map(|()| Response::new(202)).map_err(|why| match why {
        NoScreen::ForTheViewer => problem(403, "screen-for-the-viewer", "a question for the viewer at the TV is open"),
        NoScreen::Impossible => problem(501, "no-remote-input", "the box takes no keys from here"),
    })
}

pub fn screenshot(call: &Call) -> Answer {
    let (osd, video) = (call.query_flag("osd", true)?, call.query_flag("video", true)?);
    let crop = call.query_flag("crop", false)?;
    let jpeg = match call.query("format") {
        None | Some("png") => false,
        Some("jpeg") => true,
        _ => return Err(problem(400, "not-a-listed-value", "format is png or jpeg")),
    };
    // a capture takes seconds and much memory
    let _one = match call.site.capture.try_lock() {
        Err(TryLockError::WouldBlock) => {
            return Err(problem(409, "screen-not-captured", "a capture is already running"));
        }
        lock => lock,
    };
    let picture = call.site.tv.screenshot(Shot { osd, video, crop, jpeg }).map_err(|why| match why {
        NoScreen::ForTheViewer => {
            problem(403, "screen-for-the-viewer", "a question for the viewer or a secret is on the screen")
        }
        NoScreen::Impossible => problem(501, "screen-not-captured", "the screen could not be captured"),
    })?;
    let answer = Response::new(200).with("Content-Type", if jpeg { "image/jpeg" } else { "image/png" });
    let answer = if call.site.tv.has_page() { answer.with("X-Application", "open") } else { answer };
    Ok(answer.body(picture))
}

/// The colours of the OSD, which the web pages take for themselves.
pub fn theme(call: &Call) -> Answer {
    let theme = call.site.tv.theme();
    let hex = |crate::tv::Colour(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}");
    Ok(json(
        200,
        &json!({"accent": hex(theme.accent), "accent_text": hex(theme.accent_text), "second": hex(theme.second), "rounded": theme.rounded,
            "language": call.site.tv.language()}),
    ))
}

/// The texts of the web interface in the language of the OSD.
pub fn texts(call: &Call) -> Answer {
    let tv = &call.site.tv;
    Ok(json(200, &json!({"language": tv.language(), "texts": tv.texts("web.")})))
}
