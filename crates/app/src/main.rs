//! Neutrino: live TV with guide and infobar, the channel list and Lua plugins.
//! neutrino-rs [--config DIR] [--import DIR] [--data DIR] [--theme NAME] [--profile infrared|dpad|keyboard|FILE] [--channel NAME]
//!               [--plugins DIR] [--plugin FILE]
//! --config is its own directory; what the old program has in --import is copied there at the first start.
//! SIGUSR1 writes what the TV shows to /tmp/neutrino-rs.ppm.

mod guide;
mod keys;
mod plugins;
mod state;
mod tuner;

use guide::{Guide, News};
use nn_config::{Settings, table};
use nn_dvb::memory::LastChannels;
use nn_dvb::psi::Pmt;
use nn_dvb::watch::PmtWatch;
use nn_dvb::{Lists, zap};
use nn_hal::{Hal, Input, KeyEvent};
use nn_locale::Texts;
use nn_script::{Plugin, Shell};
use nn_ui::{Canvas, Fonts, Icons, Profile, Skin, Theme};
use plugins::Plugins;
use signal_hook::consts::{SIGINT, SIGTERM, SIGUSR1};
use state::{Effect, Look, Moment, Sound, State, Viewing, Voices};
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tuner::{Failure, Tuned, Tuner, Zap};

const SCREENSHOT: &str = "/tmp/neutrino-rs.ppm";

enum Event {
    Key(KeyEvent),
    Tuned(Tuned),
    /// The zap with this number has other tracks now.
    Tables(u64, Pmt),
    News(News),
    /// A plugin wants something.
    Plugin,
    Screenshot,
    Quit,
}

struct Options {
    config: PathBuf,
    import: PathBuf,
    data: PathBuf,
    theme: String,
    profile: String,
    channel: Option<String>,
    plugins: Option<PathBuf>,
    plugin: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Self, String> {
        let mut o = Self {
            config: "/etc/neutrino/config-rs".into(),
            import: "/etc/neutrino/config".into(),
            data: "/usr/share/tuxbox".into(),
            theme: "Tuxbox".into(),
            profile: "infrared".into(),
            channel: None,
            plugins: None,
            plugin: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(name) = args.next() {
            let mut value = || args.next().ok_or(format!("{name} needs a value"));
            match name.as_str() {
                "--config" => o.config = value()?.into(),
                "--import" => o.import = value()?.into(),
                "--data" => o.data = value()?.into(),
                "--theme" => o.theme = value()?,
                "--profile" => o.profile = value()?,
                "--channel" => o.channel = Some(value()?),
                "--plugins" => o.plugins = Some(value()?.into()),
                "--plugin" => o.plugin = Some(value()?.into()),
                _ => return Err(format!("unknown option {name}")),
            }
        }
        Ok(o)
    }
}

struct Program {
    hal: Hal,
    settings: Settings,
    state: State,
    plugins: Plugins,
    tuner: Tuner,
    lists: Arc<Lists>,
    guide: Guide,
    last: LastChannels,
    zapit: PathBuf,
    sender: Sender<Event>,
    /// The zap that is on, and who looks for changes of its tracks.
    on: Option<(u64, PmtWatch)>,
    /// The zap whose picture is not there yet, and whether the old picture has gone.
    pending: Option<(Zap, bool)>,
}

impl Program {
    fn run(&mut self, effects: Vec<Effect>) -> Result<(), Box<dyn Error>> {
        for effect in effects {
            match effect {
                Effect::Zap(channel) => {
                    self.on = None;
                    self.guide.leave();
                    let zap = self.tuner.zap(channel)?;
                    self.hal.live_stop(true);
                    self.pending = Some((zap, self.hal.video_size().is_none()));
                }
                Effect::Play(live) => {
                    // no zap: the tracks of the channel have changed
                    if self.pending.is_none() {
                        self.hal.live_stop(false);
                    }
                    self.hal.live_start(&live);
                }
                Effect::Volume(percent) => {
                    self.hal.set_volume(percent);
                    self.settings.set(table::CURRENT_VOLUME, percent.into());
                }
                Effect::Mute(on) => self.hal.set_mute(on),
                Effect::LargeText(on) => self.settings.set(table::BIG_FONTS, on),
                Effect::Draw => self.draw(),
                Effect::Clear => {
                    let (pixels, w, h, _) = self.hal.osd();
                    pixels.fill(0);
                    self.hal.blit(nn_hal::Rect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 });
                }
                Effect::StartPlugin(script) => self.start_plugin(&script)?,
                Effect::Answer(answer) => self.plugins.answer(answer),
                Effect::AbortPlugin => self.plugins.abort(),
            }
        }
        Ok(())
    }

