//! The two libraries, as far as they are used.

use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_short, c_uint, c_ulong, c_void};
use std::ptr::null_mut;

struct Library(*mut c_void);

impl Library {
    fn open(name: &CStr) -> Result<Self, String> {
        // SAFETY: a name with its end; the libraries do nothing but set up their own data when they are loaded
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() { Err(format!("no {}", name.to_string_lossy())) } else { Ok(Self(handle)) }
    }

    fn find(&self, name: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: the library is open
        let at = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        if at.is_null() { Err(format!("no function {}", name.to_string_lossy())) } else { Ok(at) }
    }
}

/// A function of a library with the type of the field it goes to. The libraries are never closed.
macro_rules! find {
    ($library:expr, $name:literal) => {{
        let at = $library.find($name)?;
        // SAFETY: the types below are those of the headers of the library
        #[allow(clippy::missing_transmute_annotations)]
        unsafe {
            std::mem::transmute(at)
        }
    }};
}

const OK: c_int = 0;

// --- eSpeak NG ---

const SYNCHRONOUS: c_int = 2;
const RATE: c_int = 1;
const BY_CHARACTER: c_int = 1;
const UTF8: c_uint = 1;

/// The beginning of `espeak_EVENT`.
#[repr(C)]
struct Event {
    kind: c_int,
    id: c_uint,
    text_position: c_int,
    length: c_int,
    audio_position: c_int,
    sample: c_int,
    user_data: *mut c_void,
}

type Callback = extern "C" fn(*mut c_short, c_int, *mut Event) -> c_int;
type Take<'a> = &'a mut dyn FnMut(&[i16]) -> bool;

pub struct Espeak {
    set_voice: unsafe extern "C" fn(*const c_char) -> c_int,
    set_parameter: unsafe extern "C" fn(c_int, c_int, c_int) -> c_int,
    synth: unsafe extern "C" fn(*const c_void, usize, c_uint, c_int, c_uint, c_uint, *mut c_uint, *mut c_void) -> c_int,
    terminate: unsafe extern "C" fn() -> c_int,
    sample_rate: u32,
    language: String,
}

/// Gets the sound bit by bit; what `user_data` points to is a `Take`.
extern "C" fn arrived(samples: *mut c_short, count: c_int, events: *mut Event) -> c_int {
    let count = usize::try_from(count).unwrap_or(0);
    if samples.is_null() || count == 0 || events.is_null() {
        return 0;
    }
    // SAFETY: called from within `Espeak::speak`, which gave the pointer and waits, with `count` samples
    let (take, samples) =
        unsafe { (&mut *(*events).user_data.cast::<Take>(), std::slice::from_raw_parts(samples, count)) };
    c_int::from(!take(samples))
}

impl Espeak {
    pub fn open() -> Result<Self, String> {
        let library = Library::open(c"libespeak-ng.so.1")?;
        let initialize: unsafe extern "C" fn(c_int, c_int, *const c_char, c_int) -> c_int =
            find!(library, c"espeak_Initialize");
        let set_callback: unsafe extern "C" fn(Callback) = find!(library, c"espeak_SetSynthCallback");
        let mut espeak = Self {
            set_voice: find!(library, c"espeak_SetVoiceByName"),
            set_parameter: find!(library, c"espeak_SetParameter"),
            synth: find!(library, c"espeak_Synth"),
            terminate: find!(library, c"espeak_Terminate"),
            sample_rate: 0,
            language: String::new(),
        };
        // SAFETY: the first calls, in the order the header asks for
        let rate = unsafe { initialize(SYNCHRONOUS, 0, std::ptr::null(), 0) };
        espeak.sample_rate = u32::try_from(rate).unwrap_or(0);
        if espeak.sample_rate == 0 {
            return Err("eSpeak NG did not start".into());
        }
        // SAFETY: as above
        unsafe { set_callback(arrived) };
        Ok(espeak)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn set_voice(&mut self, language: &str, words_a_minute: i32) {
        if self.language != language
            && let Ok(name) = CString::new(language)
            // SAFETY: a text with its end, which is copied
            && unsafe { (self.set_voice)(name.as_ptr()) } == OK
        {
            self.language = language.to_owned();
        }
        // SAFETY: numbers only
        unsafe { (self.set_parameter)(RATE, words_a_minute, 0) };
    }

    /// Gives the sound to `take` until it answers false. Returns when all is said.
    pub fn speak(&mut self, text: &str, mut take: Take) {
        let Ok(text) = CString::new(text.replace('\0', " ")) else { return };
        let size = text.as_bytes_with_nul().len();
        let user_data = (&raw mut take).cast();
        // SAFETY: in the synchronous mode the text and `take` are used only until this returns
        unsafe { (self.synth)(text.as_ptr().cast(), size, 0, BY_CHARACTER, 0, UTF8, null_mut(), user_data) };
    }
}

impl Drop for Espeak {
    fn drop(&mut self) {
        // SAFETY: nothing is being said, as `speak` borrows
        unsafe { (self.terminate)() };
    }
}

// --- ALSA ---

const PLAYBACK: c_int = 0;
const CAPTURE: c_int = 1;
const S16_LE: c_int = 2;
const INTERLEAVED: c_int = 3;
/// In microseconds. Longer than this nothing is heard after a key.
const LATENCY: c_uint = 100_000;

type Pcm = *mut c_void;

pub struct Sound {
    open: unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int,
    set_params: unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    write: unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long,
    read: unsafe extern "C" fn(Pcm, *mut c_void, c_ulong) -> c_long,
    recover: unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int,
    drain: unsafe extern "C" fn(Pcm) -> c_int,
    drop: unsafe extern "C" fn(Pcm) -> c_int,
    close: unsafe extern "C" fn(Pcm) -> c_int,
}

/// Open for one text, so that others can have it otherwise.
pub struct Device<'a> {
    sound: &'a Sound,
    pcm: Pcm,
    is_good: Cell<bool>,
}

