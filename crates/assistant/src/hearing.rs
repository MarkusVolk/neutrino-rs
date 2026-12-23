//! What the viewer says into a microphone, written down by a server.

use crate::http::{Body, Cancel, Request, refusal};
use serde_json::Value;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub const RATE: u32 = 16_000;
/// A tenth of a second.
pub const CHUNK: usize = RATE as usize / 10;
/// All of these in chunks: the longest recording, how long to wait for the first word, and the pause at the end.
const MAX_LENGTH: usize = 300;
const MAX_WAIT: usize = 80;
const END_SILENCE: usize = 15;
/// A device may click when it starts.
const SKIPPED: usize = 3;
/// What speech has at least.
const MIN_SPEECH: f64 = 250.0;
const LOUD: i32 = 16_000;
const MAX_GAIN: i32 = 16;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub key: String,
    pub model: String,
    /// Empty for what the server hears.
    pub language: String,
}

/// Listens until the speaker pauses. Speech is what is clearly louder than the quietest moment so far.
#[derive(Default)]
pub struct Ear {
    samples: Vec<i16>,
    chunks: usize,
    silent: usize,
    floor: Option<f64>,
    has_speech: bool,
    /// From 0 to 100.
    level: u8,
}

impl Ear {
    /// Takes the next tenth of a second. False when there is nothing more to wait for.
    pub fn take(&mut self, chunk: &[i16]) -> bool {
        self.samples.extend_from_slice(chunk);
        let sum: f64 = chunk.iter().map(|&s| f64::from(s).powi(2)).sum();
        let loudness = (sum / chunk.len().max(1) as f64).sqrt();
        let decibels = 20.0 * (loudness.max(1.0) / 32_768.0).log10();
        self.level = ((decibels + 60.0) / 60.0 * 100.0).clamp(0.0, 100.0) as u8;
        self.chunks += 1;
        if self.chunks <= SKIPPED {
            return true;
        }
        let floor = self.floor.map_or(loudness, |floor| floor.min(loudness));
        self.floor = Some(floor);
        if loudness > (floor * 4.0).max(MIN_SPEECH) {
            self.has_speech = true;
            self.silent = 0;
        } else {
            self.silent += 1;
        }
        let is_over = if self.has_speech { self.silent >= END_SILENCE } else { self.chunks >= MAX_WAIT };
        !is_over && self.chunks < MAX_LENGTH
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn has_speech(&self) -> bool {
        self.has_speech
    }

    /// A quiet microphone is brought up, as the server hears it better then.
    fn wav(&self) -> Vec<u8> {
        let peak = self.samples.iter().map(|&s| i32::from(s).abs()).max().unwrap_or(0).max(1);
        let gain = (LOUD / peak).clamp(1, MAX_GAIN);
        let size = self.samples.len() as u32 * 2;
        let mut wav = Vec::with_capacity(44 + size as usize);
        wav.extend(b"RIFF");
        wav.extend((36 + size).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        // one channel of plain samples
        wav.extend([1u16, 1].map(u16::to_le_bytes).concat());
        wav.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
        wav.extend([2u16, 16].map(u16::to_le_bytes).concat());
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        wav.extend(self.samples.iter().flat_map(|&s| ((i32::from(s) * gain) as i16).to_le_bytes()));
        wav
    }

    /// The words, or none. `dir` is for the sound on its way.
    pub fn write_down(&self, config: &Config, dir: &Path, cancel: &Cancel) -> Result<String, String> {
        let file = File::new(dir, &self.wav()).map_err(|e| e.to_string())?;
        let mut fields = vec![("model", &*config.model), ("response_format", "json")];
        if !config.language.is_empty() {
            fields.push(("language", &*config.language));
        }
        let headers =
            if config.key.is_empty() { Vec::new() } else { vec![format!("Authorization: Bearer {}", config.key)] };
        let url = format!("{}/audio/transcriptions", config.url.trim_end_matches('/'));
        let body = Some(Body::Form(&fields, "speech.wav", "audio/wav", &file.0));
        let reply = Request { method: "POST", url: &url, headers, body, seconds: 120 }.send(cancel)?;
        let root: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        match root["text"].as_str().filter(|_| reply.status == 200) {
            Some(text) => Ok(text.trim().to_owned()),
            None => Err(refusal(&reply)),
        }
    }
}

/// What was said is nobody else's business and does not stay.
struct File(PathBuf);

impl File {
    fn new(dir: &Path, data: &[u8]) -> std::io::Result<Self> {
        let path = dir.join(format!("neutrino-speech-{}.wav", std::process::id()));
        // one that somebody else put there is not written to
        let _ = std::fs::remove_file(&path);
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        let this = Self(path);
        file.write_all(data)?;
        Ok(this)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::server;

    fn listen(ear: &mut Ear, loudness: i16, chunks: usize) -> usize {
        let chunk: Vec<i16> = (0..CHUNK).map(|i| if i % 2 == 0 { loudness } else { -loudness }).collect();
        (0..chunks).take_while(|_| ear.take(&chunk)).count()
    }

    #[test]
    fn a_pause_ends_it_and_so_does_nobody_speaking() {
        let mut ear = Ear::default();
        assert_eq!(listen(&mut ear, 20, 10), 10);
        assert_eq!(listen(&mut ear, 2000, 10), 10);
        assert!(ear.has_speech() && ear.level() > 50);
        assert_eq!(listen(&mut ear, 20, 100), END_SILENCE - 1);
        let mut ear = Ear::default();
        assert_eq!(listen(&mut ear, 20, 1000), MAX_WAIT - 1);
        assert!(!ear.has_speech());
        // who never stops is stopped
        let mut ear = Ear::default();
        listen(&mut ear, 20, 10);
        assert_eq!(listen(&mut ear, 2000, 1000), MAX_LENGTH - 11);
    }

    #[test]
    fn the_server_gets_the_sound_and_nothing_stays() {
        let dir = std::env::temp_dir().join(format!("nn-hearing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (url, asked) = server(vec![("200 OK", r#"{"text":" Lauter. "}"#.into()), ("500 No", String::new())]);
        let mut ear = Ear::default();
        listen(&mut ear, 100, 2);
        let wav = ear.wav();
        assert_eq!(wav.len(), 44 + 4 * CHUNK);
        assert_eq!(wav[44..46], 1600i16.to_le_bytes());
        let config =
            Config { url: format!("{url}/v1/"), key: "k".into(), model: "whisper-1".into(), language: "de".into() };
        let cancel = Cancel::default();
        assert_eq!(ear.write_down(&config, &dir, &cancel), Ok("Lauter.".into()));
        let (head, body) = asked.recv().unwrap();
        assert!(head.starts_with("POST /v1/audio/transcriptions ") && head.contains("Bearer k"));
        for part in ["name=\"language\"\r\n\r\nde\r\n", "filename=\"speech.wav\"", "audio/wav", "RIFF"] {
            assert!(body.contains(part), "{part}");
        }
        assert_eq!(ear.write_down(&config, &dir, &cancel), Err("HTTP 500".into()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir(&dir).unwrap();
    }
}
