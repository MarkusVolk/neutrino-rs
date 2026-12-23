//! Reads texts aloud with eSpeak NG. Its library and that of ALSA are looked for when the first text comes; a box
//! without them stays silent.

mod library;

use library::{Espeak, Sound};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Gives `take` what a microphone hears, always so many samples, until it answers false.
pub fn listen(device: &str, rate: u32, chunk: usize, mut take: impl FnMut(&[i16]) -> bool) -> Result<(), String> {
    let device = std::ffi::CString::new(device).map_err(|e| e.to_string())?;
    let sound = Sound::open()?;
    let microphone = sound.microphone(&device, rate)?;
    let mut samples = vec![0; chunk];
    while microphone.read(&mut samples) {
        if !take(&samples) {
            return Ok(());
        }
    }
    Err("the microphone does not go on".into())
}

/// How it is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    /// ISO 639-1.
    pub language: String,
    /// From 1, slow, to 10.
    pub rate: i64,
}

impl Voice {
    fn words_a_minute(&self) -> i32 {
        105 + 35 * self.rate.clamp(1, 10) as i32
    }
}

struct Said {
    text: String,
    voice: Voice,
    /// Something newer may still come.
    due: Instant,
}

#[derive(Default)]
struct Desk {
    next: Option<Said>,
    ends: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    wake: Condvar,
    /// Another number ends what is being said.
    turn: AtomicU32,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is due, and its turn; None at the end.
    fn wait(&self) -> Option<(Said, u32)> {
        let mut desk = self.desk();
        loop {
            if desk.ends {
                return None;
            }
            let now = Instant::now();
            desk = match desk.next.take_if(|said| said.due <= now) {
                Some(said) => return Some((said, self.turn.load(Ordering::Relaxed))),
                None => match &desk.next {
                    Some(said) => {
                        let time = said.due - now;
                        self.wake.wait_timeout(desk, time).unwrap_or_else(PoisonError::into_inner).0
                    }
                    None => self.wake.wait(desk).unwrap_or_else(PoisonError::into_inner),
                },
            };
        }
    }
}

/// Says one text at a time; a newer one takes its place.
#[derive(Default)]
pub struct Speaker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Speaker {
    pub fn say(&mut self, text: String, voice: Voice, delay: Duration) {
        let mut desk = self.shared.desk();
        self.shared.turn.fetch_add(1, Ordering::Relaxed);
        desk.next = Some(Said { text, voice, due: Instant::now() + delay });
        drop(desk);
        self.shared.wake.notify_all();
        if self.thread.is_none() {
            let shared = self.shared.clone();
            let thread = std::thread::Builder::new().name("speech".into()).spawn(move || {
                if let Err(e) = work(&shared) {
                    eprintln!("[speech] {e}");
                }
            });
            self.thread = thread.inspect_err(|e| eprintln!("[speech] {e}")).ok();
        }
    }

    /// Nobody wants to hear the rest.
    pub fn stop(&self) {
        let mut desk = self.shared.desk();
        desk.next = None;
        self.shared.turn.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop();
        self.shared.desk().ends = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn work(shared: &Shared) -> Result<(), String> {
    let mut espeak = Espeak::open()?;
    let sound = Sound::open()?;
    while let Some((said, turn)) = shared.wait() {
        let device = match sound.device(espeak.sample_rate()) {
            Ok(device) => device,
            Err(e) => {
                eprintln!("[speech] {e}");
                continue;
            }
        };
        let goes_on = || shared.turn.load(Ordering::Relaxed) == turn;
        espeak.set_voice(&said.voice.language, said.voice.words_a_minute());
        espeak.speak(&said.text, &mut |samples| goes_on() && device.write(samples, &goes_on));
        device.end(goes_on());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(language: &str) -> Voice {
        Voice { language: language.into(), rate: 2 }
    }

    #[test]
    fn only_the_newest_is_said() {
        let shared = Shared::default();
        let now = Instant::now();
        let said = |text: &str, due| Some(Said { text: text.into(), voice: voice("en"), due });
        shared.desk().next = said("first", now + Duration::from_secs(60));
        shared.desk().next = said("second", now + Duration::from_millis(20));
        assert_eq!(shared.wait().unwrap().0.text, "second");
        assert!(now.elapsed() >= Duration::from_millis(20));
        shared.desk().ends = true;
        assert!(shared.wait().is_none());
    }

    #[test]
    fn rates() {
        assert_eq!([1, 2, 10, 99].map(|rate| Voice { rate, ..voice("en") }.words_a_minute()), [140, 175, 455, 455]);
    }

    /// Without a sound device, and only where eSpeak NG is there.
    #[test]
    fn a_text_becomes_sound() {
        let Ok(mut espeak) = Espeak::open() else { return };
        assert!(espeak.sample_rate() >= 8000);
        espeak.set_voice("de", 175);
        let mut count = 0;
        espeak.speak("Guten Tag", &mut |samples| {
            count += samples.len();
            true
        });
        assert!(count > espeak.sample_rate() as usize / 4, "{count}");
        // it can be cut off
        let mut calls = 0;
        espeak.speak("Guten Tag, guten Tag, guten Tag", &mut |_| {
            calls += 1;
            false
        });
        assert_eq!(calls, 1);
    }
}
