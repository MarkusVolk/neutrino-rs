//! Zaps through channels by name and prints how long each step took.

use nn_dvb::psi::Demux;
use nn_dvb::{Cancel, Frontend, FrontendConfig, lists, zap};
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: zap [--adapter N] [--frontend N] [--demux N] CONFIGDIR CHANNEL...";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Whether all channels were found and received.
fn run() -> Result<bool, Box<dyn Error>> {
    let (mut adapter, mut number, mut demux) = (0, 0, None);
    let mut names = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let option = match arg.as_str() {
            "--adapter" => &mut adapter,
            "--frontend" => &mut number,
            "--demux" => demux.insert(0),
            _ => {
                names.push(arg);
                continue;
            }
        };
        *option = args.next().ok_or(USAGE)?.parse()?;
    }
    if names.len() < 2 {
        return Err(USAGE.into());
    }
    let mut dir = PathBuf::from(names.remove(0));
    // the lists are in a folder of the configuration
    if dir.join("zapit").is_dir() {
        dir.push("zapit");
    }

    let lists = lists::load(&dir)?;
    for problem in &lists.problems {
        eprintln!("left out: {problem}");
    }
    let mut frontend = Frontend::open(adapter, number, FrontendConfig::load(&dir, adapter, number)?)?;
    let demux = Demux { adapter, number: demux.unwrap_or(number) };
    let cancel = Cancel::new()?;
    let mut all = true;
    for name in names {
        let result = match lists.find(&name) {
            Some(channel) => zap::resolve(&lists, channel.id, &mut frontend, demux, &cancel),
            None => Err(nn_dvb::Error::NotFound("channel")),
        };
        match result {
            Ok((pids, timings)) => {
                let video = pids.video.map_or("none".into(), |(pid, codec)| format!("{pid:#x} {codec:?}"));
                let audio = pids.audio.iter().map(|a| format!("{:#x} {:?} {}", a.pid, a.codec, a.language));
                let audio = audio.collect::<Vec<_>>().join(", ");
                println!("{name}: {timings}; pmt {:#x}, pcr {:#x}, video {video}, audio {audio}", pids.pmt, pids.pcr);
            }
            Err(e) => {
                println!("{name}: {e}");
                all = false;
            }
        }
    }
    Ok(all)
}