    fn start_plugin(&mut self, script: &std::path::Path) -> Result<(), Box<dyn Error>> {
        let effects = self.plugins.start(script, &mut self.state);
        self.run(effects)
    }

    fn draw(&mut self) {
        let (pixels, w, h, stride) = self.hal.osd();
        let mut canvas = Canvas::new(pixels, w, h, stride);
        self.state.draw(&mut canvas);
        if let Some(r) = canvas.take_damage() {
            self.hal.blit(nn_hal::Rect { x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h });
        }
    }

    fn screenshot(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        let Some((bgra, w, h)) = self.hal.screenshot() else { return Err(std::io::Error::other("no picture")) };
        let mut file = format!("P6\n{w} {h}\n255\n").into_bytes();
        file.extend(bgra.as_chunks::<4>().0.iter().flat_map(|&[b, g, r, _]| [r, g, b]));
        // whole or not at all: who waits for the file reads it at once
        let part = path.with_extension("part");
        std::fs::write(&part, file)?;
        std::fs::rename(part, path)
    }

    fn tuned(&mut self, tuned: Tuned) -> Result<(), Box<dyn Error>> {
        // a zap that was overtaken
        if self.pending.is_none_or(|(zap, _)| zap.serial != tuned.serial) {
            return Ok(());
        }
        let name = self.lists.channel(tuned.channel).map_or("?", |c| c.display_name());
        match tuned.result {
            Ok((tuner, zap::Tuned { pmt, pmt_pid, timings })) => {
                println!("[zap] {name}: {timings}");
                let effects = self.state.found(tuned.channel, tuner, pmt.clone());
                self.run(effects)?;
                self.last.store(tuned.channel, false);
                let (sender, serial) = (self.sender.clone(), tuned.serial);
                let changed = move |pmt| {
                    let _ = sender.send(Event::Tables(serial, pmt));
                };
                let demux = tuner::demux(tuner);
                match PmtWatch::start(demux, pmt_pid, pmt, changed) {
                    Ok(watch) => self.on = Some((serial, watch)),
                    Err(e) => eprintln!("[zap] {e}"),
                }
                if let Err(e) = self.guide.follow(tuned.channel, demux) {
                    eprintln!("[guide] {e}");
                }
                Ok(())
            }
            Err(Failure::Dvb(nn_dvb::Error::Cancelled)) => Ok(()),
            Err(e) => {
                println!("[zap] {name}: {e}");
                self.pending = None;
                let effects = self.state.not_found();
                self.run(effects)
            }
        }
    }

