//! Runs the unmodified moonlight plugin of meta-neutrino through its menu.
//!
//! The plugin reaches the system only through `io.popen`, for the program `neutrino-moonlight`,
//! which is stubbed here; the test makes sure of that before it starts.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::{Do, Pretend, Viewer, finish, start};
use nn_script::{Button, Description, Key, Kind, Outcome};

fn plugin() -> Option<PathBuf> {
    let dir = std::env::var_os("NN_MOONLIGHT_DIR").map(PathBuf::from).or_else(|| {
        let layer = "bitbake-builds/master/layers/meta-neutrino/recipes-neutrino";
        let home = std::env::home_dir()?;
        Some(home.join(layer).join("neutrino-plugins-games/files/moonlight"))
    })?;
    let script = dir.join("moonlight.lua");
    if script.is_file() {
        return Some(script);
    }
    eprintln!("skipped: no {}", script.display());
    None
}

/// `neutrino-moonlight` for a network with two computers.
fn program(command: &str, paired: &AtomicBool) -> String {
    let command = command.strip_suffix(" 2>&1; echo \"rc=$?\"").unwrap();
    let (out, rc) = match command.strip_prefix("neutrino-moonlight ").unwrap() {
        "host" => ("", 0),
        "find" => ("192.0.2.1\tattic\n192.0.2.2\tdesk\n", 0),
        "paired" => ("", i32::from(!paired.load(Ordering::Relaxed))),
        "apps" if paired.load(Ordering::Relaxed) => ("Desktop\nIt's a game\n", 0),
        "apps" => ("", 0),
        "pair '192.0.2.9'" => ("1234\n", 0),
        "pair '192.0.2.2'" => ("no route", 1),
        "pair-wait" => {
            paired.store(true, Ordering::Relaxed);
            ("", 0)
        }
        "sync" => ("Desktop\nIt's a game\n", 0),
        "unpair" => {
            paired.store(false, Ordering::Relaxed);
            ("", 0)
        }
        other => panic!("unexpected command {other}"),
    };
    format!("{out}rc={rc}\n")
}

#[test]
fn runs_unmodified() {
    let Some(script) = plugin() else { return };
    let source = std::fs::read_to_string(&script).unwrap();
    for other in ["io.open", "io.output", "os.", "require", "loadfile", "dofile", "curl"] {
        assert!(!source.contains(other), "the plugin now uses {other}: stub it first");
    }

    let description = Description::load(&script.with_extension("cfg"), "deutsch").unwrap();
    assert_eq!((description.name.as_str(), description.kind), ("PC-Streaming", Kind::Lua));

    let ran = Arc::new(Mutex::new(Vec::new()));
    let paired = AtomicBool::new(false);
    let commands = Pretend { answer: move |c: &str| program(c, &paired), ran: ran.clone() };
    let mut viewer = Viewer::new(
        "deutsch",
        [
            Do::Choose("desk"),
            Do::Choose("Koppeln"),
            Do::Press(Button::Ok), // failed
            Do::Choose("Computer"),
            Do::Type(" 192.0.2.9 "),
            Do::Choose("Koppeln"),
            Do::Press(Button::Ok), // games found
            Do::Choose("It's a game"),
            Do::Choose("Entkoppeln"),
            Do::Press(Button::No),
            Do::Choose("Entkoppeln"),
            Do::Press(Button::Yes),
            Do::Cancel,
        ],
    );
    let outcome = finish(start(&script, commands), &mut viewer);

    assert_eq!(outcome, Outcome::Finished, "{:#?}", viewer.seen);
    assert_eq!(
        viewer.seen,
        [
            "hint Suche nach Computern ...",
            "menu Computer suchen",
            "menu PC-Streaming",
            "hint Verbindung zu 192.0.2.2 ...",
            "message PC-Streaming: Koppeln fehlgeschlagen: no route",
            "menu PC-Streaming",
            "input Computer [192.0.2.2]",
            "menu PC-Streaming",
            "hint Verbindung zu 192.0.2.9 ...",
            "hint Die PIN 1234 in Sunshine auf 192.0.2.9 eingeben: Weboberfläche, Seite PIN.",
            "hint Spiele werden gelesen ...",
            "message PC-Streaming: Gefundene Spiele: Desktop, It's a game",
            "menu PC-Streaming",
            "start It's a game",
            "menu PC-Streaming",
            "message PC-Streaming: Kopplung mit 192.0.2.9 entfernen?",
            "menu PC-Streaming",
            "message PC-Streaming: Kopplung mit 192.0.2.9 entfernen?",
            "menu PC-Streaming",
        ]
    );
    assert!(viewer.steps.is_empty() && viewer.menus_open.is_empty());
    assert_eq!(viewer.hints_open, 0);
    assert_eq!(ran.lock().unwrap().iter().filter(|c| c.contains("moonlight unpair")).count(), 1);

    let item = |menu: usize, name: &str| {
        viewer.menus[menu].items.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("no {name}")).clone()
    };
    assert_eq!(item(0, "desk").key, Some(Key::Digit(2)));
    let unpair = item(1, "Entkoppeln");
    assert_eq!((unpair.enabled, unpair.key), (false, Some(Key::Yellow)));
    assert_eq!(item(1, "Computer").value, "192.0.2.2");
    // the same menu again after the input, then a new one with the games
    assert_eq!(viewer.menus[2].id, viewer.menus[3].id);
    assert_ne!(viewer.menus[3].id, viewer.menus[4].id);
    assert!(item(4, "Entkoppeln").enabled);
}
