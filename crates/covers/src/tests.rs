use super::title::{compare, episode, parts, year};
use super::*;
use std::cell::RefCell;

#[test]
fn titles() {
    assert_eq!(compare("Die Anstalt", "Anstalt"), Match::Same);
    assert_eq!(compare("Terra X – Das alte Rom", "Terra X"), Match::Part);
    assert_eq!(compare("Rosenhof 2", "Rosenhof"), Match::No);
    assert_eq!(compare("Krimi - Der lange Abschied", "Der lange Abschied"), Match::Part);
    assert_eq!(compare("Tagesschau", "Sportschau"), Match::No);
    assert_eq!(year("Spielfilm, Deutschland 1998\nEin Text"), Some(1998));
    assert_eq!(year("Folge 1234567"), None);
    assert_eq!(episode("Krimi: Der Fall", None), Some(("Krimi", "Der Fall")));
    assert_eq!(episode("Der Fall - Ein Krimi", Some("Ein Krimi")), Some(("Ein Krimi", "Der Fall")));
    assert_eq!(episode("Der Fall", None), None);
    assert_eq!(parts("Der Fall (2020) | Krimi · Folge").collect::<Vec<_>>(), ["derfall", "krimi", "folge"]);
}

#[test]
fn channels_and_their_libraries() {
    let of = |name| Library::of(name);
    assert_eq!(of("Das Erste HD"), Some(Library::Ard));
    assert_eq!(of("ZDFneo HD"), Some(Library::Zdf));
    assert_eq!(of("arte HD"), Some(Library::Arte));
    assert_eq!(of("RTL Television"), None);
}

/// Answers by the first part that is in the address, and notes what was asked.
fn searched(info: &MovieInfo, answers: &[(&str, &str)], taken: &str) -> (Option<&'static str>, Option<Found>, String) {
    let asked = RefCell::new(String::new());
    let load = |address: &str| {
        asked.borrow_mut().push_str(&format!("{address}\n"));
        let answer = answers.iter().find(|(part, _)| address.contains(part));
        answer.map(|(_, answer)| answer.as_bytes().to_vec()).ok_or(io::Error::from(ErrorKind::NotFound))
    };
    let mut covers = Covers::new(std::env::temp_dir().join(format!("nn-no-posters-{}", std::process::id())));
    // nothing is written, as no poster is found
    let access = Access { key: "secret".into(), language: "de".into() };
    let mut take = |address: &str| address.contains(taken);
    let (source, found) = covers.search(info, &Net { load: &load }, Some(&access), &mut take);
    (source, found, asked.into_inner())
}

fn info(channel: &str, title: &str) -> MovieInfo {
    MovieInfo { channel_name: channel.into(), title: title.into(), ..MovieInfo::default() }
}

const FILM_1998: &str = r#"{"results":[{"media_type":"movie","title":"Der Fall","poster_path":"/fall.jpg",
    "release_date":"1998-02-01","genre_ids":[18]}]}"#;

#[test]
fn a_film_needs_its_year_where_a_library_is_asked() {
    let (source, found, _) = searched(&info("RTL", "Der Fall"), &[("search/multi", FILM_1998)], "/fall.jpg");
    assert_eq!((source, found.unwrap().year), (Some("TMDB"), Some(1998)));
    let (source, found, _) = searched(&info("ZDF", "Der Fall"), &[("search/multi", FILM_1998)], "/fall.jpg");
    assert_eq!((source, found), (None, None));
    let with_year = MovieInfo { subtitle: "Spielfilm 1999".into(), ..info("ZDF", "Der Fall") };
    let (source, ..) = searched(&with_year, &[("search/movie", FILM_1998)], "/fall.jpg");
    assert_eq!(source, Some("TMDB"));
}

#[test]
fn the_library_comes_first() {
    let show = r#"{"teasers":[{"type":"show","shortTitle":"Der Fall",
        "images":{"aspect3x4":{"src":"https://api.ardmediathek.de/x/{width}"}}}]}"#;
    let series = r#"{"results":[{"media_type":"tv","name":"Der Fall","poster_path":"/tv.jpg","genre_ids":[99]}]}"#;
    let answers = [("search/grouping", show), ("search/multi", series)];
    let (source, found, asked) = searched(&info("ZDF HD", "Der Fall (3/4)"), &answers, "");
    assert_eq!(source, Some("library"));
    let found = found.unwrap();
    assert!(found.is_series && found.is_documentary);
    assert!(asked.contains("searchString=Der%20Fall\n"));
    // what cannot be loaded is not the end
    let (source, ..) = searched(&info("ZDF HD", "Der Fall"), &answers, "/tv.jpg");
    assert_eq!(source, Some("TMDB"));
}

#[test]
fn a_series_by_the_beginning_of_the_title() {
    let series = r#"{"results":[{"name":"Anna Berg","original_language":"de","poster_path":"/a.jpg","genre_ids":[]}]}"#;
    let (source, found, _) = searched(
        &info("RTL", "Anna Berg und der Tote"),
        &[("search/tv?api_key=secret&language=de&query=Anna%20Berg&", ""), ("query=Anna%20Berg", series)],
        "/a.jpg",
    );
    assert_eq!((source, found.unwrap().name.as_str()), (Some("TMDB"), "Anna Berg"));
}

#[test]
fn pictures_only_from_where_they_belong() {
    let net = Net { load: &|_| Ok(vec![1]) };
    assert!(net.picture("https://api.ardmediathek.de/image?w=600").is_some());
    assert!(net.picture("https://image.tmdb.org/t/p/w342/a.jpg").is_some());
    for address in
        ["http://image.tmdb.org/a", "https://notarte.tv/a", "https://localhost/arte.tv", "file:///etc/passwd"]
    {
        assert!(net.picture(address).is_none(), "{address}");
    }
}

#[test]
fn sizes_of_jpegs() {
    let head = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 17, 8, 0x01, 0x40, 0x02, 0x00, 3];
    assert_eq!(jpeg_size(&head), Some((0x200, 0x140)));
    assert_eq!(jpeg_size(&head[..10]), None);
}

#[test]
fn a_frame_of_the_recording_made_upright() {
    let dir = std::env::temp_dir().join(format!("nn-covers-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let movie = dir.join("Der_Fall.ts");
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=5", "-t", "8"])
        .arg(&movie)
        .status();
    if made.is_ok_and(|status| status.success()) {
        let mut covers = Covers::new(dir.join("posters"));
        let net = Net { load: &|_| Err(ErrorKind::NotFound.into()) };
        let mut job = Job { movie: movie.clone(), begins: true };
        assert_eq!(covers.fetch(&job, &net, None).unwrap(), None);
        job.begins = false;
        assert_eq!(covers.fetch(&job, &net, None).unwrap(), Some("frame"));
        assert_eq!(jpeg_size(&fs::read(cover_of(&movie)).unwrap()), Some((600, 900)));
        // there is one now
        assert_eq!(covers.fetch(&job, &net, None).unwrap(), None);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }
    fs::remove_dir_all(dir).unwrap();
}
