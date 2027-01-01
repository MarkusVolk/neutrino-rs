//! The assistant between the window, the language model and the box. Its questions are answered in a thread, which
//! uses the box as the web server does.

use crate::remote::Remote;
use nn_assistant::hearing::{self, CHUNK, Ear, RATE};
use nn_assistant::{Cancel, Config, Conversation, Tool, Tv, model, server};
use nn_config::{Settings, table};
use nn_secrets::Secrets;
use nn_web::tv::Assistant as _;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

const TOOL_TIME: Duration = Duration::from_secs(20);
/// For the model, whatever language the viewer has.
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
/// The window of the assistant is the screen, so these would only find that.
const OF_THE_SCREEN: [&str; 6] = ["tv_screen", "tv_screenshot", "tv_select", "tv_input", "tv_key", "tv_menu"];
/// These show something else, for which the window makes room.
const SHOWS: [&str; 4] = ["tv_recording_play", "tv_media_play", "tv_plugin_start", "tv_hbbtv"];

/// What the window wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Ask(String),
    /// Writes down what is said, and asks that.
    Listen,
    /// All is said.
    Enough,
    Stop,
    /// Nothing is known any more of what was said.
    Anew,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Talk(nn_assistant::News),
    /// How loud it is, from 0 to 100.
    Hears(u8),
    WritesDown,
    HeardNothing,
    /// It waits for the next question.
    Done,
}

/// The settings, with the keys to come from where they are kept.
#[derive(Clone)]
pub struct Setup {
    config: Config,
    hearing: hearing::Config,
    microphone: String,
}

impl Setup {
    pub fn new(settings: &Settings) -> Self {
        let get = |setting| settings.get(setting);
        let model = if settings.get(table::ASSISTANT_BACKEND) == 1 {
            model::Config {
                kind: model::Kind::OpenAi,
                url: get(table::ASSISTANT_OPENAI_URL),
                model: get(table::ASSISTANT_OPENAI_MODEL),
                ..model::Config::default()
            }
        } else {
            let effort = settings.get(table::ASSISTANT_CLAUDE_EFFORT);
            let effort = ["", "low", "medium", "high"].get(effort as usize).copied().unwrap_or_default();
            model::Config {
                model: get(table::ASSISTANT_CLAUDE_MODEL),
                effort: effort.into(),
                ..model::Config::default()
            }
        };
        let servers = settings.mcp_servers().into_iter().enumerate();
        let servers = servers.filter(|(_, (_, url))| !url.is_empty()).map(|(at, (name, url))| {
            let name = if name.is_empty() { format!("mcp{}", at + 1) } else { name };
            // first the key of the secret
            server::Config { name, url, token: Settings::mcp_token_key(at) }
        });
        Self {
            config: Config { model, servers: servers.collect() },
            hearing: hearing::Config {
                url: get(table::ASSISTANT_STT_URL),
                key: String::new(),
                model: get(table::ASSISTANT_STT_MODEL),
                language: get(table::ASSISTANT_STT_LANGUAGE),
            },
            microphone: Some(get(table::ASSISTANT_STT_DEVICE)).filter(|d| !d.is_empty()).unwrap_or("default".into()),
        }
    }

    fn fill_in(&mut self, secrets: &Mutex<Secrets>) {
        let mut secrets = secrets.lock().unwrap_or_else(PoisonError::into_inner);
        let mut get = |key: &str| secrets.get(key).unwrap_or_default();
        self.config.model.key = get(match self.config.model.kind {
            model::Kind::Claude => "assistant_claude_key",
            model::Kind::OpenAi => "assistant_openai_key",
        });
        self.hearing.key = get("assistant_stt_key");
        for server in &mut self.config.servers {
            server.token = get(&server.token);
        }
    }
}

/// One question on its way.
#[derive(Default)]
struct Task {
    cancel: Cancel,
    is_enough: AtomicBool,
}

#[derive(Default)]
pub struct Assistant {
    talk: Arc<Mutex<Conversation>>,
    task: Option<Arc<Task>>,
    /// What an earlier conversation still says is of no interest.
    serial: u64,
}

impl Assistant {
    pub fn is_current(&self, serial: u64) -> bool {
        self.serial == serial
    }

    pub fn stop(&self) {
        if let Some(task) = &self.task {
            task.cancel.cancel();
        }
    }

    pub fn enough(&self) {
        if let Some(task) = &self.task {
            task.is_enough.store(true, Ordering::Relaxed);
        }
    }

