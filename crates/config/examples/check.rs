//! check FILE...: the values of a neutrino.conf that are not taken as they stand there.

use nn_config::{KeyValues, Kind, table};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut clean = true;
    for path in std::env::args().skip(1) {
        let file = match KeyValues::load(path.as_ref()) {
            Ok(Some(file)) => file,
            Ok(None) => KeyValues::default(),
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut known = 0;
        for setting in table::ALL {
            let Some(text) = file.get(setting.key) else { continue };
            known += 1;
            let good = match setting.kind {
                Kind::Bool { .. } => matches!(text, "0" | "1" | "true" | "false"),
                Kind::Int { min, max, .. } => text.parse().is_ok_and(|n: i64| (min..=max).contains(&n)),
                Kind::Choice { values, .. } => {
                    let text = text.replace("true", "1").replace("false", "0");
                    values.iter().any(|(value, _)| text == value.to_string())
                }
                Kind::Text { .. } => true,
            };
            if !good {
                println!("{}={text}: {:?}", setting.key, setting.kind);
                clean = false;
            }
        }
        println!("{path}: {known} of {} settings", table::ALL.len());
    }
    if clean { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
