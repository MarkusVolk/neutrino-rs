//! Draws the menu, the dialogs, the text input, the infobar and the guide into PNG files.
//! `screens <font.ttf> <file.theme> <folder for the pictures> [infrared|dpad|keyboard]`

use nn_ui::{
    Action, Answer, Around, BarPlace, Canvas, Colour, Command, Details, DetailsScreen, DialogScreen, EventRow,
    EventsScreen, Fonts, Icons, Image, InfoBar, InfoData, InfoLook, InputScreen, MenuData, MenuItem, MenuScreen,
    Profile, Programme, Screen, Shortcut, Skin, Theme,
};
use std::error::Error;
use std::path::Path;
use std::rc::Rc;

const W: usize = 1280;
const H: usize = 720;
const SIZE: (i32, i32) = (W as i32, H as i32);

fn items(games: usize) -> Vec<MenuItem> {
    let entry = |name: &str, colour, hint: &str| MenuItem {
        key: Some(Shortcut::Colour(colour)),
        hint: hint.into(),
        ..MenuItem::entry(name)
    };
    let mut items = vec![
        MenuItem::back(),
        MenuItem::separator(),
        entry("Find computer", Colour::Blue, "Looks for computers with Sunshine in the home network"),
        MenuItem {
            value: "192.0.2.9".into(),
            hint: "Address of the computer that runs Sunshine".into(),
            ..MenuItem::entry("Computer")
        },
        entry("Pair", Colour::Red, "Shows a PIN to enter in Sunshine"),
        MenuItem { disabled: games == 0, ..entry("Update games", Colour::Green, "Reads them again") },
        MenuItem { disabled: games == 0, ..entry("Unpair", Colour::Yellow, "Removes the pairing") },
        MenuItem::separator(),
    ];
    if games == 0 {
        items.push(MenuItem { disabled: true, ..MenuItem::entry("Not paired") });
    }
    items.extend((1..=games).map(|i| MenuItem {
        key: (i <= 9).then_some(Shortcut::Digit(i as u8)),
        ..MenuItem::entry(format!("Game number {i}"))
    }));
    items
}