impl Sound {
    pub fn open() -> Result<Self, String> {
        let library = Library::open(c"libasound.so.2")?;
        Ok(Self {
            open: find!(library, c"snd_pcm_open"),
            set_params: find!(library, c"snd_pcm_set_params"),
            write: find!(library, c"snd_pcm_writei"),
            read: find!(library, c"snd_pcm_readi"),
            recover: find!(library, c"snd_pcm_recover"),
            drain: find!(library, c"snd_pcm_drain"),
            drop: find!(library, c"snd_pcm_drop"),
            close: find!(library, c"snd_pcm_close"),
        })
    }

    pub fn device(&self, sample_rate: u32) -> Result<Device<'_>, String> {
        self.open_device(c"default", PLAYBACK, sample_rate, LATENCY)
    }

    pub fn microphone(&self, name: &CStr, sample_rate: u32) -> Result<Device<'_>, String> {
        self.open_device(name, CAPTURE, sample_rate, 2 * LATENCY)
    }

    fn open_device(&self, name: &CStr, way: c_int, rate: u32, latency: c_uint) -> Result<Device<'_>, String> {
        let mut pcm = null_mut();
        // SAFETY: a place for the handle and a name with its end
        if unsafe { (self.open)(&raw mut pcm, name.as_ptr(), way, 0) } != OK || pcm.is_null() {
            return Err("no sound device".into());
        }
        // from here on it is closed when it goes
        let device = Device { sound: self, pcm, is_good: Cell::new(true) };
        // SAFETY: the handle is open
        match unsafe { (self.set_params)(pcm, S16_LE, INTERLEAVED, 1, rate, 1, latency) } {
            OK => Ok(device),
            error => Err(format!("the sound device refuses ({error})")),
        }
    }
}

impl Device<'_> {
    /// Waits as long as the sound needs. False if there is no use in going on.
    pub fn write(&self, mut samples: &[i16], goes_on: &dyn Fn() -> bool) -> bool {
        while !samples.is_empty() && goes_on() {
            // SAFETY: the handle is open, and a frame is one sample
            let mut done = unsafe { (self.sound.write)(self.pcm, samples.as_ptr().cast(), samples.len() as c_ulong) };
            if done < 0 {
                // SAFETY: as above
                done = unsafe { (self.sound.recover)(self.pcm, done as c_int, 1) }.into();
            }
            if done < 0 {
                self.is_good.set(false);
                return false;
            }
            samples = &samples[samples.len().min(done as usize)..];
        }
        goes_on()
    }

    /// Fills all of it. False if the device is of no use any more.
    pub fn read(&self, samples: &mut [i16]) -> bool {
        let mut at = 0;
        while at < samples.len() {
            let rest = &mut samples[at..];
            // SAFETY: the handle is open, and a frame is one sample
            let mut done = unsafe { (self.sound.read)(self.pcm, rest.as_mut_ptr().cast(), rest.len() as c_ulong) };
            if done < 0 {
                // SAFETY: as above
                done = unsafe { (self.sound.recover)(self.pcm, done as c_int, 1) }.into();
            }
            if done < 0 {
                return false;
            }
            at += done as usize;
        }
        true
    }

    /// All of it is heard, or nothing more.
    pub fn end(self, is_whole: bool) {
        let end = if is_whole && self.is_good.get() { self.sound.drain } else { self.sound.drop };
        // SAFETY: the handle is open
        unsafe { end(self.pcm) };
    }
}

impl Drop for Device<'_> {
    fn drop(&mut self) {
        // SAFETY: opened by `Sound::device` and closed only here
        unsafe { (self.sound.close)(self.pcm) };
    }
}
