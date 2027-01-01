use super::manage::{Found, ManageJob, ManageNews, ThemeOrder, put_theme, theme_of};
use super::scan_tests::{Dir, choose, service_page, tuners};
use super::*;
use nn_dvb::tuners::Delivery;

const RED: &str = "menu_Head_red=100\nmenu_Head_green=0\nmenu_Head_blue=0\nrounded_corners=1\n";

fn settings_page(name: &str) -> Option<(State, Dir)> {
    let (mut s, dir) = service_page(name, tuners(Delivery::Dvbs))?;
    put_theme(&mut s.settings, "Plain", "");
    s.act(Action::Back);
    choose(&mut s, "mainsettings.head");
    Some((s, dir))
}

fn job(effects: Vec<Effect>) -> ManageJob {
    let job = effects.into_iter().find_map(|e| if let Effect::Manage(job) = e { Some(job) } else { None });
    job.expect("nothing is done")
}

#[test]
fn another_theme_is_seen_at_once() {
    let Some((mut s, _dir)) = settings_page("manage-theme") else { return };
    choose(&mut s, "mainsettings.osd");
    choose(&mut s, "colormenu.menucolors");
    assert!(choose(&mut s, "colormenu.themeselect").contains(&Effect::Theme(ThemeOrder::List)));
    let theme = |name: &str, own| Found { name: name.into(), path: format!("/{name}").into(), own };
    let themes = vec![theme("Plain", false), theme("Red", true)];
    s.show_themes(themes.clone());
    assert!(s.screen_text().contains("Plain = theme.current"), "{}", s.screen_text());
    assert!(choose(&mut s, "Red").contains(&Effect::Theme(ThemeOrder::Take(theme("Red", true)))));
    let layers = s.layers.len();
    s.take_theme("Red", RED);
    s.show_themes(themes);
    assert_eq!(s.layers.len(), layers);
    assert!(s.screen_text().contains("Red = theme.current"));
    assert!(s.theme().rounded_corners && s.theme().head[0] & 0xff_ffff == 0xfe_0000, "{:x}", s.theme().head[0]);

    let file = s.theme_file();
    assert!(file.contains("menu_Head_red=100\n") && !file.contains("language"));
    assert_eq!(nn_ui::Theme::parse(&file), *s.theme());
    choose(&mut s, "colorthememenu.save");
    assert!(s.input("mine").unwrap().contains(&Effect::Theme(ThemeOrder::Save("mine.theme".into()))));
}

#[test]
fn a_colour_goes_by_steps() {
    let Some((mut s, _dir)) = settings_page("manage-colour") else { return };
    choose(&mut s, "mainsettings.osd");
    choose(&mut s, "colormenu.menucolors");
    choose(&mut s, "colormenu.background");
    let before = s.theme().head[0];
    s.act(Action::Right);
    assert_eq!(s.settings.file().get("menu_Head_red"), Some("5"));
    assert_ne!(s.theme().head[0], before);
    assert_eq!(theme_of(&s.settings), *s.theme());
}

#[test]
fn copies_of_the_settings() {
    let Some((mut s, _dir)) = settings_page("manage-copies") else { return };
    choose(&mut s, "mainsettings.manage");
    let browse = |effects: Vec<Effect>| {
        let aim = effects.into_iter().find_map(|e| if let Effect::Browse(aim, _) = e { Some(aim) } else { None });
        aim.expect("nothing to choose from")
    };
    let aim = browse(choose(&mut s, "extra.saveconfig"));
    let mut listing = browse::Listing { dir: "/mnt/usb".into(), files: vec!["a.conf".into()], ..Default::default() };
    s.show_listing(aim, &listing);
    s.select("3").unwrap();
    s.input("mine").unwrap_or_default();
    let aim = browse(choose(&mut s, "extra.loadconfig"));
    s.show_listing(aim, &listing);
    choose(&mut s, "a.conf");
    assert_eq!(job(s.select("yes").unwrap()), ManageJob::Load("/mnt/usb/a.conf".into()));
    assert_eq!(s.settings.get(table::BACKUP_DIR), "/mnt/usb");

    let aim = browse(choose(&mut s, "settings.restore"));
    listing.files = vec!["b.tar.gz".into()];
    s.show_listing(aim, &listing);
    choose(&mut s, "b.tar.gz");
    assert_eq!(job(s.select("yes").unwrap()), ManageJob::Restore("/mnt/usb/b.tar.gz".into()));
    s.manage_news(ManageNews::NoBackup);
    assert!(s.screen_text().contains("manage.no_backup"));
}

#[test]
fn back_to_the_beginning() {
    let Some((mut s, _dir)) = settings_page("manage-reset") else { return };
    choose(&mut s, "mainsettings.manage");
    s.settings.set(table::START_VOLUME, 30);
    choose(&mut s, "reset_settings");
    s.select("no").unwrap();
    assert_eq!(s.settings.get(table::START_VOLUME), 30);
    choose(&mut s, "reset_settings");
    assert!(s.select("yes").unwrap().contains(&Effect::Exit(Exit::Restart)));
    assert_eq!(s.settings.get(table::START_VOLUME), -1);
}

#[test]
fn all_is_forgotten() {
    let Some((mut s, _dir)) = settings_page("manage-all") else { return };
    choose(&mut s, "mainsettings.manage");
    choose(&mut s, "reset_all");
    assert_eq!(job(s.select("yes").unwrap()), ManageJob::Forget);
}
