//! The timers of other boxes at home. They are asked the way the old program asks them, so that both kinds of boxes
//! understand each other.

use crate::network::Hidden;
use crate::webchannels::curl;
use nn_config::lists::RemoteBox;
use nn_dvb::ChannelId;
use nn_timer::{Repeat, Timer};
use serde_json::Value;
use std::io::{Error, Result, Write};
use std::process::Stdio;

/// Seconds. A box that is off does not answer at all.
const PATIENCE: u32 = 4;
const RECORDING: &str = "5";

/// A box, by its place in the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub slot: usize,
    pub of: RemoteBox,
    /// First the key of the secret; the main loop puts the password in its place.
    pub password: Hidden,
}

/// A recording another box is going to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    pub slot: usize,
    pub id: u32,
    pub alarm: i64,
    pub stop: i64,
    pub start: i64,
    /// How much earlier and later it records than the programme is on.
    pub margins: (i64, i64),
    pub repeat: Repeat,
    pub count: u32,
    pub channel: ChannelId,
    pub channel_name: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Look(Vec<Login>),
    /// The timer of this box with its margins.
    Send(Login, Box<Timer>, (i64, i64)),
    Remove(Login, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    NoAnswer,
    NoChannel,
}

#[derive(Debug, PartialEq, Eq)]
pub enum News {
    /// What the box in this place has; None if it does not answer.
    Has(usize, Option<Vec<Other>>),
    /// The timer with this id is there now.
    Sent(u32, std::result::Result<(), Why>),
    Removed(bool),
}

