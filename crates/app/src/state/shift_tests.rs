use super::tests::{TUNER, pmt, with_timers, zapped};
use super::*;
use crate::films::{News as FilmNews, Order as FilmOrder};
use crate::recorder::News;
use nn_dvb::psi::AudioCodec;

/// With a channel that is on.
fn live(name: &str) -> Option<State> {
    let mut s = with_timers(name)?;
    let channel = s.current().unwrap();
    s.found(channel, TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false)]));
    s.layers.clear();
    Some(s)
}

fn begun(effects: &[Effect]) -> Option<u32> {
    effects.iter().find_map(|e| if let Effect::Record(id, _) = e { Some(*id) } else { None })
}

fn opened(effects: &[Effect]) -> Option<crate::films::Film> {
    let film = |e: &Effect| if let Effect::Film(FilmOrder::Open(_, film)) = e { Some(film.clone()) } else { None };
    effects.iter().find_map(film)
}

/// Held once, so that the file is there, and running again.
fn with_tape(name: &str) -> Option<(State, u32)> {
    let mut s = live(name)?;
    let id = begun(&s.act(Action::PlayPause)).unwrap();
    s.recording_news(News::Started(id, "/x/a_temp.ts".into()));
    s.live_goes_on(true);
    Some((s, id))
}

#[test]
fn live_tv_is_held_and_goes_on() {
    let Some(mut s) = live("held") else { return };
    let effects = s.act(Action::PlayPause);
    let id = begun(&effects).unwrap();
    assert!(effects[0] == Effect::Hold && is_shift(id));
    let (job, _) = s.recording_job(id, pmt(&[(0x101, AudioCodec::Mpeg, false)])).unwrap();
    assert_eq!(job.kind, nn_record::Kind::Timeshift);
    assert!(s.live_held(Some(Duration::from_millis(500))).is_empty());
    assert!(s.recording_news(News::Started(id, "/x/a_temp.ts".into())).is_empty() && !s.is_recording());
    assert!(matches!(s.act(Action::PlayPause)[..], [Effect::GoOn(needed)] if needed >= Duration::from_millis(500)));
    // it was read far enough
    assert!(s.live_goes_on(true).is_empty() && !s.is_held());
    assert_eq!(s.act(Action::Stop)[0], Effect::CatchUp);
    // then the key does what it does without a timeshift
    s.act(Action::Back);
    s.act(Action::Stop);
    assert!(matches!(s.top(), Some(Content::Told(_))));
}

#[test]
fn what_was_not_read_is_in_the_file() {
    let Some(mut s) = live("held-long") else { return };
    let id = begun(&s.act(Action::PlayPause)).unwrap();
    s.live_held(Some(Duration::ZERO));
    s.act(Action::PlayPause);
    // it is not there yet
    assert_eq!(opened(&s.live_goes_on(false)), None);
    let film = opened(&s.recording_news(News::Started(id, "/x/a_temp.ts".into()))).unwrap();
    assert!(film.growing && film.address == "/x/a_temp.ts" && film.start < Duration::from_secs(1));
    // back to live TV, while the file goes on
    let effects = s.act(Action::Stop);
    assert!(effects.contains(&Effect::Film(FilmOrder::Close)) && zapped(&effects) == s.current());
    assert!(!effects.iter().any(|e| matches!(e, Effect::DiscardRecording(_) | Effect::FindFilms(_))));
}

#[test]
fn a_picture_that_cannot_be_held() {
    let Some(mut s) = live("not-held") else { return };
    let id = begun(&s.act(Action::PlayPause)).unwrap();
    assert!(s.live_held(None).is_empty());
    s.recording_news(News::Started(id, "/x/a_temp.ts".into()));
    let film = s.films;
    // the player stands there
    let effects = s.film_news(FilmNews::Opened(film, Box::default()));
    assert!(effects.contains(&Effect::Film(FilmOrder::Speed(0))));
}

#[test]
fn back_and_forward_in_time() {
    let Some((mut s, _)) = with_tape("back") else { return };
    s.shift.run_tape().unwrap().since -= Duration::from_secs(600);
    let film = opened(&s.act(Action::SeekBack)).unwrap();
    assert_eq!(film.start.as_secs(), 540);
    s.film_news(FilmNews::Opened(s.films, Box::default()));
    // three minutes with the second press
    s.act(Action::SeekBack);
    s.act(Action::SeekBack);
    let jumped = s.finish_jump();
    assert!(jumped.iter().any(|e| matches!(e, Effect::Film(FilmOrder::Seek(to)) if to.as_secs() == 360)), "{jumped:?}");
    // past the end there is live TV
    for _ in 0..3 {
        s.act(Action::SeekForward);
    }
    assert_eq!(zapped(&s.finish_jump()), s.current());
}

#[test]
fn another_channel_ends_it() {
    let Some((mut s, id)) = with_tape("shift-zap") else { return };
    s.zap_to(1);
    let effects = s.found(s.channels[1], TUNER, pmt(&[(0x101, AudioCodec::Mpeg, false)]));
    assert!(effects.contains(&Effect::DiscardRecording(id)));
    // and so does standby
    let Some((mut s, id)) = with_tape("shift-standby") else { return };
    assert!(s.go_to_standby(false).contains(&Effect::DiscardRecording(id)));
}

#[test]
fn it_becomes_a_recording() {
    let Some((mut s, id)) = with_tape("keep") else { return };
    s.act(Action::Command("record".into()));
    assert!(matches!(s.top(), Some(Content::Ask { .. })));
    let effects = s.act(Action::Confirm);
    let keep = |e: &Effect| {
        if let Effect::KeepShift { from, to, from_start } = e { Some((*from, *to, *from_start)) } else { None }
    };
    let (from, to, from_start) = effects.iter().find_map(keep).unwrap();
    assert!(from == id && from_start && !is_shift(to));
    s.recording_news(News::Kept(from, to, Ok("/x/A.ts".into())));
    assert!(s.is_recording() && s.shift.run_tape().is_none());
    // the viewer can still go back in it
    s.layers.clear();
    assert_eq!(opened(&s.act(Action::SeekBack)).unwrap().address, "/x/A.ts");

    // it cannot be kept, so a new one starts
    let Some((mut s, id)) = with_tape("not-kept") else { return };
    s.act(Action::Command("record".into()));
    assert!(!s.select("cancel").unwrap().iter().any(|e| keep(e).is_some()));
    s.act(Action::Command("record".into()));
    let effects = s.select("no").unwrap();
    let (_, to, from_start) = effects.iter().find_map(keep).unwrap();
    assert!(!from_start);
    let effects = s.recording_news(News::Kept(id, to, Err("no".into())));
    assert_eq!(begun(&effects), Some(to));
}

#[test]
fn a_file_that_ends_is_played_to_its_end() {
    let Some((mut s, id)) = with_tape("play-out") else { return };
    s.act(Action::SeekBack);
    s.film_news(FilmNews::Opened(s.films, Box::default()));
    assert!(s.recording_news(News::Broke(id)).contains(&Effect::StopRecording(id)));
    let effects = s.film_news(FilmNews::Ended(s.films));
    assert!(effects.contains(&Effect::DeleteFilm("/x/a_temp.ts".into())) && zapped(&effects) == s.current());
}
