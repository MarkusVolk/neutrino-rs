use super::tests::state;
use super::*;
use nn_terminal::{Press, Sym, Typed};
use std::sync::mpsc::{Receiver, channel};

struct Bench {
    state: State,
    news: Receiver<()>,
    script: PathBuf,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.script);
    }
}

/// None where there is no font.
fn bench(name: &str, script: &str, reads: bool) -> Option<Bench> {
    let mut s = state(&format!("terminal-{name}"))?;
    let font = PathBuf::from(std::env::var_os("HOME")?).join("git/neutrino/data/fonts/tuxtxt.ttf");
    s.settings.set(table::FONT_FILE_MONOSPACE, font.to_str()?.to_owned());
    let file = std::env::temp_dir().join(format!("nn-app-terminal-{}-{name}", std::process::id()));
    std::fs::write(&file, script).unwrap();
    let (sender, news) = channel();
    let sender = std::sync::Mutex::new(sender);
    let wake = Arc::new(move || {
        let _ = sender.lock().unwrap().send(());
    });
    s.plugin_started();
    s.show_terminal("Shell", &file, reads, wake).unwrap();
    Some(Bench { state: s, news, script: file })
}

impl Bench {
    fn text(&self) -> String {
        let Some(Content::Terminal(screen)) = self.state.layers.first().map(|layer| &layer.content) else { panic!() };
        screen.text()
    }

    fn wait_for(&mut self, is_it: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !is_it(self) {
            assert!(Instant::now() < end, "{}", self.text());
            if self.news.recv_timeout(Duration::from_millis(100)).is_ok() {
                self.state.terminal_news();
            }
        }
    }
}

/// GUI-PLUG-15, GUI-PLUG-16
#[test]
fn everything_is_in_the_menu() {
    let Some(mut b) = bench("menu", "stty -echo; echo ready; read a; echo \"<$a>\"; sleep 60", true) else { return };
    b.wait_for(|b| b.text().contains("ready"));
    assert!(b.state.wants_typing());
    b.state.act(Action::MainMenu);
    assert!(matches!(b.state.top(), Some(Content::Choice { .. })) && !b.state.wants_typing());
    b.state.act(Action::Confirm);
    assert!(matches!(b.state.top(), Some(Content::Line(_))) && b.state.wants_typing());
    b.state.typed(Press::Key(Sym::Char('ß').into()));
    b.state.act(Action::Command("red".into()));
    assert!(matches!(b.state.top(), Some(Content::Terminal(_))));
    b.state.typed(Press::Key(Sym::Enter.into()));
    b.wait_for(|b| b.text().contains("<ß>"));
    // the last entry
    b.state.act(Action::Context);
    b.state.act(Action::Up);
    b.state.act(Action::Up);
    let effects = b.state.act(Action::Confirm);
    assert!(effects.contains(&Effect::AbortPlugin) && b.state.is_bare());
}

/// GUI-PLUG-13, GUI-PLUG-19
#[test]
fn ends_with_back_or_by_itself() {
    let Some(mut b) = bench("ends", "stty raw -echo; echo ready; head -c 1 >/dev/null; exit 2", true) else { return };
    b.wait_for(|b| b.text().contains("ready"));
    assert_eq!(b.state.deadline(), None);
    b.state.act(Action::Back);
    b.wait_for(|b| b.text().ends_with("[exit 2]"));
    b.wait_for(|b| b.state.closing().is_some());
    let end = Instant::now() + Duration::from_secs(31);
    assert!(b.state.timeout(end).contains(&Effect::AbortPlugin));
    assert!(b.state.is_bare());
}

/// GUI-PLUG-18
#[test]
fn a_shell_is_for_the_viewer_only() {
    let Some(mut b) = bench("viewer", "echo secret; sleep 60", true) else { return };
    b.wait_for(|b| b.text().contains("secret"));
    assert!(b.state.is_for_viewer() && !b.state.screen_text().contains("secret"));
    assert_eq!(b.state.press(352), None);
    b.state.typed(Press::Layout("US".into()));
    assert_eq!(b.state.over.len(), 1);
    b.state.timeout(Instant::now() + Duration::from_secs(2));
    assert!(b.state.over.is_empty());
    let menu = Typed { ..Sym::Menu.into() };
    b.state.typed(Press::Key(menu));
    assert!(matches!(b.state.top(), Some(Content::Choice { .. })));
}

/// GUI-PLUG-04
#[test]
fn output_can_be_read() {
    let Some(mut b) = bench("output", "echo done", false) else { return };
    b.wait_for(|b| b.text() == "done");
    assert!(!b.state.wants_typing());
    assert_eq!(b.state.screen_text(), "Window: Shell\ndone\nAnswers: back\n");
    b.wait_for(|b| {
        let Some(Content::Terminal(screen)) = b.state.top() else { panic!() };
        screen.has_ended()
    });
    assert!(b.state.act(Action::Back).contains(&Effect::AbortPlugin));
}
