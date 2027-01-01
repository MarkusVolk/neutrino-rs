use super::assistant::{AssistantOrder, Text};
use super::quick::Order;
use super::scan_tests::{choose, mark};
use super::setup::{Place, Words};
use super::tests::state;
use super::*;
use crate::assistant::{Job, News};
use crate::webserver::{BoxServer, ServerChange, WebJob};
use nn_assistant::News as Talk;

fn job(effects: &[Effect]) -> Option<&Job> {
    effects.iter().find_map(|effect| if let Effect::Assistant(job) = effect { Some(job) } else { None })
}

fn change(effects: &[Effect]) -> Option<&ServerChange> {
    effects.iter().find_map(|e| if let Effect::Web(WebJob::Serve(change)) = e { change.as_ref() } else { None })
}

fn write(s: &mut State, text: Text, words: &str) -> Vec<Effect> {
    s.write(Words::Assistant(text));
    s.take_words(Words::Assistant(text), words.into())
}

fn shown(s: &State) -> (&str, &str) {
    let Some(Content::Assistant(screen)) = s.top() else { panic!("not shown") };
    (&screen.details().text, &screen.details().around.left)
}

#[test]
fn a_question_and_its_answer() {
    let Some(mut s) = state("assistant_asks") else { return };
    s.show_assistant();
    assert!(shown(&s).0.starts_with("assistant.hint") && shown(&s).1.is_empty());
    s.act(Action::Confirm);
    assert!(matches!(s.top(), Some(Content::Write { .. })));
    // nothing is no question
    assert_eq!(job(&s.take_words(Words::Assistant(Text::Question), "  ".into())), None);
    let effects = write(&mut s, Text::Question, "What is on? ");
    assert_eq!(job(&effects), Some(&Job::Ask("What is on?".into())));
    assert_eq!(shown(&s).1, "assistant.thinking …");
    // one after the other
    assert!(s.act(Action::Confirm).is_empty() && matches!(s.top(), Some(Content::Assistant(_))));
    s.assistant_news(News::Talk(Talk::Asked("What is on?".into())));
    s.assistant_news(News::Talk(Talk::Runs("tv_status".into())));
    s.assistant_news(News::Talk(Talk::Waiting("home".into())));
    assert_eq!(shown(&s), ("> What is on?\n\n   - tv_status", "assistant.waiting home …"));
    assert!(s.screen_text().contains("tv_status"));
    // the first gives up, the second leaves
    assert_eq!(job(&s.act(Action::Back)), Some(&Job::Stop));
    s.assistant_news(News::Talk(Talk::Cancelled));
    s.assistant_news(News::Done);
    assert!(shown(&s).0.ends_with("(assistant.cancelled)") && shown(&s).1.is_empty());
    s.act(Action::Back);
    assert!(s.is_bare());
    // it is all there again, until something new begins
    assert!(s.assistant_news(News::Talk(Talk::Said("Late.".into()))).is_empty());
    s.show_assistant();
    assert!(shown(&s).0.ends_with("Late."));
    assert_eq!(job(&s.command("new")), Some(&Job::Anew));
    assert!(shown(&s).0.starts_with("assistant.hint"));
}

#[test]
fn a_question_that_is_said() {
    let Some(mut s) = state("assistant_hears") else { return };
    s.show_assistant();
    assert_eq!(job(&s.command("speak")), None);
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    s.settings.set(table::ASSISTANT_STT_URL, "http://192.0.2.1/v1".into());
    assert_eq!(job(&s.command("speak")), Some(&Job::Listen));
    s.assistant_news(News::Hears(40));
    let Some(Content::Assistant(screen)) = s.top() else { panic!() };
    assert_eq!(screen.details().around.progress, Some(400));
    assert_eq!(job(&s.act(Action::Confirm)), Some(&Job::Enough));
    s.assistant_news(News::WritesDown);
    assert_eq!(shown(&s).1, "assistant.transcribing …");
    s.assistant_news(News::HeardNothing);
    s.assistant_news(News::Done);
    assert_eq!(shown(&s), ("(assistant.no_speech)", ""));
}