    pub fn begin_anew(&mut self) {
        self.stop();
        self.serial += 1;
        let old = std::mem::take(&mut self.talk);
        // it says goodbye to its servers, which may take a while
        let ended = std::thread::Builder::new().name("assistant end".into()).spawn(move || drop(old));
        ended.map(drop).unwrap_or_else(|e| eprintln!("[assistant] {e}"));
    }

    /// Answers the question, or first listens for it.
    pub fn start(
        &mut self,
        question: Option<String>,
        mut setup: Setup,
        remote: Remote,
        secrets: Arc<Mutex<Secrets>>,
        tell: impl Fn(u64, News) + Send + 'static,
    ) -> std::io::Result<()> {
        let task = Arc::new(Task::default());
        let (talk, serial) = (self.talk.clone(), self.serial);
        self.task = Some(task.clone());
        std::thread::Builder::new().name("assistant".into()).spawn(move || {
            let tell = |news| tell(serial, news);
            setup.fill_in(&secrets);
            let question = question.or_else(|| listen(&setup, &task, &tell));
            if let Some(question) = question {
                // the one before may be on its way out
                let mut talk = talk.lock().unwrap_or_else(PoisonError::into_inner);
                talk.ask(setup.config, &question, &remote, &task.cancel, &|news| tell(News::Talk(news)));
            }
            tell(News::Done);
        })?;
        Ok(())
    }
}

/// What was said. None if it was nothing or could not be understood, which is told then.
fn listen(setup: &Setup, task: &Task, tell: &dyn Fn(News)) -> Option<String> {
    let failed = |why| tell(News::Talk(nn_assistant::News::Failed(why)));
    let mut ear = Ear::default();
    let heard = nn_speech::listen(&setup.microphone, RATE, CHUNK, |chunk| {
        let goes_on = ear.take(chunk);
        tell(News::Hears(ear.level()));
        goes_on && !task.is_enough.load(Ordering::Relaxed) && !task.cancel.is_cancelled()
    });
    if task.cancel.is_cancelled() {
        return None;
    }
    if let Err(why) = heard {
        failed(why);
        return None;
    }
    if ear.has_speech() {
        tell(News::WritesDown);
        match ear.write_down(&setup.hearing, &std::env::temp_dir(), &task.cancel) {
            _ if task.cancel.is_cancelled() => return None,
            Ok(text) if !text.is_empty() => return Some(text),
            Ok(_) => {}
            Err(why) => {
                failed(why);
                return None;
            }
        }
    }
    tell(News::HeardNothing);
    None
}

impl Tv for Remote {
    fn tools(&self) -> Vec<Tool> {
        let tools = nn_web::mcp::tools().into_iter().filter(|tool| !OF_THE_SCREEN.contains(&tool.name.as_str()));
        tools.map(|t| Tool { name: t.name, description: t.description, schema: t.schema }).collect()
    }

    fn run(&self, tool: &str, input: &Map<String, Value>) -> (bool, String) {
        // a model may name one that it was not given
        if OF_THE_SCREEN.contains(&tool) {
            return (false, "this tool is not for the assistant on the box".into());
        }
        let shows = SHOWS.contains(&tool) || tool == "tv_library" && input.get("action").is_some_and(|a| a == "play");
        let made_room = shows && self.leave_assistant();
        let (is_good, text) = self.run_tool(tool, input, TOOL_TIME).unwrap_or_else(|why| (false, why));
        if made_room && !is_good {
            self.return_to_assistant();
        }
        (is_good, text)
    }

    fn has_channel(&self, name: &str) -> bool {
        self.knows_channel(name)
    }

    fn volume(&self) -> i64 {
        self.volume_now()
    }

    fn tonight(&self) -> String {
        let now = nn_hal::now();
        let time = nn_hal::local_time(now);
        let is_evening = time.hour >= 20;
        let evening = format!("{:04}-{:02}-{:02} 20:00", time.year, time.month, time.day);
        if is_evening { crate::state::remote::day_and_time(now) } else { evening }
    }

    fn context(&self) -> String {
        let now = nn_hal::now();
        let day = WEEKDAYS[usize::from(nn_hal::local_time(now).weekday) % 7];
        let time = format!("local time {day} {}", crate::state::remote::day_and_time(now));
        self.name_of_current().map_or(time.clone(), |channel| format!("{time}, channel {channel}"))
    }
}
