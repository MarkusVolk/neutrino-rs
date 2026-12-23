//! Threads that read subtitles and teletext, and the subtitles on the screen.

use crate::state::teletext::{Pages, area, draw, lock};
use nn_dvb::psi::{Demux, Subtitle};
use nn_dvb::ts::{PACKET, PacketReader, Packets};
use nn_text::pes::{Assembler, Pes};
use nn_text::radiotext::{self, RadioText};
use nn_text::teletext::{self, PageNumber, Received, Renderer};
use nn_text::{Change, Cue, Pts, Schedule, dvb};
use nn_ui::{Canvas, CellFont, Image, Rect};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Bridges some seconds of a busy box.
const BUFFER: usize = 1024 * PACKET;
/// How long a thread may go on after its end.
const PAUSE: Duration = Duration::from_millis(100);
/// The pages come faster than anybody reads.
const NEWS_PERIOD: Duration = Duration::from_millis(150);

/// Ends its thread when dropped, without waiting for it.
pub struct Reading(Arc<AtomicBool>);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What the thread gets.
enum Part<'a, 'p> {
    Packet(&'a Pes<'p>),
    /// Something is missing here.
    Gap,
    /// Now and then, whether something came or not.
    Pause,
}

fn read(demux: Demux, pid: u16, mut each: impl FnMut(Part) + Send + 'static) -> nn_dvb::Result<Reading> {
    let mut reader = PacketReader::open(demux, BUFFER)?;
    reader.set_pids(&[pid])?;
    let end = Arc::new(AtomicBool::new(false));
    let ended = end.clone();
    std::thread::spawn(move || {
        let mut assembler = Assembler::new(pid);
        let mut buffer = vec![0; 64 * PACKET];
        while !ended.load(Ordering::Relaxed) {
            match reader.read(&mut buffer, PAUSE) {
                Ok(Packets::Data(length)) => {
                    assembler.push_ts(&buffer[..length], |pes| each(Part::Packet(&pes)));
                }
                Ok(Packets::Lost) => {
                    assembler.reset();
                    each(Part::Gap);
                }
                Ok(Packets::None) => {}
                Err(e) => {
                    eprintln!("[text] {e}");
                    return;
                }
            }
            each(Part::Pause);
        }
    });
    Ok(Reading(end))
}

/// Fills `pages`; `tell` gets what is new, not more often than somebody would want to see it.
pub fn teletext(
    demux: Demux,
    pid: u16,
    pages: Pages,
    tell: impl Fn(Vec<Received>) + Send + 'static,
) -> nn_dvb::Result<Reading> {
    let (mut news, mut told) = (Vec::new(), Instant::now());
    read(demux, pid, move |part| match part {
        Part::Packet(pes) => news.extend(lock(&pages).push(pes.data)),
        Part::Pause if !news.is_empty() && told.elapsed() >= NEWS_PERIOD => {
            told = Instant::now();
            tell(std::mem::take(&mut news));
        }
        // the store can cope with a gap
        Part::Gap | Part::Pause => {}
    })
}

/// What the station says about itself with the sound of this PID.
pub fn radio_text(
    demux: Demux,
    (pid, latm): (u16, bool),
    tell: impl Fn(RadioText) + Send + 'static,
) -> nn_dvb::Result<Reading> {
    let mut decoder = radiotext::Decoder::new(latm);
    read(demux, pid, move |part| match part {
        Part::Packet(pes) => {
            if decoder.push(pes) {
                tell(decoder.text().clone());
            }
        }
        Part::Gap => decoder.reset(),
        Part::Pause => {}
    })
}

/// Subtitles, ready to be shown.
#[derive(Debug)]
pub enum Caption {
    Pictures(dvb::Picture),
    Page(Box<teletext::Screen>),
}

