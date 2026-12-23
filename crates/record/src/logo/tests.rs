use super::*;

const SIZE: (usize, usize) = (160, 100);

/// A picture that is another one each second, with or without a logo at the top right.
fn picture(second: u32, logo: bool) -> Luma {
    let (width, height) = SIZE;
    let mut pixels = vec![0; width * height];
    // broad bars that wander
    for (at, pixel) in pixels.iter_mut().enumerate() {
        let x = at % width + second as usize * 7;
        *pixel = if (x / 23).is_multiple_of(2) { 60 } else { 110 };
    }
    if logo {
        for y in 5..15 {
            for x in 130..150 {
                pixels[y * width + x] = if (x / 3 + y / 3).is_multiple_of(2) { 250 } else { 0 };
            }
        }
    }
    Luma { width, height, pixels }
}

/// As ffmpeg sends them.
fn film(seconds: u32, logo: impl Fn(u32) -> bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    for second in 0..seconds {
        // each second picture is the one before again
        let picture = picture(second / 2 * 2, logo(second / 2 * 2));
        write!(bytes, "P5\n{} {}\n255\n", picture.width, picture.height).unwrap();
        bytes.extend(picture.pixels);
    }
    bytes
}

#[test]
fn a_break_is_where_the_logo_is_missing() {
    let dir = std::env::temp_dir().join(format!("nn-logo-{}", std::process::id()));
    let kept = dir.join("logos/1234.pgm");
    // a trailer with the logo in the break, and a dark scene of ten seconds elsewhere
    let has_logo =
        |second| !(600..900).contains(&second) && !(200..210).contains(&second) || (700..708).contains(&second);
    let film = film(1500, has_logo);
    let samples = samples(&mut &film[..]).unwrap();
    assert_eq!(samples.len(), 750);
    let found = find(&samples, &kept);
    let [found_one] = found[..] else { panic!("{found:?}") };
    assert!(
        found_one.start.abs_diff(600) <= 12 && (found_one.start + found_one.length).abs_diff(900) <= 12,
        "{found:?}"
    );
    // the next time it is known
    let logo = Logo::load(&kept).unwrap();
    assert_eq!((logo.corner, logo.size), (1, SIZE));
    assert_eq!(find(&samples, &kept), found);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nothing_where_there_is_no_logo() {
    let film = film(600, |_| false);
    let samples = samples(&mut &film[..]).unwrap();
    assert!(Logo::learn(&samples).is_none());
    assert!(find(&samples, Path::new("/nonexistent/logo.pgm")).is_empty());
    assert!(find(&[], Path::new("/nonexistent/logo.pgm")).is_empty());
}

#[test]
fn a_frame_that_stands_still_belongs_to_the_break() {
    let framed = |second: u32, bar: u8| {
        let mut picture = picture(second, false);
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                if x < SIZE.0 / BORDER || y >= SIZE.1 - SIZE.1 / BORDER {
                    picture.pixels[y * SIZE.0 + x] = bar;
                }
            }
        }
        picture
    };
    assert!(framed(2, 90).is_framed(&framed(1, 90)));
    assert!(!framed(2, 10).is_framed(&framed(1, 10)), "black bars");
    assert!(!picture(2, false).is_framed(&picture(1, false)));
    let sample = |(second, is_framed)| Sample { second, size: SIZE, corners: Default::default(), is_framed };
    let until = |framed: std::ops::Range<u32>| {
        let samples: Vec<Sample> = (0..200).map(|second| sample((second, framed.contains(&second)))).collect();
        framed_until(&samples, 100)
    };
    assert_eq!([until(98..121), until(110..130), until(0..0)], [120, 100, 100]);
}

#[test]
fn what_is_no_picture() {
    assert!(Luma::read(&mut &b""[..]).unwrap().is_none());
    for bytes in [&b"P6\n2 2\n255\n0000"[..], b"P5\n2 2\n255\n000", b"P5\n99999 2\n255\n", b"P5\n2", b"garbage"] {
        assert!(Luma::read(&mut &bytes[..]).is_err(), "{bytes:?}");
    }
}