fn ask(login: &Login, what: &str) -> Result<String> {
    let RemoteBox { address, port, user, .. } = &login.of;
    let mut command = curl(&format!("http://{address}:{port}/control/{what}"), PATIENCE, "4M");
    // others on this computer can read the command, but not this
    command.args(["-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    if let Some(mut input) = child.stdin.take()
        && !user.is_empty()
    {
        let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], "");
        let _ = writeln!(input, "user = \"{}:{}\"", quoted(user), quoted(&login.password.0));
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(Error::other(String::from_utf8_lossy(&output.stderr).trim_end().to_owned()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// All numbers are texts there, too.
fn number(value: &Value) -> i64 {
    value.as_str().and_then(|text| text.trim_end_matches('x').parse().ok()).or(value.as_i64()).unwrap_or(0)
}

fn read(slot: usize, answer: &str) -> Option<Vec<Other>> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let all = &answer["data"]["timer"][0];
    let margins = (number(&all["config"]["pre_delay"]), number(&all["config"]["post_delay"]));
    let other = |timer: &Value| {
        let time = |name: &str| number(&timer[name][0]["digits"]);
        let text = |name: &str| timer[name].as_str().unwrap_or_default().to_owned();
        let repeat = match (number(&timer["repeat"]["number"]), timer["repeat"]["weekdays"].as_str()) {
            (0x100.., Some(days)) => Repeat::from_weekdays(days),
            (number, _) => Repeat::from_number(number),
        };
        Some(Other {
            slot,
            id: u32::try_from(number(&timer["id"])).ok()?,
            alarm: time("alarm"),
            stop: time("stop"),
            start: time("start"),
            margins,
            repeat,
            count: u32::try_from(number(&timer["repeat"]["count"])).unwrap_or(0),
            channel: ChannelId(u64::from_str_radix(&text("channel_id"), 16).ok()?),
            channel_name: text("channel_name"),
            title: text("title"),
        })
    };
    let list = all["timer_list"].as_array()?.iter();
    Some(list.filter(|timer| timer["type_number"] == RECORDING).filter_map(other).collect())
}

/// The question that sets a timer there. That box adds its own margins to a time without ours.
fn question(timer: &Timer, margins: (i64, i64)) -> Option<String> {
    let target = timer.recording()?;
    let (lead, lag) = if target.margins { margins } else { (0, 0) };
    let mut what = format!(
        "timer?action=new&alarm={}&stop={}&start={}&channel_id={}&aj={}&rs={}",
        timer.alarm + lead,
        timer.stop - lag,
        target.epg_start,
        target.channel,
        if target.adjust { "on" } else { "off" },
        if target.margins { "on" } else { "off" },
    );
    if timer.repeat != Repeat::Once {
        what += &format!("&rep={}&repcount={}", timer.repeat.number(), timer.count);
    }
    if let Repeat::Weekdays(_) = timer.repeat {
        what += &format!("&wd={}", timer.repeat.weekdays());
    }
    Some(what)
}

pub fn send(login: &Login, timer: &Timer, margins: (i64, i64)) -> std::result::Result<(), Why> {
    let target = timer.recording().ok_or(Why::NoChannel)?;
    let no_answer = |e: Error| {
        eprintln!("[other boxes] {}: {e}", login.of.name);
        Why::NoAnswer
    };
    let known = ask(login, &format!("getchannel?format=json&id={}", target.channel)).map_err(no_answer)?;
    let known: Value = serde_json::from_str(&known).unwrap_or_default();
    if known["success"] != "true" {
        return Err(Why::NoChannel);
    }
    let answer = ask(login, &question(timer, margins).ok_or(Why::NoChannel)?).map_err(no_answer)?;
    if answer.trim() == "ok" { Ok(()) } else { Err(no_answer(Error::other(answer))) }
}

fn work(job: Job, tell: impl Fn(News) + Sync) {
    match job {
        // one that is off is not waited for with the others
        Job::Look(boxes) => std::thread::scope(|scope| {
            for login in &boxes {
                let tell = &tell;
                scope.spawn(move || {
                    let answer = ask(login, "timer?format=json").ok();
                    tell(News::Has(login.slot, answer.and_then(|answer| read(login.slot, &answer))));
                });
            }
        }),
        Job::Send(login, timer, margins) => tell(News::Sent(timer.id, send(&login, &timer, margins))),
        Job::Remove(login, id) => {
            let answer = ask(&login, &format!("timer?action=remove&id={id}"));
            tell(News::Removed(answer.is_ok_and(|answer| answer.trim() == "ok")));
        }
    }
}

pub fn start(job: Job, tell: impl Fn(News) + Send + Sync + 'static) -> Result<()> {
    std::thread::Builder::new().name("other boxes".into()).spawn(move || work(job, tell)).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nn_timer::{Action, NewTimer, Target};
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// What a box answers, as far as it is read.
    const ANSWER: &str = r#"{"success": "true", "data":{"timer": [{"config": {"pre_delay": "300", "post_delay": "600"},
        "timer_list": [
        {"type": "Aufnahme", "id": "4", "state": "0", "type_number": "5",
         "alarm": [{"digits": "1798047900"}, {"digits": "1798047600"}], "stop": [{"digits": "1798051800"}],
         "start": [{"digits": "1798048200"}],
         "repeat": {"count": "3x", "number": "256", "text": "", "weekdays": "Xx-----"},
         "channel_id": "283d3f30001", "channel_name": "Das Erste HD", "title": "Film"},
        {"type": "Umschalten", "id": "5", "type_number": "3"}]}]}}"#;

    #[test]
    fn what_a_box_says() {
        let timers = read(2, ANSWER).unwrap();
        let [timer] = timers.as_slice() else { panic!("{timers:?}") };
        assert_eq!((timer.slot, timer.id, timer.alarm, timer.stop), (2, 4, 1_798_047_900, 1_798_051_800));
        assert_eq!((timer.start, timer.margins, timer.count), (1_798_048_200, (300, 600), 3));
        assert_eq!((timer.channel, timer.title.as_str()), (ChannelId(0x283_d3f3_0001), "Film"));
        assert!(read(0, "no box").is_none() && read(0, "{}").is_none());
    }

    #[test]
    fn a_timer_goes_there() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let answers = [r#"{"success": "true"}"#, "ok", r#"{"success": "false"}"#];
            answers.map(|answer| {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(std::result::Result::ok);
                let asked: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
                let length = answer.len();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{answer}")
                    .unwrap();
                asked
            })
        });
        let target = Target { channel: ChannelId(0xab), epg_start: 1000, margins: true, ..Target::default() };
        let action = Action::Record(target);
        let new = NewTimer { announce: 0, alarm: 700, stop: 2600, repeat: Repeat::Daily, count: 2, action };
        let of = RemoteBox { address: "127.0.0.1".into(), name: "x".into(), port, user: "me".into(), enabled: true };
        let login = Login { slot: 0, of, password: Hidden("a\"b".into()) };
        let timer = Timer::new(7, new);
        assert_eq!(send(&login, &timer, (300, 600)), Ok(()));
        assert_eq!(send(&login, &timer, (300, 600)), Err(Why::NoChannel));
        let asked = server.join().unwrap();
        assert!(asked[1][0].contains("alarm=1000&stop=2000&start=1000&channel_id=ab&"), "{}", asked[1][0]);
        assert!(asked[1][0].contains("&rs=on&rep=1&repcount=2"), "{}", asked[1][0]);
        // me:a"b
        assert!(asked[0].iter().any(|line| line == "Authorization: Basic bWU6YSJi"), "{:?}", asked[0]);
    }
}
