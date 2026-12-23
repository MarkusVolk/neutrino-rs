//! Errors, gaps and the abort, with small scripts in the target directory.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Do, Pretend, Viewer, finish, start};
use nn_script::{
    Button, Chosen, Commands, Hint, Host, Input, ItemKind, Key, Menu, MessageBox, Outcome, Page, Panel, Played, Plugin,
    Progress, Reply, Shell, Video, View,
};

fn script(name: &str, text: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.lua"));
    std::fs::write(&path, text).unwrap();
    path
}

fn nothing() -> impl Commands {
    Pretend { answer: |c: &str| panic!("unexpected command {c}"), ran: Arc::new(Mutex::new(Vec::new())) }
}

fn run(name: &str, text: &str, steps: impl IntoIterator<Item = Do>) -> (Outcome, Viewer) {
    let mut viewer = Viewer::new("english", steps);
    let outcome = finish(start(&script(name, text), nothing()), &mut viewer);
    (outcome, viewer)
}

fn fails(name: &str, text: &str, with: &str) {
    match run(name, text, []).0 {
        Outcome::Failed(error) => assert!(error.contains(with), "{error}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn gaps_and_errors_are_reported() {
    fails("syntax", "local = 1", "syntax.lua:1");
    fails("global", "local n = video.new():getInfo()", "getInfo");
    fails("function", "menu.bar()", "menu: bar is not provided");
    fails("constant", "local k = RC.www", "RC: www is not provided");
    fails("method", "menu.new{name = 'a'}:setColour{}", "setColour");
    fails("parameter", "messagebox.exec{text = 'a', width = 4}", "messagebox: width is not provided");
    fails("item", "menu.new{}:addItem{type = 'slider'}", "type slider is not provided");
    fails("directory", "local d = DIR.NOWHERE", "DIR: NOWHERE is not provided");
    fails("writing", "io.popen('true', 'w')", "writing is not provided");
}

/// The plugins ask this way whether a function exists.
#[test]
fn missing_method_reads_as_nil() {
    assert_eq!(run("probe", "assert(menu.new{}.setColour == nil)", []).0, Outcome::Finished);
}

/// As the scripts of web channels do it.
#[test]
fn reads_files_of_settings() {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("read.conf");
    std::fs::write(&file, "name=a=b\nnumber=1280\nyes=1\n").unwrap();
    let text = format!(
        "local path = '{}'
        local files = filehelpers.new()
        assert(files:exist(path, 'f') and not files:exist(path, 'd') and not files:exist(path .. 'x', 'f'))
        local c = configfile.new()
        assert(c:loadConfig(path) and c:getString('name', '#') == 'a=b' and c:getString('none', '#') == '#')
        assert(c:getInt32('number', 5) == 1280 and c:getInt32('none', 5) == 5 and c:getBool('yes', false))
        assert(not c:loadConfig(path .. 'x') and c:getString('name', '#') == '#')
        assert(SCREEN.X_RES > SCREEN.Y_RES)
        return 'said'",
        file.display()
    );
    assert_eq!(run("settings", &text, []).0, Outcome::Said("said".into()));
}

#[test]
fn failing_action_leaves_the_menu_open() {
    let text = "
        function bad() error('broken') end
        function good(id) seen = id; return MENU_RETURN.EXIT_ALL end
        local m = menu.new{title = 'M'}
        m:addItem{type = 'forwarder', name = 'bad', action = 'bad'}
        m:addItem{type = 'forwarder', name = 'none', action = 'none'}
        m:addItem{type = 'forwarder', name = 'good', action = 'good', id = 7}
        m:exec()
        assert(seen == '7')";
    let ok = Do::Press(Button::Ok);
    let steps = [Do::Choose("bad"), ok, Do::Choose("none"), ok, Do::Choose("good")];
    let (outcome, viewer) = run("action", text, steps);
    assert_eq!(outcome, Outcome::Finished);
    assert!(viewer.seen[1].contains("broken"), "{:?}", viewer.seen);
    assert_eq!(viewer.menus[1].selected, Some(0));
}

#[test]
fn cancelled_dialogs() {
    let text = "
        function set(id, value) got = (got or '') .. id .. value .. ' ' end
        assert(messagebox.exec{caption = 'c', text = 't'} == 'cancel')
        local m = menu.new{name = 'M'}
        m:addItem{type = 'keyboardinput', name = 'k', value = 'old', action = 'set', id = 'k'}
        m:exec()
        assert(got == 'knew knew ')
        hintbox.new{text = 'left open'}:paint()";
    let k = Do::Choose("k");
    let steps = [Do::Cancel, k, Do::Type("new"), k, Do::Cancel, Do::Cancel];
    let (outcome, viewer) = run("cancel", text, steps);
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(viewer.hints_open, 0);
}

#[test]
fn pages_in_the_browser() {
    let text = "
        assert(browser and browser.available())
        assert(browser.open{name = 'no address'} == false)
        assert(browser.open{url = 'http://tv.example/', name = 'TV', resolver = 'find', hbbtv = true})";
    let (outcome, viewer) = run("page", text, []);
    assert_eq!(outcome, Outcome::Finished);
    let (url, name, resolver) = ("http://tv.example/".into(), "TV".into(), "find".into());
    let page = Page { url, name, resolver, is_app: true, ..Page::default() };
    assert_eq!(viewer.seen, [format!("page {page:?}")]);
}

#[test]
fn choosers_keys_and_footers() {
    let text = "
        function set(id, value) got = (got or '') .. id .. value .. ' ' end
        function record(id) got = got .. id .. m:getSelected(); return MENU_RETURN.EXIT end
        m = menu.new{name = 'M', icon = 'multimedia'}
        assert(m:getSelected() == -1)
        assert(m:addItem{type = 'chooser', name = 'two', options = {'on', 'off'}, value = 'on', action = 'set', id = 'a'} == 1)
        m:addItem{type = 'chooser', name = 'more', options = {['0'] = 'x', ['1'] = 'y', ['2'] = 'z'}, value = 'y',
            action = 'set', id = 'b'}
        m:addKey{directkey = RC.record, id = 'r', action = 'record'}
        m:setFooter{{icon = 'btn_red', text = 'Newest'}}
        m:exec()
        m:hide()
        assert(got == 'aoff bz r1', got)";
    let more = Do::Choose("more");
    let steps = [Do::Choose("two"), more, Do::Choose("z"), more, Do::Cancel, Do::Key(Key::Record, 1)];
    let (outcome, viewer) = run("chooser", text, steps);
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(viewer.seen, ["menu M", "menu M", "menu more", "menu M", "menu more", "menu M"]);
    assert_eq!(viewer.menus[2].selected, Some(1));
    assert_eq!(viewer.menus[5].items[1].value, "z");
    assert_eq!(viewer.menus[5].footer, [("btn_red".into(), "Newest".into())]);
    assert_eq!(viewer.menus[5].items[0].kind, ItemKind::Chooser(vec!["on".into(), "off".into()]));
    assert!(viewer.menus_open.is_empty());
}

#[test]
fn windows_and_views() {
    let text = "
        local n = neutrino()
        assert(SCREEN.END_X - SCREEN.OFF_X == 1280 and DIR['CONFIGDIR'] == '/config')
        local w = cwindow.new{x = 280, y = 100, dx = 720, dy = 520, title = 'W', icon = 'info', show_footer = false}
        cpicture.new{parent = w, x = 10, y = 20, dx = 300, dy = 300, image = '/tmp/code.png'}
        ctext.new{parent = w, x = 330, y = 20, dx = 360, dy = 300, text = 'scan', text_mode = 'ALIGN_TOP'}
        w:paint()
        n:remoteView('Code', 'for the viewer', true)
        w:hide()
        n:remoteClear()
        n:PaintBox(-1, -1, -1, -1, COL.BACKGROUND)
        local p = cprogresswindow.new{title = 'P'}
        p:paint()
        p:showStatus{prog = 1, max = 4, statusText = 'a quarter'}
        p:hide()
        cwindow.new{title = 'left open'}:paint()";
    let (outcome, viewer) = run("windows", text, []);
    assert_eq!(outcome, Outcome::Finished);
    assert!(viewer.seen[0].contains("/tmp/code.png") && viewer.seen[0].contains("scan"), "{}", viewer.seen[0]);
    assert_eq!(viewer.seen[1], "view Some((\"Code\", \"for the viewer\", true))");
    assert_eq!(viewer.seen[2..5], ["view None", "progress P 0 ", "progress P 250 a quarter"]);
    assert_eq!(viewer.panels_open, -1, "the progress window was closed, too");
}

#[test]
fn the_keys_of_the_viewer() {
    let text = "
        local key, data = neutrino():GetInput(5000)
        assert(key == RC.home and data == 0, key)
        assert(neutrino():GetInput(1) == RC.timeout)";
    let (plugin, bell) = start(&script("keys", text), nothing());
    plugin.press(Key::Home);
    assert_eq!(finish((plugin, bell), &mut Viewer::new("english", [])), Outcome::Finished);
}

#[test]
fn videos() {
    let text = "
        local v = video.new()
        v:setSinglePlay()
        v:setSkipRanges{{10, 20.5}, {40, 30}}
        assert(v:PlayFile('T', 'http://tv.example/v', 'about', '', 'http://tv.example/a') == PLAYSTATE.STOP)
        v:PlayFile('U', '/a/file')";
    let (outcome, viewer) = run("video", text, []);
    assert_eq!(outcome, Outcome::Finished);
    let video = Video {
        title: "T".into(),
        address: "http://tv.example/v".into(),
        sound: "http://tv.example/a".into(),
        about: vec!["about".into()],
        skips: vec![(Duration::from_secs(10), Duration::from_millis(20_500))],
    };
    let next = Video { title: "U".into(), address: "/a/file".into(), ..Video::default() };
    assert_eq!(viewer.seen, [format!("play {video:?}"), format!("play {next:?}")]);
}

#[test]
fn programs_and_loading() {
    let text = "
        local p = io.popen('list')
        assert(p:read() == 'one')
        for line in p:lines() do rest = (rest or '') .. line .. ',' end
        assert(rest == 'two,,three,' and p:read('*l') == nil and p:read('*a') == '')
        assert(p:close() and not pcall(p.read, p))
        assert(os.execute('in the background &') == 0)
        assert(debug.getinfo(1, 'S').source:match('^@.*programs.lua$'))
        assert(curl.new():download{} == CURL.ERR_NO_URL)
        local code, data = curl.new():download{url = \"http://tv.example/it's\", A = 'me', postfields = '@b',
            httpheader = {'Accept: x'}, connectTimeout = 5}
        assert(code == CURL.OK and data == 'loaded')";
    let ran = Arc::new(Mutex::new(Vec::new()));
    let answer = |command: &str| match command {
        "list" => "one\ntwo\n\nthree".to_owned(),
        _ if command.starts_with("curl ") => "loaded".to_owned(),
        _ => String::new(),
    };
    let commands = Pretend { answer, ran: ran.clone() };
    let outcome = finish(start(&script("programs", text), commands), &mut Viewer::new("english", []));
    assert_eq!(outcome, Outcome::Finished);
    let ran = ran.lock().unwrap();
    assert_eq!(ran.len(), 3);
    for part in [
        "--connect-timeout 5 --max-time 20 ",
        " -A 'me'",
        " --data-raw '@b'",
        " -H 'Accept: x'",
        r" --url 'http://tv.example/it'\''s'",
    ] {
        assert!(ran[2].contains(part), "{part} in {}", ran[2]);
    }
}

/// Keeps the replies, as an app does while a menu is open.
#[derive(Default)]
struct Waiting(Vec<Reply<Chosen>>);

impl Host for Waiting {
    fn language(&mut self) -> String {
        "english".into()
    }
    fn screen(&mut self) -> (i32, i32) {
        (1280, 720)
    }
    fn directory(&mut self, _: &str) -> Option<String> {
        None
    }
    fn menu(&mut self, _: Menu, reply: Reply<Chosen>) {
        self.0.push(reply);
    }
    fn menu_closed(&mut self, _: u32) {}
    fn input(&mut self, _: Input, _: Reply<String>) {}
    fn message(&mut self, _: MessageBox, _: Reply<Button>) {}
    fn hint(&mut self, _: Hint) {}
    fn hint_closed(&mut self, _: u32) {}
    fn panel(&mut self, _: Panel) {}
    fn progress(&mut self, _: Progress) {}
    fn panel_closed(&mut self, _: u32) {}
    fn view(&mut self, _: Option<View>) {}
    fn listen(&mut self, _: Duration) {}
    fn play(&mut self, _: Video, _: Reply<Played>) {}
    fn start_plugin(&mut self, _: String, _: Reply<()>) {}
    fn has_browser(&mut self) -> bool {
        false
    }
    fn page(&mut self, _: Page, _: Reply<bool>) {}
}

fn aborts(name: &str, text: &str, commands: impl Commands + 'static) {
    let (mut plugin, bell) = start(&script(name, text), commands);
    let mut host = Waiting::default();
    // the first ring says that the script runs
    bell.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(plugin.pump(&mut host), None);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(plugin.pump(&mut host), None);
    plugin.abort();
    let outcome = loop {
        bell.recv_timeout(Duration::from_secs(10)).expect(name);
        if let Some(outcome) = plugin.pump(&mut host) {
            break outcome;
        }
    };
    assert_eq!(outcome, Outcome::Aborted, "{name}");
}

#[test]
fn abort_ends_every_wait() {
    aborts("in-menu", "menu.new{name = 'M'}:exec() while true do end", nothing());
    aborts("in-loop", "misc.new():getLanguage() while true do end", nothing());
    aborts("in-pcall", "misc.new():getLanguage() while true do pcall(function() while true do end end) end", nothing());
    aborts("in-thread", "misc.new():getLanguage() coroutine.wrap(function() while true do end end)()", nothing());
    // the shell runs a loop of its own, no program
    aborts("in-listening", "neutrino():GetInput(60000)", nothing());
    aborts("in-program", "misc.new():getLanguage() io.popen('while :; do :; done')", Shell);
}

#[test]
fn dropping_the_plugin_ends_its_thread() {
    let (plugin, bell): (Plugin, _) = start(&script("dropped", "while true do end"), nothing());
    drop(plugin);
    // the last ring, then the sender goes with the thread
    while bell.recv_timeout(Duration::from_secs(10)).is_ok() {}
    assert_eq!(bell.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
}
