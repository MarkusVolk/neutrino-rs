//! The trial: live TV and the channel list.
//! neutrino-next [--config DIR] [--data DIR] [--theme NAME] [--profile infrared|dpad|keyboard|FILE] [--channel NAME]

mod keys;
mod state;
mod tuner;

use nn_dvb::psi::Demux;
use nn_dvb::{ChannelId, Lists};
use nn_hal::{Hal, Input, KeyEvent};
use nn_ui::{Canvas, Fonts, Icons, Profile, Screen, Skin, Theme};
use state::{Effect, State};
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use tuner::{Tuned, Tuner, Zap};

enum Event {
    Key(KeyEvent),
    Tuned(Tuned),
    Quit,
}

struct Options {
    config: PathBuf,
    data: PathBuf,
    theme: String,
    profile: String,
    channel: Option<String>,
}

impl Options {
    fn parse() -> Result<Self, String> {
        let mut o = Self {
            config: "/etc/neutrino/config".into(),
            data: "/usr/share/tuxbox".into(),
            theme: "Tuxbox".into(),
            profile: "infrared".into(),
            channel: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(name) = args.next() {
            let mut value = || args.next().ok_or(format!("{name} needs a value"));
            match name.as_str() {
                "--config" => o.config = value()?.into(),
                "--data" => o.data = value()?.into(),
                "--theme" => o.theme = value()?,
                "--profile" => o.profile = value()?,
                "--channel" => o.channel = Some(value()?),
                _ => return Err(format!("unknown option {name}")),
            }
        }
        Ok(o)
    }
}

/// The channel the old program had on last.
fn last_channel(zapit: &std::path::Path) -> Option<ChannelId> {
    let file = std::fs::read_to_string(zapit.join("zapit.conf")).ok()?;
    let value = file.lines().find_map(|l| l.strip_prefix("lastChannelTV="))?;
    // written as a signed number
    value.trim().parse::<i64>().ok().map(|id| ChannelId(id as u64))
}

struct Program {
    hal: Hal,
    state: State,
    tuner: Tuner,
    lists: Arc<Lists>,
    /// The zap whose picture is not there yet, and whether the old picture has gone.
    pending: Option<(Zap, bool)>,
}

impl Program {
    fn run(&mut self, effects: Vec<Effect>) -> Result<(), Box<dyn Error>> {
        for effect in effects {
            match effect {
                Effect::Zap(channel) => {
                    let zap = self.tuner.zap(channel)?;
                    self.hal.live_stop(true);
                    self.pending = Some((zap, self.hal.video_size().is_none()));
                }
                Effect::Play(live) => {
                    self.hal.live_start(&live);
                }
                Effect::Volume(percent) => self.hal.set_volume(percent),
                Effect::Mute(on) => self.hal.set_mute(on),
                Effect::Draw => self.draw(),
                Effect::Clear => {
                    let (pixels, w, h, _) = self.hal.osd();
                    pixels.fill(0);
                    self.hal.blit(nn_hal::Rect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 });
                }
            }
        }
        Ok(())
    }

    fn draw(&mut self) {
        let (pixels, w, h, stride) = self.hal.osd();
        let mut canvas = Canvas::new(pixels, w, h, stride);
        self.state.list().draw(&mut canvas);
        if let Some(r) = canvas.take_damage() {
            self.hal.blit(nn_hal::Rect { x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h });
        }
    }

    fn tuned(&mut self, tuned: Tuned) -> Result<(), Box<dyn Error>> {
        // a zap that was overtaken
        if self.pending.is_none_or(|(zap, _)| zap.serial != tuned.serial) {
            return Ok(());
        }
        let name = self.lists.channel(tuned.channel).map_or("?", |c| c.display_name());
        match tuned.result {
            Ok((pids, timings)) => {
                println!("[zap] {name}: {timings}");
                self.run(self.state.found(0, &pids))
            }
            Err(e) => {
                println!("[zap] {name}: {e}");
                self.pending = None;
                Ok(())
            }
        }
    }

    fn look_for_picture(&mut self) {
        let Some((zap, gone)) = &mut self.pending else { return };
        match self.hal.video_size() {
            None => *gone = true,
            Some((w, h)) if *gone => {
                println!("[zap] picture {w}x{h} after {} ms", zap.begun.elapsed().as_millis());
                self.pending = None;
            }
            Some(_) => {}
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let started = Instant::now();
    let options = Options::parse()?;
    let zapit = options.config.join("zapit");
    let lists = Arc::new(nn_dvb::lists::load(&zapit)?);
    for problem in &lists.problems {
        eprintln!("[lists] left out: {problem}");
    }
    let first = match &options.channel {
        Some(name) => Some(lists.find(name).ok_or(format!("no channel {name}"))?.id),
        None => last_channel(&zapit),
    };
    let profile = Rc::new(match options.profile.as_str() {
        "infrared" => Profile::parse(Profile::INFRARED)?,
        "dpad" => Profile::parse(Profile::DPAD)?,
        "keyboard" => Profile::parse(Profile::KEYBOARD)?,
        file => Profile::load(file)?,
    });
    let skin = Rc::new(Skin {
        theme: Theme::load(options.data.join(format!("neutrino/themes/{}.theme", options.theme)))?,
        fonts: Fonts::load(options.data.join("fonts/neutrino.ttf"), &[options.data.join("fonts/UnDotum.ttf")])?,
        icons: Icons::default(),
    });

    let mut hal = Hal::open()?;
    let (_, w, h, _) = hal.osd();
    let state = State::new(lists.clone(), first, skin, profile.clone(), (w as i32, h as i32));

    let (sender, events) = mpsc::channel();
    let tuned = sender.clone();
    let tuner = Tuner::start(lists.clone(), &zapit, Demux { adapter: 0, number: 0 }, move |t| {
        let _ = tuned.send(Event::Tuned(t));
    })?;
    let mut input = Input::open()?;
    let pressed = sender.clone();
    std::thread::spawn(move || {
        while let Ok(keys) = input.wait(-1) {
            for key in keys {
                if pressed.send(Event::Key(key)).is_err() {
                    return;
                }
            }
        }
    });
    let mut signals = signal_hook::iterator::Signals::new([signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT])?;
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = sender.send(Event::Quit);
        }
    });

    let mut program = Program { hal, state, tuner, lists, pending: None };
    println!("[start] ready after {} ms", started.elapsed().as_millis());
    program.run(program.state.start())?;

    let mut keys = keys::Keys::default();
    let mut clock = String::new();
    loop {
        let now = nn_hal::local_time();
        let shown = format!("{:02}:{:02}", now.hour, now.minute);
        if shown != clock {
            clock = shown;
            let effects = program.state.set_clock(clock.clone());
            program.run(effects)?;
        }
        let wait = match program.pending {
            Some(_) => Duration::from_millis(10),
            None => Duration::from_secs(u64::from(60 - now.second.min(59))),
        };
        match events.recv_timeout(wait) {
            Ok(Event::Key(key)) => {
                if let Some(action) = keys.action(key, Instant::now(), &profile) {
                    let effects = program.state.act(action);
                    program.run(effects)?;
                }
            }
            Ok(Event::Tuned(tuned)) => program.tuned(tuned)?,
            Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        program.look_for_picture();
    }
}
