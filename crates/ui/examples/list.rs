//! Draws a channel list into PNG files and measures moving through it.
//! `list <font.ttf> <file.theme> <folder for the pictures> [infrared|dpad|keyboard]`

use nn_ui::{
    Action, Canvas, Colour, Command, Fonts, Icons, Image, ListScreen, Profile, Rect, Row, Screen, Skin, Theme,
};
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

const W: usize = 1280;
const H: usize = 720;

const CHANNELS: &[(&str, &str)] = &[
    ("Nordlicht HD", "Morgenmagazin"),
    ("Kanal Blau", "Die große Überfahrt"),
    ("Bergwelt TV", "Hüttengeschichten: Föhn über dem Tal"),
    (
        "Kino Eins",
        "Der lange Weg nach Süden – Spielfilm in voller Länge, mit Hörfassung und Untertiteln, anschließend das Gespräch zum Film im Studio",
    ),
    ("Sport Arena", "Handball live"),
    ("Музыка 24", "Лучшие песни недели"),
    ("Θάλασσα", "Ταξίδια στο Αιγαίο"),
    ("Mångata", "Året runt på ön"),
    ("한빛", "저녁 뉴스"),
    ("Radio Kieselstein", ""),
];

fn rows() -> Vec<Row> {
    (0..180)
        .map(|i| {
            let (name, event) = CHANNELS[i % CHANNELS.len()];
            Row {
                number: i as u32 + 1,
                name: name.into(),
                event: event.into(),
                progress: (!event.is_empty()).then_some((i * 137 % 1000) as u16),
                marked: i == 4,
                dimmed: i % 11 == 10,
                ..Row::default()
            }
        })
        .collect()
}

/// As the viewer sees it: over a picture instead of the video.
fn save(osd: &[u32], file: &Path) -> std::io::Result<()> {
    let video = |x: usize, y: usize| {
        let (r, g, b) = (90 + x * 80 / W, 110 + y * 60 / H, 60 + (x ^ y) % 64);
        0xff00_0000 | (r << 16 | g << 8 | b) as u32
    };
    let mut seen: Vec<u32> = (0..W * H).map(|i| video(i % W, i / W)).collect();
    Canvas::new(&mut seen, W, H, W).blit(&Image::new(W, H, osd.to_vec()), 0, 0);
    Image::new(W, H, seen).write_png(std::fs::File::create(file)?)?;
    println!("{}", file.display());
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [font, theme, out, device @ ..] = args.as_slice() else {
        return Err("usage: list <font.ttf> <file.theme> <folder> [infrared|dpad|keyboard]".into());
    };
    let device = device.first().map_or("infrared", String::as_str);
    let profile = match device {
        "infrared" => Profile::INFRARED,
        "dpad" => Profile::DPAD,
        "keyboard" => Profile::KEYBOARD,
        file => &std::fs::read_to_string(file)?,
    };
    let fallback = Path::new(font).with_file_name("UnDotum.ttf");

    let start = Instant::now();
    let skin = Rc::new(Skin {
        theme: Theme::load(theme)?.into(),
        fonts: Fonts::load(font, &[fallback])?,
        icons: Icons::default(),
        pictures: Default::default(),
        style: Default::default(),
        colon_off: Default::default(),
    });
    println!("load font and theme  {:>9.3?}", start.elapsed());

    let mut list = ListScreen::new(skin, Rc::new(Profile::parse(profile)?), (W as i32, H as i32), Default::default());
    list.set_title("Alle Kanäle");
    list.set_clock("20:15");
    list.set_rows(rows());
    list.set_commands(
        "Umschalten",
        "Optionen",
        vec![
            Command::new("epg", "EPG").on(Colour::Red),
            Command::new("sort", "Sortieren: Nummer").on(Colour::Green),
            Command::new("bouquets", "Bouquets").on(Colour::Yellow),
            Command::new("next", "Nächste Sendung").on(Colour::Blue),
            Command::new("edit", "Bearbeiten"),
        ],
    );

    let mut osd = vec![0u32; W * H];
    let draw = |list: &mut ListScreen, osd: &mut [u32]| -> (Duration, Option<Rect>) {
        let mut canvas = Canvas::new(osd, W, H, W);
        let start = Instant::now();
        list.draw(&mut canvas);
        (start.elapsed(), canvas.take_damage())
    };

    let name = Path::new(theme).file_stem().unwrap_or_default();
    let file = |state| Path::new(out).join(format!("{}-{device}-{state}.png", name.display()));
    let (t, d) = draw(&mut list, &mut osd);
    println!("first, glyphs made   {t:>9.3?}  {d:?}");
    list.invalidate();
    let (t, d) = draw(&mut list, &mut osd);
    println!("all, glyphs cached   {t:>9.3?}  {d:?}");
    save(&osd, &file("before"))?;
    list.on_action(Action::Down);
    let (t, d) = draw(&mut list, &mut osd);
    println!("first move           {t:>9.3?}  {d:?}");
    save(&osd, &file("after"))?;
    list.set_clock("20:16");
    let (t, d) = draw(&mut list, &mut osd);
    println!("clock                {t:>9.3?}  {d:?}");

    let (mut moves, mut pages) = (Vec::new(), Vec::new());
    for i in 0..200 {
        list.on_action(Action::Down);
        let (t, d) = draw(&mut list, &mut osd);
        let d = d.ok_or("a move drew nothing")?;
        println!("move {i:3}  row {:3}  {t:>9.3?}  {d:?}", list.selected());
        if d.h > 100 { &mut pages } else { &mut moves }.push(t);
    }
    for (what, mut times) in [("within a page", moves), ("to another page", pages)] {
        times.sort_unstable();
        let (Some(max), n) = (times.last(), times.len()) else {
            continue;
        };
        println!("{n} moves {what}: median {:.3?}, max {max:.3?}", times[n / 2]);
    }
    Ok(())
}