fn captions(
    demux: Demux,
    subtitle: &Subtitle,
    tell: impl Fn(Cue<Caption>) + Send + 'static,
) -> nn_dvb::Result<Reading> {
    match *subtitle {
        Subtitle::Dvb { pid, composition, ancillary, .. } => {
            let mut decoder = dvb::Decoder::new(composition, ancillary);
            read(demux, pid, move |part| match part {
                Part::Packet(pes) => {
                    for Cue { start, timeout, show } in decoder.push(pes) {
                        tell(Cue { start, timeout, show: show.map(Caption::Pictures) });
                    }
                }
                Part::Gap => decoder.reset(),
                Part::Pause => {}
            })
        }
        Subtitle::Teletext { pid, page, ref language, .. } => {
            let page = PageNumber::new(page).unwrap_or(PageNumber::FIRST);
            let mut subtitles = teletext::Subtitles::new(page, language);
            read(demux, pid, move |part| match part {
                Part::Packet(pes) => {
                    for Cue { start, timeout, show } in subtitles.push(pes) {
                        tell(Cue { start, timeout, show: show.map(|screen| Caption::Page(Box::new(screen))) });
                    }
                }
                Part::Gap => subtitles.reset(),
                Part::Pause => {}
            })
        }
    }
}

/// The subtitles of the running channel. They lie under all windows.
pub struct Subtitles {
    font: Rc<CellFont>,
    settings: teletext::Settings,
    reading: Option<Reading>,
    /// Tells the cues of this track from those of the one before.
    serial: u64,
    schedule: Schedule<Caption>,
    shown: Option<Caption>,
    renderer: Renderer,
    /// The screen shows them as they are.
    drawn: bool,
    /// What they cover.
    covered: Rect,
}

impl Subtitles {
    pub fn new(font: Rc<CellFont>, settings: teletext::Settings) -> Self {
        Self {
            font,
            settings,
            reading: None,
            serial: 0,
            schedule: Schedule::default(),
            shown: None,
            renderer: Renderer::new(),
            drawn: true,
            covered: Rect::default(),
        }
    }

    pub fn stop(&mut self) {
        self.reading = None;
        self.serial += 1;
        if self.schedule.reset().is_some() {
            self.shown = None;
            self.drawn = false;
        }
    }

    pub fn start(
        &mut self,
        demux: Demux,
        subtitle: &Subtitle,
        tell: impl Fn(u64, Cue<Caption>) + Send + 'static,
    ) -> nn_dvb::Result<()> {
        self.stop();
        let serial = self.serial;
        self.reading = Some(captions(demux, subtitle, move |cue| tell(serial, cue))?);
        Ok(())
    }

    /// Without a picture there is nothing to show them with.
    pub fn push(&mut self, serial: u64, cue: Cue<Caption>, now: Option<Pts>) {
        if let Some(now) = now.filter(|_| serial == self.serial) {
            self.schedule.push(cue, now);
        }
    }

    /// Something else was drawn, or everything was cleared.
    pub fn overdrawn(&mut self) {
        self.covered = Rect::default();
        self.drawn = self.shown.is_none();
    }

    pub fn tick(&mut self, now: Pts) {
        match self.schedule.due(now) {
            Some(Change::Show(caption)) => self.shown = Some(caption),
            Some(Change::Clear) => self.shown = None,
            None => return,
        }
        self.drawn = false;
    }

    /// How long nothing changes.
    pub fn next(&self, now: Pts) -> Option<Duration> {
        self.schedule.next(now)
    }

    pub fn draw(&mut self, canvas: &mut Canvas) {
        if std::mem::replace(&mut self.drawn, true) {
            return;
        }
        canvas.fill(std::mem::take(&mut self.covered), 0);
        let (width, height) = (canvas.width(), canvas.height());
        match &self.shown {
            None => {}
            Some(Caption::Pictures(picture)) => {
                for part in &picture.parts {
                    let (x, y, w, h) = picture.place(part, width as u32, height as u32);
                    let image = Image::new(part.width as usize, part.height as usize, part.pixels.clone());
                    canvas.blit(&image.scaled(w as usize, h as usize), x as i32, y as i32);
                    self.covered = self.covered.union(&Rect::new(x as i32, y as i32, w as i32, h as i32));
                }
            }
            Some(Caption::Page(screen)) => {
                let at = area((width as i32, height as i32));
                let frame = teletext::Frame::subtitles((**screen).clone(), &self.settings);
                self.renderer.invalidate();
                draw(&mut self.renderer, canvas, at, &frame, 0, &self.font);
                self.covered = Rect::new(at.x, at.y, at.w, at.h);
            }
        }
    }
}