/// Drawn from the bottom up over a picture instead of the video.
fn save(file: &Path, screens: &mut [&mut dyn Screen]) -> std::io::Result<()> {
    let mut osd = vec![0; W * H];
    for screen in screens {
        screen.invalidate();
        screen.draw(&mut Canvas::new(&mut osd, W, H, W));
    }
    let video = |x: usize, y: usize| 0xff00_0000 | ((90 + x * 80 / W) << 16 | (110 + y * 60 / H) << 8 | 90) as u32;
    let mut seen: Vec<u32> = (0..W * H).map(|i| video(i % W, i / W)).collect();
    Canvas::new(&mut seen, W, H, W).blit(&Image::new(W, H, osd), 0, 0);
    Image::new(W, H, seen).write_png(std::fs::File::create(file)?)?;
    println!("{}", file.display());
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [font, theme, out, device @ ..] = args.as_slice() else {
        return Err("usage: screens <font.ttf> <file.theme> <folder> [infrared|dpad|keyboard]".into());
    };
    let device = device.first().map_or("infrared", String::as_str);
    let profile = match device {
        "dpad" => Profile::DPAD,
        "keyboard" => Profile::KEYBOARD,
        _ => Profile::INFRARED,
    };
    let profile = Rc::new(Profile::parse(profile)?);
    let name = Path::new(theme).file_stem().unwrap_or_default().display().to_string();
    let skin = Rc::new(Skin {
        theme: Theme::load(theme)?.into(),
        fonts: Fonts::load(font, &[])?,
        icons: Icons::default(),
        pictures: Default::default(),
        style: Default::default(),
        colon_off: Default::default(),
    });
    let file = |what: &str| Path::new(out).join(format!("{name}-{device}-{what}.png"));

    let menu = |games, selected| {
        let data = MenuData {
            title: "PC streaming".into(),
            icon: "games".into(),
            items: items(games),
            selected,
            foot: vec![(Colour::Red, "Newest".into()), (Colour::Green, "Oldest".into())],
        };
        MenuScreen::new(skin.clone(), profile.clone(), SIZE, data)
    };
    let mut first = menu(0, 3);
    save(&file("menu"), &mut [&mut first])?;
    save(&file("menu-pages"), &mut [&mut menu(40, 9)])?;

    let answers = vec![Answer::new("No").on(Colour::Red).leaving(), Answer::new("Yes").on(Colour::Green)];
    let text = "Remove the pairing with 192.0.2.9?";
    let mut question = DialogScreen::message(skin.clone(), &profile, SIZE, "PC streaming", text, answers, 0);
    save(&file("message"), &mut [&mut question])?;
    let text = "Games found: a rather long list of them, with a name for each. ".repeat(40);
    let ok = vec![Answer::new("OK")];
    let mut long = DialogScreen::message(skin.clone(), &profile, SIZE, "PC streaming", text, ok, 0);
    save(&file("message-long"), &mut [&mut long])?;
    let mut hint = DialogScreen::hint(skin.clone(), SIZE, "PC streaming", "Looking for computers ...");
    save(&file("hint"), &mut [&mut hint])?;

    let mut input = InputScreen::new(skin.clone(), profile.clone(), SIZE, "Computer", "192.0.2.9", "deutsch");
    save(&file("input"), &mut [&mut first, &mut input])?;
    for a in [Action::Down, Action::Down, Action::Right, Action::Right] {
        input.on_action(a);
    }
    save(&file("input-keys"), &mut [&mut first, &mut input])?;

    let programme = |start: &str, title: &str, time: &str| {
        Some(Programme { start: start.into(), title: title.into(), time: time.into() })
    };
    for number in 0..4 {
        let data = InfoData {
            number: "12".into(),
            name: "Nordlicht HD".into(),
            source: "Astra 19.2".into(),
            clock: "20:47".into(),
            current: programme("20:15", "Die große Überfahrt", "32 / 58 min"),
            next: programme("21:45", "Hüttengeschichten: Föhn über dem Tal", "45 min"),
            progress: Some(355),
            ..InfoData::default()
        };
        let mut bar = InfoBar::new(
            skin.clone(),
            SIZE,
            InfoLook { bar: BarPlace::from_number(number), ..InfoLook::default() },
            data,
        );
        save(&file(&format!("infobar-{number}")), &mut [&mut bar])?;
    }

    let about = "Drei Freunde wollen mit einem alten Boot über den See. ".repeat(9);
    let around = |left: &str, right: &str| Around {
        left: left.into(),
        right: right.into(),
        ways: (true, true),
        progress: Some(355),
    };
    let commands = vec![
        Command::new("record", "Aufnehmen").on(Colour::Red),
        Command::new("search", "Suchen").on(Colour::Green),
        Command::new("remind", "Umschalten").on(Colour::Yellow),
        Command::new("sort", "Sortieren").on(Colour::Blue),
    ];
    let mut events = EventsScreen::new(skin.clone(), profile.clone(), SIZE, true);
    events.set_title("Nordlicht HD");
    events.set_clock("20:47");
    let row = |i: usize| EventRow {
        when: format!("Di, {:02}:{:02}, 22. Dez", 20 + i / 4, i % 4 * 15),
        soon: if i == 2 { "in 13 min".into() } else { String::new() },
        length: "[45 min]".into(),
        title: ["Die große Überfahrt", "Hüttengeschichten: Föhn über dem Tal", "Handball live"][i % 3].into(),
        marked: i == 1,
        symbols: [vec![], vec![], vec!["marker_record"], vec!["marker_zap", "marker_warning"]][i % 4].clone(),
    };
    events.set_rows((0..30).map(row).collect());
    events.set_commands("Info", "Optionen", commands.clone());
    events.set_about(about.clone());
    events.set_around(around("Kanal Blau", "Bergwelt TV"));
    save(&file("events"), &mut [&mut events])?;

    for large in [false, true] {
        let mut details = DetailsScreen::new(skin.clone(), profile.clone(), SIZE, large);
        details.set(Details {
            title: "Die große Überfahrt".into(),
            summary: "Fernsehfilm, 2025".into(),
            text: about.clone() + "\n\nAltersfreigabe: 6\nSpieldauer (Min.): 90\nGenre: Film",
            around: around("20:15 - 21:45", "Di, 22. Dez"),
        });
        details.set_clock("20:47");
        details.set_commands("Zurück", "Optionen", commands.clone());
        save(&file(if large { "details-large" } else { "details" }), &mut [&mut details])?;
    }
    Ok(())
}
