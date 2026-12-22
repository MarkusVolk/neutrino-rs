//! The programs that may use the server for assistants, and their tokens.
//! File: docs/contracts/files.md, section 1.13.

use crate::pairing::{ASK_TIME, About, Question, Viewer};
use crate::surroundings::Surroundings;
use crate::{json, random};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use serde_json::{Map, Value, json as value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const MOST_CLIENTS: usize = 32;
/// Seconds a token to use the tools is good, and one to get the next.
pub(super) const ACCESS_LIFETIME: i64 = 3600;
const REFRESH_LIFETIME: i64 = 90 * 24 * 3600;
const CODE_LIFETIME: i64 = 600;
/// Seconds between two questions for one client.
const ASK_EVERY: i64 = 30;
/// Seconds without any question after a no or none at all.
const QUIET: i64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub name: String,
    /// Addresses it may come back to.
    pub redirects: Vec<String>,
    pub created: i64,
    /// 0 without a token.
    pub signed_in_until: i64,
}

/// What a client asks the viewer for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Wish {
    pub client: String,
    /// Where the answer goes.
    pub redirect: String,
    /// Its own, for the answer.
    pub state: String,
    /// The hash of a secret it shows later.
    pub challenge: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said {
    Pending,
    /// The code the client gets its tokens for, None if the box has no random numbers.
    Yes(Wish, Option<String>),
    No(Wish),
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Tokens {
    pub access: String,
    pub refresh: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum NoTokens {
    /// Why it is not granted.
    Refused(&'static str),
    /// The box has no random numbers.
    Failed,
}

pub(super) enum NoClient {
    TooMany,
    Failed,
}

pub struct Clients {
    file: PathBuf,
    surroundings: Arc<dyn Surroundings>,
    state: Mutex<State>,
}

/// Tokens are kept by their SHA-256; the token itself is with the client only.
struct State {
    clients: Vec<Stored>,
    refreshes: HashMap<String, Grant>,
    accesses: HashMap<String, Grant>,
    /// All the file says besides them.
    rest: Map<String, Value>,
    codes: HashMap<String, (Wish, i64)>,
    /// Anybody may cause a question, so there is one at a time, and not many for one client.
    asked: HashMap<String, Asked>,
    last_asked: HashMap<String, i64>,
    quiet_until: i64,
}

struct Stored {
    id: String,
    name: String,
    redirects: Vec<String>,
    created: i64,
    raw: Map<String, Value>,
}

#[derive(Clone)]
struct Grant {
    client: String,
    expires: i64,
}

struct Asked {
    wish: Wish,
    /// None as long as there is none.
    answer: Option<bool>,
    started: i64,
}

fn token() -> Option<String> {
    random::bytes::<32>().ok().map(|bytes| BASE64.encode(bytes))
}

fn sha256(text: &str) -> String {
    BASE64.encode(Sha256::digest(text))
}

impl Clients {
    pub fn new(file: impl Into<PathBuf>, surroundings: Arc<dyn Surroundings>) -> Self {
        let file = file.into();
        let mut rest = json::load(&file);
        let mut members = |name| match rest.remove(name) {
            Some(Value::Object(members)) => members,
            _ => Map::new(),
        };
        let clients: Vec<Stored> = members("clients").into_iter().filter_map(Stored::read).collect();
        let now = surroundings.now();
        let mut grants = |name| {
            let grants = members(name).into_iter().map(|(hash, grant)| {
                let expires = grant["expires"].as_i64().unwrap_or(0);
                (hash, Grant { client: json::text(&grant, "client"), expires })
            });
            let is_good = |grant: &Grant| grant.expires > now && clients.iter().any(|c| c.id == grant.client);
            grants.filter(|(_, grant)| is_good(grant)).collect()
        };
        let (refreshes, accesses) = (grants("refresh_tokens"), grants("access_tokens"));
        let (codes, asked, last_asked) = (HashMap::new(), HashMap::new(), HashMap::new());
        let quiet_until = i64::MIN;
        let state = State { clients, refreshes, accesses, rest, codes, asked, last_asked, quiet_until };
        Self { file, surroundings, state: Mutex::new(state) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether this is a token to use the tools.
    pub(super) fn is_token(&self, token: &str) -> bool {
        let (state, now) = (self.state(), self.surroundings.now());
        let grant = state.accesses.get(&sha256(token));
        grant.is_some_and(|grant| grant.expires > now && state.client(&grant.client).is_some())
    }

    pub fn list(&self) -> Vec<Client> {
        let state = self.state();
        let list = state.clients.iter().map(|stored| {
            let own = state.refreshes.values().filter(|grant| grant.client == stored.id);
            Client {
                id: stored.id.clone(),
                name: stored.name.clone(),
                redirects: stored.redirects.clone(),
                created: stored.created,
                signed_in_until: own.map(|grant| grant.expires).max().unwrap_or(0),
            }
        });
        let mut list: Vec<Client> = list.collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    pub(super) fn redirects(&self, id: &str) -> Option<Vec<String>> {
        self.state().client(id).map(|client| client.redirects.clone())
    }

    /// Ends all a client has. Whether there was such a client.
    pub fn remove(&self, id: &str) -> bool {
        let mut state = self.state();
        if state.client(id).is_none() {
            return false;
        }
        state.clients.retain(|client| client.id != id);
        state.refreshes.retain(|_, grant| grant.client != id);
        state.accesses.retain(|_, grant| grant.client != id);
        state.codes.retain(|_, (wish, _)| wish.client != id);
        self.save(&state);
        true
    }

    pub fn remove_all(&self) {
        let mut state = self.state();
        state.clients.clear();
        state.refreshes.clear();
        state.accesses.clear();
        state.codes.clear();
        self.save(&state);
    }

    /// A failure is not told: until the next start all works without the file.
    fn save(&self, state: &State) {
        let now = self.surroundings.now();
        let grants = |grants: &HashMap<String, Grant>| -> Value {
            let good = grants.iter().filter(|(_, grant)| grant.expires > now);
            let good =
                good.map(|(hash, grant)| (hash.clone(), value!({"client": grant.client, "expires": grant.expires})));
            Value::Object(good.collect())
        };
        let mut root = state.rest.clone();
        root.insert("clients".into(), Value::Object(state.clients.iter().map(Stored::write).collect()));
        root.insert("refresh_tokens".into(), grants(&state.refreshes));
        root.insert("access_tokens".into(), grants(&state.accesses));
        let _ = json::save(&self.file, Value::Object(root).to_string().as_bytes());
    }

    /// The id of a new client, and since when it is one.
    pub(super) fn register(&self, name: &str, redirects: Vec<String>) -> Result<(String, i64), NoClient> {
        let id = token().ok_or(NoClient::Failed)?;
        let created = self.surroundings.now();
        let mut state = self.state();
        if state.clients.len() >= MOST_CLIENTS {
            // the oldest one makes room, but not one that has a token or may just be signing in
            let is_used = |client: &Stored| {
                created - client.created < CODE_LIFETIME + ASK_TIME
                    || state.refreshes.values().any(|grant| grant.client == client.id)
            };
            let unused = state.clients.iter().enumerate().filter(|(_, client)| !is_used(client));
            let oldest = unused.min_by_key(|(_, client)| client.created).map(|(at, _)| at);
            state.clients.remove(oldest.ok_or(NoClient::TooMany)?);
        }
        state.clients.push(Stored { id: id.clone(), name: name.into(), redirects, created, raw: Map::new() });
        self.save(&state);
        Ok((id, created))
    }

    /// Asks the viewer whether a client may operate the box. The answer is an id to wait with, None while there is a
    /// question already or shall be none.
    pub(super) fn ask(self: &Arc<Self>, wish: Wish, host: &str, viewer: &dyn Viewer) -> Option<String> {
        let id = token()?;
        let now = self.surroundings.steady();
        let name = {
            let mut state = self.state();
            // what nobody answered is over when the question has gone
            state.asked.retain(|_, a| now - a.started <= ASK_TIME + if a.answer.is_none() { 30 } else { 60 });
            state.last_asked.retain(|_, at| now - *at <= ASK_EVERY);
            let is_open = state.asked.values().any(|asked| asked.answer.is_none());
            if is_open || now < state.quiet_until || state.last_asked.contains_key(&wish.client) {
                return None;
            }
            let name = state.client(&wish.client)?.name.clone();
            state.last_asked.insert(wish.client.clone(), now);
            state.asked.insert(id.clone(), Asked { wish, answer: None, started: now });
            name
        };
        let (own, of) = (self.clone(), id.clone());
        let about = About::Assistant { name, host: host.into() };
        if !viewer.ask(Question::new(about, move |yes| own.answered(&of, yes))) {
            let mut state = self.state();
            state.asked.remove(&id);
            // nobody said no
            state.quiet_until = i64::MIN;
            return None;
        }
        Some(id)
    }

    fn answered(&self, id: &str, yes: bool) {
        let mut state = self.state();
        if let Some(asked) = state.asked.get_mut(id) {
            asked.answer.get_or_insert(yes);
        }
        if !yes {
            state.quiet_until = self.surroundings.steady() + QUIET;
        }
    }

    /// What the viewer said so far; an answer is given out once.
    pub(super) fn answer(&self, id: &str) -> Said {
        let now = self.surroundings.steady();
        let mut state = self.state();
        match state.asked.get(id) {
            None => return Said::Unknown,
            Some(asked) if asked.answer.is_none() && now - asked.started <= ASK_TIME + 30 => return Said::Pending,
            Some(_) => {}
        }
        let Some(asked) = state.asked.remove(id) else { return Said::Unknown };
        if asked.answer != Some(true) {
            return Said::No(asked.wish);
        }
        let code = token();
        if let Some(code) = &code {
            state.codes.retain(|_, (_, until)| *until > now);
            state.codes.insert(code.clone(), (asked.wish.clone(), now + CODE_LIFETIME));
        }
        Said::Yes(asked.wish, code)
    }

    /// Tokens for a code. It is good for one try, right or wrong.
    pub(super) fn tokens_for_code(
        &self,
        client: &str,
        code: &str,
        redirect: &str,
        verifier: &str,
    ) -> Result<Tokens, NoTokens> {
        let now = self.surroundings.steady();
        let mut state = self.state();
        let (wish, until) = state.codes.remove(code).ok_or(NoTokens::Refused("unknown code"))?;
        let fits = wish.client == client && wish.redirect == redirect && sha256(verifier) == wish.challenge;
        if until <= now || !fits || state.client(client).is_none() {
            return Err(NoTokens::Refused("the code does not match"));
        }
        self.issue(&mut state, client)
    }

    /// The next tokens for the one that is for that. It works once.
    pub(super) fn next_tokens(&self, client: &str, refresh: &str) -> Result<Tokens, NoTokens> {
        let now = self.surroundings.now();
        let mut state = self.state();
        let hash = sha256(refresh);
        let is_good = |grant: &Grant| grant.expires > now && grant.client == client;
        if !state.refreshes.get(&hash).is_some_and(is_good) || state.client(client).is_none() {
            return Err(NoTokens::Refused("unknown refresh token"));
        }
        state.refreshes.remove(&hash);
        self.issue(&mut state, client)
    }

    fn issue(&self, state: &mut State, client: &str) -> Result<Tokens, NoTokens> {
        let now = self.surroundings.now();
        let (Some(access), Some(refresh)) = (token(), token()) else { return Err(NoTokens::Failed) };
        let grant = |lifetime| Grant { client: client.into(), expires: now + lifetime };
        state.accesses.retain(|_, grant| grant.expires > now);
        state.refreshes.retain(|_, grant| grant.expires > now);
        state.accesses.insert(sha256(&access), grant(ACCESS_LIFETIME));
        state.refreshes.insert(sha256(&refresh), grant(REFRESH_LIFETIME));
        self.save(state);
        Ok(Tokens { access, refresh })
    }
}

impl State {
    fn client(&self, id: &str) -> Option<&Stored> {
        self.clients.iter().find(|client| client.id == id)
    }
}

impl Stored {
    fn read((id, value): (String, Value)) -> Option<Self> {
        let redirects = value["redirect_uris"].as_array().into_iter().flatten();
        let redirects = redirects.filter_map(|address| address.as_str().map(str::to_owned)).collect();
        let (name, created) = (json::text(&value, "name"), value["created"].as_i64().unwrap_or(0));
        let Value::Object(raw) = value else { return None };
        Some(Self { id, name, redirects, created, raw })
    }

    fn write(&self) -> (String, Value) {
        let mut raw = self.raw.clone();
        raw.insert("name".into(), self.name.as_str().into());
        raw.insert("created".into(), self.created.into());
        raw.insert("redirect_uris".into(), self.redirects.clone().into());
        (self.id.clone(), Value::Object(raw))
    }
}
