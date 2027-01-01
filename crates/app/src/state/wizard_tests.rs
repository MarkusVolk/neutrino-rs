use super::tests::state;
use super::*;

const NOW: Moment = Moment { now: 1_798_836_450, right: true };

fn title(s: &State) -> String {
    s.window_key().1
}

fn begun(name: &str) -> Option<State> {
    let mut s = state(name)?;
    s.begin_wizard("/start.jpg".into(), None);
    s.tick(NOW);
    Some(s)
}

/// GUI-WIZ-01, GUI-WIZ-02
#[test]
fn pages_follow_each_other() {
    let Some(mut s) = begun("wizard-pages") else { return };
    let mut seen = vec![title(&s)];
    assert!(s.backdrop().is_some());
    assert_eq!(s.settings.file().get("start_wizard"), Some("1"));
    // the time of a menu does not end it
    s.timeout(Instant::now() + Duration::from_secs(3600));
    assert_eq!(s.layers.len(), 1);
    while s.has_wizard() {
        s.act(Action::Back);
        s.tick(NOW);
        seen.push(title(&s));
    }
    let last = seen.pop();
    assert_eq!(last.as_deref(), Some(""));
    assert!(seen.len() >= 5 && seen[0].ends_with("mainsettings.language"), "{seen:?}");
    seen.dedup();
    assert!(seen.len() >= 5, "{seen:?}");
    assert!(s.backdrop().is_none());
}

/// GUI-WIZ-03
#[test]
fn the_menu_key_ends_it() {
    let Some(mut s) = begun("wizard-ends") else { return };
    assert!(s.act(Action::MainMenu).contains(&Effect::SaveSettings));
    assert_eq!(s.settings.file().get("start_wizard"), Some("0"));
    s.tick(NOW);
    assert!(s.layers.is_empty() && !s.has_wizard());
}

/// Somebody who knows no key yet finds the next page with OK.
#[test]
fn the_last_entry_leads_on() {
    let Some(mut s) = begun("wizard-on") else { return };
    let first = title(&s);
    s.act(Action::Up);
    s.act(Action::Confirm);
    s.tick(NOW);
    assert!(s.has_wizard() && title(&s) != first);
}
