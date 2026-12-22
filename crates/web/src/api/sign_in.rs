//! Signing in with the password, and pairing with the TV.

use super::{Answer, Call, Problem, items, json, problem};
use crate::access::{Level, NoSignIn, Session, device_cookie, no_session_cookie, session_cookie};
use crate::http::Response;
use crate::pairing;
use crate::pairing::Device;
use serde_json::{Value, json};

fn state(call: &Call, session: Option<&Session>, device: Option<(&Device, &str)>) -> Value {
    let (site, granted) = (call.site, call.level());
    let level = match (session, device) {
        (Some(_), _) => Level::System,
        (None, Some(_)) => granted.max(Level::Write),
        _ => granted,
    };
    let csrf = match (session, device) {
        (Some(session), _) => session.csrf.clone(),
        (None, Some((_, token))) => pairing::csrf_of(token),
        _ => String::new(),
    };
    json!({
        "authenticated": session.is_some(),
        "level": level.name(),
        "user": session.map_or("", |session| &session.user),
        "device": device.map_or("", |(device, _)| &device.name),
        "secure": call.request.secure,
        "https_port": site.ports().https,
        "http_port": site.ports().http,
        "language": site.tv.language(),
        "csrf": csrf,
        "csrf_header": "X-CSRF-Token",
        "expires_in": session.map_or(0, |session| site.access.time_left(session)),
    })
}

fn refusal(why: NoSignIn) -> Problem {
    match why {
        NoSignIn::Off => problem(
            401,
            "authentication-off",
            "signing in needs mod_auth.authenticate in nhttpd.conf; the API is open to the home network",
        ),
        NoSignIn::NoPassword => problem(401, "no-password", "no password is set for the web interface"),
        NoSignIn::Wait(seconds) => problem(429, "too-many-attempts", "too many wrong sign-ins; try again later")
            .with("Retry-After", seconds.to_string()),
        NoSignIn::Wrong => problem(401, "not-permitted", "the name and the password do not go together")
            .with("WWW-Authenticate", "Bearer"),
        NoSignIn::Failed => problem(500, "session-not-opened", "no random numbers for a session"),
    }
}

pub fn login(call: &Call) -> Answer {
    let access = &call.site.access;
    access.may_sign_in().map_err(refusal)?;
    let body = call.body(&["user", "password"], &["user", "password"])?;
    let (user, password) = (body.text("user", 256)?, body.text("password", 512)?);
    let (token, session) = access.sign_in(call.request.client, &user, &password).map_err(refusal)?;
    let cookie = session_cookie(&token, call.request.secure);
    Ok(json(200, &state(call, Some(&session), None)).with("Set-Cookie", cookie))
}

pub fn session(call: &Call) -> Answer {
    let access = &call.site.access;
    if let Some(session) = access.session(call.request) {
        return Ok(json(200, &state(call, Some(&session), None)));
    }
    Ok(match access.device(call.request) {
        // the cookie starts its lifetime anew
        Some((device, token)) => {
            json(200, &state(call, None, Some((&device, &token)))).with("Set-Cookie", device_cookie(&token))
        }
        None => json(200, &state(call, None, None)),
    })
}

pub fn logout(call: &Call) -> Answer {
    call.site.access.sign_out(call.request);
    Ok(Response::new(204).with("Set-Cookie", no_session_cookie()))
}

/// The token of a device would lie open on the network otherwise.
fn needs_https(call: &Call) -> Result<(), Problem> {
    match call.request.secure {
        true => Ok(()),
        false => Err(problem(403, "needs-https", "pairing works over HTTPS only")),
    }
}

fn paired(call: &Call, token: Option<&str>) -> Answer {
    let known = token.and_then(|token| Some((call.site.access.pairing.device_of(token)?, token)));
    let (device, token) = known.ok_or_else(|| problem(500, "not-stored", "the box could not keep the device"))?;
    Ok(json(200, &state(call, None, Some((&device, token)))).with("Set-Cookie", device_cookie(token)))
}

/// With the one-time code of the address the TV shows.
pub fn pair(call: &Call) -> Answer {
    needs_https(call)?;
    let body = call.body(&["code", "name"], &["code"])?;
    let (code, name) = (body.text("code", 64)?, body.text("name", 64)?);
    let pairing = &call.site.access.pairing;
    if !pairing.take_code(&code) {
        let detail = "the code is wrong or no longer valid; show a new one on the TV";
        return Err(problem(403, "bad-code", detail));
    }
    paired(call, pairing.add(&name).as_deref())
}

/// Asks on the TV, where OK allows it.
pub fn pair_request(call: &Call) -> Answer {
    needs_https(call)?;
    let name = call.body(&["name"], &[])?.text("name", 64)?;
    let asked = call.site.access.pairing.ask(&name, call.request.client, &*call.site.tv);
    let (id, digits) = asked.ok_or_else(|| {
        problem(429, "busy", "the TV is asking already or was just told no; try again in a little while")
            .with("Retry-After", "30")
    })?;
    Ok(json(202, &json!({"id": id, "digits": digits})))
}

pub fn pair_wait(call: &Call) -> Answer {
    needs_https(call)?;
    match call.site.access.pairing.answer(call.arg()) {
        pairing::Answer::Pending => Ok(json(202, &json!({"state": "pending"}))),
        pairing::Answer::Allowed(token) => paired(call, Some(&token)),
        pairing::Answer::Refused => Err(problem(403, "refused", "the box was not told yes")),
        pairing::Answer::Unknown => Err(problem(404, "no-such-request", "no such request")),
    }
}

/// A device ends its own pairing.
pub fn pair_forget(call: &Call) -> Answer {
    let device = call.site.access.device(call.request);
    let (device, _) = device.ok_or_else(|| problem(403, "not-paired", "this browser is not paired"))?;
    call.site.access.pairing.remove(&device.id);
    Ok(Response::new(204).with("Set-Cookie", device_cookie("")))
}

pub fn devices(call: &Call) -> Answer {
    let list = call.site.access.pairing.devices().into_iter().map(|device| {
        json!({"id": device.id, "name": device.name, "created": device.created, "last_used": device.last_used})
    });
    Ok(json(200, &items(list)))
}

pub fn device_delete(call: &Call) -> Answer {
    match call.site.access.pairing.remove(call.arg()) {
        true => Ok(Response::new(204)),
        false => Err(problem(404, "no-such-device", "no such device")),
    }
}

/// The certificate of the authority of the box, for a phone to trust.
pub fn authority(call: &Call) -> Answer {
    let pem = call.site.certificates.authority();
    let pem = pem.ok_or_else(|| problem(404, "no-certificate", "HTTPS has not made its certificate yet"))?;
    let name = "attachment; filename=\"neutrino-ca.crt\"";
    Ok(Response::new(200)
        .with("Content-Type", "application/x-x509-ca-cert")
        .with("Content-Disposition", name)
        .body(pem))
}