    fn moment(&self) -> Moment {
        let right = self.guide.now();
        Moment { now: right.unwrap_or_else(nn_hal::now), right: right.is_some() }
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
    if nn_config::import(&options.import, &options.config)? {
        println!("[start] settings taken from {}", options.import.display());
    }
    let settings = Settings::load(options.config.join("neutrino.conf"))?;
    let locales = ["/var/tuxbox/locale".into(), options.data.join("neutrino/locale")];
    let texts = Rc::new(Texts::load(&locales, &settings.get(table::LANGUAGE))?);
    let zapit = options.config.join("zapit");
    let lists = Arc::new(nn_dvb::lists::load(&zapit)?);
    for problem in &lists.problems {
        eprintln!("[lists] left out: {problem}");
    }
    let last = LastChannels::load(&zapit)?;
    let first = match &options.channel {
        Some(name) => Some(lists.find(name).ok_or(format!("no channel {name}"))?.id),
        None => last.start(&lists, false, None),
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
    let size = (w as i32, h as i32);
    let sound = Sound::new(&settings);
    let voices = Voices::load(&settings, &options.data, &zapit);
    let viewing = Viewing::new(&settings);
    let look = Look { skin, profile: profile.clone(), size, texts };
    let mut state = State::new(lists.clone(), first, look, sound, viewing, voices);
    state.set_large(settings.get(table::BIG_FONTS));

    let (sender, events) = mpsc::channel();
    let found = match &options.plugins {
        Some(dir) => plugins::find(dir, state.language()).map_err(|e| format!("{}: {e}", dir.display()))?,
        None => Vec::new(),
    };
    let asked = sender.clone();
    let plugins = Plugins::new(found, move |script| {
        let asked = asked.clone();
        Plugin::start(script, Shell, move || {
            let _ = asked.send(Event::Plugin);
        })
    });
    state.set_plugins(plugins.entries());
    let tuned = sender.clone();
    let tuner = Tuner::start(lists.clone(), &zapit, move |t| {
        let _ = tuned.send(Event::Tuned(t));
    })?;
    let news = sender.clone();
    let guide = Guide::start(&settings, &options.config, move |n| {
        let _ = news.send(Event::News(n));
    })?;
    state.set_programmes(guide.programmes(&options.config));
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
    let asked = sender.clone();
    let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGUSR1])?;
    std::thread::spawn(move || {
        for signal in signals.forever() {
            let event = if signal == SIGUSR1 { Event::Screenshot } else { Event::Quit };
            if asked.send(event).is_err() {
                return;
            }
        }
    });

    let mut program =
        Program { hal, settings, state, plugins, tuner, lists, guide, last, zapit, sender, on: None, pending: None };
    println!("[start] ready after {} ms", started.elapsed().as_millis());
    let moment = program.moment();
    program.state.tick(moment);
    let effects = program.state.start();
    program.run(effects)?;
    if let Some(script) = &options.plugin {
        program.start_plugin(script)?;
    }

    let mut keys = keys::Keys::default();
    loop {
        let moment = program.moment();
        let mut effects = program.state.tick(moment);
        effects.extend(program.state.timeout(Instant::now()));
        program.run(effects)?;
        program.guide.keep();
        let minute = Duration::from_secs(60 - moment.now.rem_euclid(60) as u64);
        // the clock may become right at any time
        let mut wait = if moment.right { minute } else { Duration::from_secs(1) };
        if let Some(end) = program.state.deadline() {
            wait = wait.min(end.saturating_duration_since(Instant::now()));
        }
        if program.pending.is_some() {
            wait = wait.min(Duration::from_millis(10));
        }
        match events.recv_timeout(wait) {
            Ok(Event::Key(key)) => {
                if let Some(action) = keys.action(key, Instant::now(), &profile) {
                    let effects = program.state.act(action);
                    program.run(effects)?;
                }
            }
            Ok(Event::Tuned(tuned)) => program.tuned(tuned)?,
            Ok(Event::Tables(serial, pmt)) => {
                if program.on.as_ref().is_some_and(|(on, _)| *on == serial) {
                    let effects = program.state.tables_changed(pmt);
                    program.run(effects)?;
                }
            }
            Ok(Event::News(news)) => {
                let notice = if let News::Guide(notice) = news { Some(notice) } else { None };
                let effects = program.state.guide_changed(notice);
                program.run(effects)?;
            }
            Ok(Event::Plugin) => {
                let effects = program.plugins.pump(&mut program.state);
                program.run(effects)?;
            }
            Ok(Event::Screenshot) => {
                if let Err(e) = program.screenshot(SCREENSHOT.as_ref()) {
                    eprintln!("[screenshot] {e}");
                }
            }
            Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => {
                program.plugins.finish(&mut program.state);
                program.settings.save()?;
                program.last.save(&program.zapit)?;
                program.state.voices().save(&program.zapit)?;
                program.guide.leave();
                program.guide.save();
                return Ok(());
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        program.look_for_picture();
    }
}