#[test]
fn the_window_makes_room_for_a_film() {
    let Some(mut s) = state("assistant_room") else { return };
    assert!(!s.leave_assistant().0);
    s.settings.set(table::ASSISTANT_ENABLED, true);
    s.show_page(&pages::MULTIMEDIA);
    choose(&mut s, "assistant.head");
    s.write(Words::Assistant(Text::Question));
    assert!(s.leave_assistant().0 && s.is_bare());
    s.return_to_assistant();
    assert!(matches!(s.top(), Some(Content::Assistant(_))));
}

#[test]
fn it_is_offered_only_when_it_is_wanted() {
    let Some(mut s) = state("assistant_offered") else { return };
    s.show_page(&pages::MULTIMEDIA);
    assert!(!s.screen_text().contains("assistant.head"));
    s.act(Action::Back);
    s.settings.set(table::ASSISTANT_ENABLED, true);
    s.show_page(&pages::MULTIMEDIA);
    assert!(s.screen_text().contains("assistant.head"));
}

#[test]
fn servers_with_more_tools() {
    let Some(mut s) = state("assistant_servers") else { return };
    s.show_page(&pages::ASSISTANT);
    choose(&mut s, "assistant_setup.mcp");
    choose(&mut s, "assistant_setup.mcp_server 2");
    write(&mut s, Text::Url, "ftp://192.0.2.1");
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    write(&mut s, Text::Url, " http://192.0.2.1/mcp ");
    write(&mut s, Text::Name, "home");
    assert_eq!(s.settings.mcp_servers()[1], ("home".into(), "http://192.0.2.1/mcp".into()));
    s.act(Action::Back);
    mark(&mut s, "assistant_setup.mcp_server 2");
    assert!(s.screen_text().contains("home"));
    s.obey(Order::Assistant(AssistantOrder::Server(1)), 0);
    let effects = write(&mut s, Text::Url, "");
    assert!(effects.iter().any(|e| matches!(e, Effect::Secret(key, _) if key == "assistant_mcp_token_1")));
}

#[test]
fn this_box_as_a_server() {
    let Some(mut s) = state("assistant_box") else { return };
    s.show_page(&pages::ASSISTANT);
    let effects = choose(&mut s, "assistant_setup.box_server");
    assert!(matches!(effects[..], [Effect::Web(WebJob::Serve(None))]));
    let server = BoxServer {
        enabled: true,
        token: "0123456789abcdef".into(),
        address: "http://192.0.2.9/mcp".into(),
        clients: vec!["A client".into()],
        ..BoxServer::default()
    };
    s.box_server_seen(server.clone());
    let text = s.screen_text();
    assert!(text.contains("http://192.0.2.9/mcp") && text.contains("A client"), "{text}");
    // the token is for who is at the TV
    assert!(!text.contains("0123456789"));
    choose(&mut s, "assistant_setup.mcp_token");
    assert!(s.is_for_viewer() && !s.screen_text().contains("0123456789"));
    s.act(Action::Back);
    assert_eq!(change(&s.put(Place::BoxServer, 0)), Some(&ServerChange::Enabled(false)));
    write(&mut s, Text::PublicUrl, "http://example.org");
    assert!(matches!(s.top(), Some(Content::Told(_))));
    s.act(Action::Back);
    let effects = write(&mut s, Text::PublicUrl, "https://example.org");
    assert_eq!(change(&effects), Some(&ServerChange::PublicUrl("https://example.org".into())));
    choose(&mut s, "assistant.new_token");
    assert_eq!(change(&s.choose(0)), Some(&ServerChange::NewToken));
    choose(&mut s, "assistant_setup.revoke");
    assert_eq!(change(&s.choose(0)), Some(&ServerChange::SignOut));
}

#[test]
fn the_keyboard_stays_as_chosen() {
    let Some(mut s) = state("keyboard") else { return };
    s.settings.set(table::KEYBOARD_LAYOUT, "deutsch".into());
    s.show_assistant();
    s.act(Action::Confirm);
    let effects = s.act(Action::MainMenu);
    assert!(matches!(effects[..], [Effect::SaveSettings, Effect::Draw]), "{effects:?}");
    assert_eq!(s.settings.get(table::KEYBOARD_LAYOUT), "english");
    s.act(Action::MainMenu);
    assert_eq!(s.settings.get(table::KEYBOARD_LAYOUT), "deutsch");
}
