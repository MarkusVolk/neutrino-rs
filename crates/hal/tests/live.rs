//! The whole way through libstb-hal: display, OSD, keys and live TV from a recorded stream.
//! Needs the surroundings that tools/check sets up, and does nothing without them.
use nn_hal::{AudioCodec, Error, Hal, Input, KeyEvent, KeyState, Live, Player, Rect, VideoCodec};
use std::io::Write;
use std::time::{Duration, Instant};

const BAR: u32 = 0xff20_4080;

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if let Some(v) = f() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no {what} within 20 s");
}

fn send_key(code: u16, value: i32) {
    let mut raw = vec![0u8; size_of::<libc::input_event>() - 8];
    raw.extend(1u16.to_ne_bytes());
    raw.extend(code.to_ne_bytes());
    raw.extend(value.to_ne_bytes());
    std::fs::File::options().write(true).open("/tmp/neutrino.input").unwrap().write_all(&raw).unwrap();
}

/// The colour in the middle of a rectangle given in tenths of the picture, as r, g, b.
fn colour(shot: &(Vec<u8>, usize, usize), x: usize, y: usize) -> [u8; 3] {
    let (data, w, h) = shot;
    let i = (h * y / 10 * w + w * x / 10) * 4;
    [data[i + 2], data[i + 1], data[i]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 40)
}

// one test: libstb-hal exists once per process
#[test]
fn plays_and_draws() {
    if std::env::var_os("HAL_TSDMX_FILE").is_none() {
        eprintln!("skipped, run tools/check");
        return;
    }
    let mut hal = Hal::open().unwrap();
    assert!(matches!(Hal::open(), Err(Error::Used)));

    let mut input = Input::open().unwrap();
    send_key(103, 1);
    send_key(103, 0);
    let keys = wait_for("key", || Some(input.wait(100).unwrap()).filter(|k| !k.is_empty()));
    assert_eq!(keys[0], KeyEvent { code: 103, state: KeyState::Down });

    assert_eq!(hal.video_size(), None);
    hal.set_volume(0);
    let live =
        Live { frontend: 0, pcr: 256, video: Some((256, VideoCodec::H264)), audio: Some((257, AudioCodec::Mpeg)) };
    // a second start is a zap
    for _ in 0..2 {
        assert!(hal.live_start(&live));
        assert_eq!(wait_for("picture", || hal.video_size()), (640, 360));
        hal.live_stop(true);
        // the size of the old picture would pass for the new one
        wait_for("end of the picture", || hal.video_size().is_none().then_some(()));
    }
    // quick zaps, none waits for its picture: the last one has to show
    for _ in 0..6 {
        assert!(hal.live_start(&live));
        std::thread::sleep(Duration::from_millis(40));
        hal.live_stop(false);
    }
    assert!(hal.live_start(&live));

    let (w, h) = {
        let (pixels, w, h, stride) = hal.osd();
        pixels.fill(0);
        for row in pixels.chunks_mut(stride).skip(h * 8 / 10).take(h / 10) {
            row[..w].fill(BAR);
        }
        (w as i32, h as i32)
    };
    hal.blit(Rect { x0: 0, y0: 0, x1: w, y1: h });
    // the stream is plain green: green above, the bar of the OSD below
    let mut seen = None;
    let shot = wait_for("video and OSD", || {
        hal.screenshot()
            .inspect(|s| {
                let now = Some((colour(s, 5, 3), colour(s, 5, 8), s.1, s.2));
                if now != seen {
                    eprintln!("video {:?}, bar {:?}, {}x{}", colour(s, 5, 3), colour(s, 5, 8), s.1, s.2);
                    seen = now;
                }
            })
            .filter(|s| near(colour(s, 5, 3), [0, 128, 0]) && near(colour(s, 5, 8), [0x20, 0x40, 0x80]))
    });
    assert!(shot.1 >= 640);

    // a film, on a thread of its own as in the program
    hal.live_stop(true);
    wait_for("end of the picture", || hal.video_size().is_none().then_some(()));
    let mut player = hal.player();
    let film = std::env::var("HAL_TSDMX_FILE").unwrap();
    let player = std::thread::spawn(move || {
        let cancelled = player.cancel();
        cancelled.cancel();
        assert!(player.open(&film, Duration::ZERO, false, ("", ""), None, &cancelled).is_err());
        let cancel = player.cancel();
        assert!(player.open("/nowhere/film.ts", Duration::ZERO, false, ("", ""), None, &cancel).is_err());

        let open = Instant::now();
        player.open(&film, Duration::from_secs(60), false, ("", ""), None, &cancel).unwrap();
        let near = |player: &Player, second: u64| {
            player.position().filter(|(at, _)| at.as_secs().abs_diff(second) <= 2).map(|(at, _)| at)
        };
        let paused = wait_for("start in the middle", || near(&player, 60));
        eprintln!("film open after {} ms", open.elapsed().as_millis());
        assert!(player.position().unwrap().1.as_secs().abs_diff(120) <= 1);
        let audio = player.audio();
        assert_eq!(audio.len(), 1, "{audio:?}");
        assert!(player.set_audio(audio[0].id) && player.set_audio(257));
        assert!(player.subtitles().is_empty() && player.chapters().is_empty() && player.titles().len() < 2);

        assert!(player.set_speed(1));
        wait_for("playing", || player.position().filter(|(at, _)| *at > paused + Duration::from_millis(200)));
        assert!(player.seek(Duration::from_secs(20)));
        wait_for("jump", || near(&player, 20));
        assert!(player.set_speed(16));
        wait_for("fast forward", || player.position().filter(|(at, _)| at.as_secs() > 40));
        assert!(player.set_speed(1) && player.seek(Duration::from_secs(118)));
        wait_for("end", || player.position().is_none().then_some(()));
        player.close();
        player
    })
    .join()
    .unwrap();
    drop(player);
    assert!(hal.live_start(&live));
    assert_eq!(wait_for("live TV after the film", || hal.video_size()), (640, 360));

    drop(hal);
    assert!(matches!(Hal::open(), Err(Error::Used)));
}
