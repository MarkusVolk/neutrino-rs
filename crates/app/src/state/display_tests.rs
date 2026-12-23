use super::display::{Logo, On, Panel};
use super::drives::DriveOrder;
use super::menu_tests::open;
use super::over::Then;
use super::quick::Order;
use super::reception::Reception;
use super::tests::{state, with_programmes};
use super::*;

fn on(s: &State) -> On {
    s.on(&Reception { size: Some((1920, 1080)), is_wide: true, ..Reception::default() })
}

#[test]
fn channel_and_programme() {
    let Some(mut s) = state("display-channel") else { return };
    let now = 1_798_836_450;
    s.tick(Moment { now, right: true });
    s.start();
    let at = s.channels.iter().position(|id| Some(id.without_place()) == s.current().map(ChannelId::without_place));
    with_programmes(&mut s, at.unwrap(), &[(now - 600, 3600, "First"), (now + 3000, 1800, "Second")]);
    let on = on(&s);
    let channel = s.lists.channel(s.current().unwrap()).unwrap();
    assert_eq!((on.panel, on.number, on.service.as_str()), (Panel::Channel, channel.number, channel.display_name()));
    assert!(matches!(on.logo, Logo::Channel(..)));
    assert_eq!((on.title.as_str(), on.next.as_str(), on.progress), ("First", "Second", 16));
    assert_eq!(on.duration, "10/60\n10\n50\n60");
    assert_eq!(on.menu, None);
}

#[test]
fn a_film_and_standby() {
    let Some(mut s) = state("display-film") else { return };
    let info = nn_record::MovieInfo { channel_name: "One".into(), title: "A film".into(), ..Default::default() };
    s.play_film("/x.ts".into(), info, false, Duration::ZERO);
    let shown = on(&s);
    assert_eq!((shown.panel, shown.service.as_str(), shown.title.as_str()), (Panel::Film, "One", "A film"));
    s.go_to_standby(false);
    let shown = on(&s);
    assert!(shown.standby && shown.service == "STANDBY" && shown.menu.is_none());
}

#[test]
fn menus_say_what_is_chosen() {
    let Some(mut s) = open("display-menu", &["mainsettings.head"]) else { return };
    assert_eq!(on(&s).menu.as_deref(), Some("mainsettings.video"));
    // what only the viewer may read
    s.ask_only_viewer("secret", Then { yes: Order::Drive(DriveOrder::Turn(0)), no: None, late: None });
    assert_eq!(on(&s).menu.as_deref(), Some(""));
}
