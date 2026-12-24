//! The REST calls the app needs, and fetching and sending files.

use crate::alerts::Preferences;
use crate::avatars::{Avatar, Told};
use crate::gate::{Call, Gate, Outcome, Pass, Who};
use crate::model::{Detail, Gif, Grants, Message, Person, Rights, Role, RoomInfo, Roster, Rules, Status, Subscription, time, to_iso};
use reqwest::header::{COOKIE, HeaderMap, HeaderValue};
use reqwest::{RequestBuilder, Url, multipart};
use serde_json::{Map, Value, json};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Only these may be reached without encryption.
const ALLOWED_HOSTS: [&str; 2] = ["localhost", "127.0.0.1"];
/// The one real server this run may talk to. Only [`allow_trial`] sets it, and nothing changes it afterwards.
static TRIAL: OnceLock<Url> = OnceLock::new();
pub const PAGE: usize = 100;
/// Pinned or starred messages in one answer. No more are asked for.
const KEPT: usize = 50;
/// Members in one answer, which is the most the server gives, and how many answers are asked for at most.
const MEMBERS: usize = 100;
const MEMBER_PAGES: usize = 3;
const AVATAR_TIME: Duration = Duration::from_secs(30);
/// A file may take any time to leave, but not this long without a byte moving.
const UPLOAD_SILENCE: Duration = Duration::from_secs(30);
/// How long the server may think about a file it has: the last bytes may still be on their way, and it makes thumbnails.
const UPLOAD_ANSWER: Duration = Duration::from_secs(60);
/// The least time between two reports of how much has left.
pub(crate) const REPORT_EVERY: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("{0}")]
    Stopped(String),
    #[error("The server asked us to slow down.")]
    TooMany,
    #[error("The server had a problem ({0}).")]
    Server(String),
    #[error("The server can't be reached.")]
    Unreachable,
    #[error("Your login is no longer valid.")]
    LoggedOut,
    #[error("Enter the code from your authenticator app or email.")]
    CodeNeeded,
    #[error("{0}")]
    Rejected(String),
}

#[derive(Clone, PartialEq)]
pub struct Session {
    pub server: String,
    pub uid: String,
    pub username: String,
    pub token: String,
}

// Written by hand so a token can never end up in a log.
impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Session({} at {})", self.username, self.server)
    }
}

/// For a trial on a real server, which is always read-only and ends by itself, see `engine.rs`.
pub(crate) fn allow_trial(address: &str) -> Result<(), Error> {
    let url = Url::parse(address.trim()).ok().filter(|u| u.scheme() == "https" && u.host_str().is_some() && u.username().is_empty() && u.password().is_none() && u.path() == "/" && u.query().is_none());
    TRIAL.set(url.ok_or_else(|| Error::Rejected("The address for a trial has to be like https://chat.example.com".into()))?).map_err(|_| Error::Rejected("There is a trial already.".into()))
}

pub fn check_server(address: &str) -> Result<Url, Error> {
    check(address, TRIAL.get())
}

fn check(address: &str, trial: Option<&Url>) -> Result<Url, Error> {
    let address = address.trim().trim_end_matches('/');
    let full = if address.contains("://") { address.to_owned() } else { format!("https://{address}") };
    let url = Url::parse(&full).map_err(|_| Error::Rejected("That is not a valid server address.".into()))?;
    match url.host_str() {
        Some(h) if ALLOWED_HOSTS.contains(&h) && matches!(url.scheme(), "http" | "https") => Ok(url),
        // The origin is the scheme, the host and the port, so never without encryption.
        Some(_) if url.scheme() == "https" && trial.is_none_or(|t| t.origin() == url.origin()) => Ok(url),
        _ if trial.is_some() => Err(Error::Rejected("This trial only connects to the server it was set up for.".into())),
        _ => Err(Error::Rejected("The address has to start with https://".into())),
    }
}

/// The address of a file on our own server, or nothing for anything else. `path` comes from other people.
pub fn file_url(server: &str, path: &str) -> Option<Url> {
    // Encoded dots and slashes could mean another path to the server than they do here.
    let lower = path.to_ascii_lowercase();
    if path.contains(|c: char| c == '\\' || c.is_control()) || ["%2e", "%2f", "%5c", "%252e", "%252f", "%255c"].iter().any(|s| lower.contains(s)) {
        return None;
    }
    let base = check_server(server).ok()?;
    let mut url = base.join(path).ok()?;
    if url.origin() != base.origin() || !url.username().is_empty() || url.password().is_some() || !url.path().starts_with("/file-upload/") {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

/// Why a file did not come.
#[derive(Clone, Debug, PartialEq)]
pub enum Miss {
    /// Asking again would give the same answer.
    Refused(String),
    /// The connection or the server failed. It may work later.
    Later(String),
}

impl Miss {
    pub fn why(&self) -> &str {
        let (Self::Refused(why) | Self::Later(why)) = self;
        why
    }
}

const ELSEWHERE: &str = "The server keeps this file at another address, which the app does not open.";

/// A file on its way. It holds its place at the gate until it is dropped, and is logged then.
pub struct Incoming {
    response: reqwest::Response,
    gate: Arc<Gate>,
    call: Call,
    _pass: Pass,
    started: Instant,
    received: u64,
    result: &'static str,
}

impl Incoming {
    pub fn total(&self) -> Option<u64> {
        self.response.content_length()
    }

    pub fn is_svg(&self) -> bool {
        self.response.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("image/svg"))
    }

    pub async fn chunk(&mut self) -> Result<Option<impl AsRef<[u8]> + use<>>, Miss> {
        match self.response.chunk().await {
            Ok(Some(c)) => {
                self.received += c.len() as u64;
                Ok(Some(c))
            }
            Ok(None) => {
                self.end("200", Outcome::Fine);
                Ok(None)
            }
            Err(e) => {
                let (word, outcome, why) = no_file(&e);
                self.end(word, outcome);
                Err(Miss::Later(why.into()))
            }
        }
    }

    /// We don't want the rest. The server did nothing wrong.
    pub fn refuse(&mut self, word: &'static str, why: &str) -> Miss {
        self.end(word, Outcome::Fine);
        Miss::Refused(why.into())
    }

    fn end(&mut self, word: &'static str, outcome: Outcome) {
        if self.result.is_empty() {
            self.result = word;
            self.gate.report(outcome);
        }
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let result = if self.result.is_empty() { "dropped" } else { self.result };
        self.gate.note(self.call.path(), result, self.started.elapsed(), self.received as usize);
    }
}

fn no_file(e: &reqwest::Error) -> (&'static str, Outcome, &'static str) {
    if e.is_connect() {
        ("unreachable", Outcome::Unreachable, "The server can't be reached.")
    } else if e.is_timeout() {
        ("timeout", Outcome::ServerTrouble, "The server stopped sending, so the app gave up.")
    } else {
        ("broken", Outcome::ServerTrouble, "The connection was lost before the whole file had arrived.")
    }
}

/// Lists are asked for from a minute earlier than needed, which covers writes that were in progress.
const OVERLAP: i64 = 60_000;

pub struct Lists {
    /// The photo of every channel and group in the list, or that it has none.
    pub(crate) avatars: Vec<(Avatar, Told)>,
    pub subscriptions: Vec<Subscription>,
    /// Some chats are gone. The server doesn't say which, only the ids of entries the app doesn't keep.
    pub gone: bool,
    pub rooms: Vec<RoomInfo>,
    /// Pass this back next time to get only what changed.
    pub cursor: i64,
}

/// In a test build, the certificate of the benchmark's own server on this PC, named in RO_TEST_ROOT.
#[cfg(feature = "driver")]
pub fn test_root() -> Option<Vec<u8>> {
    std::fs::read(std::env::var_os("RO_TEST_ROOT")?).ok()
}

/// A normal build trusts what Windows trusts, and nothing else.
fn trusting(client: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    #[cfg(feature = "driver")]
    if let Some(root) = test_root().and_then(|pem| reqwest::Certificate::from_pem(&pem).ok()) {
        return client.tls_certs_merge([root]);
    }
    client
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    /// For files: no limit on the whole time, only on silence, and no compression, so the size is known.
    files: reqwest::Client,
    /// For sending files: no limit of its own, `media` watches that bytes move.
    uploads: reqwest::Client,
    pub gate: Arc<Gate>,
}

impl Api {
    pub fn new(gate: Arc<Gate>) -> Self {
        let client = || trusting(reqwest::Client::builder())
            .user_agent(concat!("RocketOxide/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none()) // never follow the server to another address
            .no_proxy()
            .connect_timeout(Duration::from_secs(10));
        let http = client().timeout(Duration::from_secs(20)).build().expect("valid settings");
        let files = client().read_timeout(Duration::from_secs(30)).no_gzip().build().expect("valid settings");
        let uploads = client().build().expect("valid settings");
        Self { http, files, uploads, gate }
    }

    /// Asks for one file. `limit` is for the whole transfer. The login goes in the headers, never in the address.
    pub async fn file(&self, s: &Session, path: &str, who: Who, limit: Option<Duration>, on_sent: impl FnOnce()) -> Result<Incoming, Miss> {
        let url = file_url(&s.server, path).ok_or_else(|| Miss::Refused("That is not a file on this server.".into()))?;
        let mut request = self.files.get(url).header("X-Auth-Token", &s.token).header("X-User-Id", &s.uid);
        if let Some(limit) = limit {
            request = request.timeout(limit);
        }
        self.stream(Call::File, who, request, on_sent).await
    }

    /// Asks for a profile photo. `/avatar` is not part of the API and reads the login from cookies or from the
    /// address. Addresses get logged, so it is the cookies.
    pub(crate) async fn avatar(&self, s: &Session, who: &Avatar, on_sent: impl FnOnce()) -> Result<Incoming, Miss> {
        let refused = || Miss::Refused("That is not a photo on this server.".into());
        let mut url = check_server(&s.server).map_err(|_| refused())?.join("/avatar").map_err(|_| refused())?;
        {
            let mut path = url.path_segments_mut().map_err(|()| refused())?;
            if matches!(who, Avatar::Room(_)) {
                path.push("room");
            }
            path.push(who.name().ok_or_else(refused)?);
        }
        let mut cookie = HeaderValue::from_str(&format!("rc_uid={}; rc_token={}", s.uid, s.token)).map_err(|_| refused())?;
        cookie.set_sensitive(true);
        let request = self.files.get(url).header(COOKIE, cookie).timeout(AVATAR_TIME);
        self.stream(Call::Avatar, Who::Background, request, on_sent).await
    }

    /// Waits for its turn at the gate, sends, and hands over an answer whose body is the file.
    async fn stream(&self, call: Call, who: Who, request: RequestBuilder, on_sent: impl FnOnce()) -> Result<Incoming, Miss> {
        let pass = self.gate.enter(call, who).await.map_err(Miss::Later)?;
        on_sent();
        let started = Instant::now();
        let response = match request.send().await {
            Ok(r) => r,
            Err(e) => {
                let (word, outcome, why) = no_file(&e);
                self.gate.note(call.path(), word, started.elapsed(), 0);
                self.gate.report(outcome);
                return Err(Miss::Later(why.into()));
            }
        };
        let status = response.status().as_u16();
        let packed = response.headers().get("content-encoding").is_some_and(|v| v != "identity");
        if status == 200 && !packed {
            return Ok(Incoming { response, gate: self.gate.clone(), call, _pass: pass, started, received: 0, result: "" });
        }
        self.gate.note(call.path(), &status.to_string(), started.elapsed(), 0);
        if status == 429 {
            let asked = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
            self.gate.report(Outcome::TooMany(asked.map(Duration::from_secs)));
            return Err(Miss::Later(Error::TooMany.to_string()));
        }
        if status >= 500 {
            self.gate.report(Outcome::ServerTrouble);
            return Err(Miss::Later(Error::Server(format!("HTTP {status}")).to_string()));
        }
        self.gate.report(Outcome::Fine);
        Err(Miss::Refused(match status {
            200 => "The server packed this file in a way the app does not read.".into(),
            300..=399 => ELSEWHERE.into(),
            401 | 403 => "The server does not let you have this file.".into(),
            404 => "The server no longer has this file.".into(),
            _ => format!("The server said no (HTTP {status})."),
        }))
    }

    async fn send(&self, server: &str, auth: Option<&Session>, call: Call, who: Who, query: &[(&str, String)], body: Option<Value>, on_sent: impl FnOnce()) -> Result<Value, Error> {
        let mut url = address(server, call, &[])?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let _pass = self.gate.enter(call, who).await.map_err(Error::Stopped)?;
        on_sent();
        let mut request = signed(if call.is_post() { self.http.post(url) } else { self.http.get(url) }, auth);
        if let Some(b) = body {
            request = request.json(&b);
        }
        let started = Instant::now();
        self.answer(call, auth.is_some(), started, read(request).await)
    }

    /// A request that got no answer.
    fn lost(&self, call: Call, started: Instant, word: &str, outcome: Outcome, error: Error) -> Error {
        self.gate.note(call.path(), word, started.elapsed(), 0);
        self.gate.report(outcome);
        error
    }

    /// What the server's answer means, or the lack of one. The log and the gate learn of it here.
    fn answer(&self, call: Call, signed_in: bool, started: Instant, reply: reqwest::Result<Reply>) -> Result<Value, Error> {
        let (status, headers, bytes) = match reply {
            Ok(r) => r,
            Err(e) => {
                // A refused connection costs the server nothing. Silence may mean it is overloaded.
                let (outcome, error, word) = if e.is_connect() { (Outcome::Unreachable, Error::Unreachable, "unreachable") }
                    else if e.is_timeout() { (Outcome::ServerTrouble, Error::Server("no answer".into()), "timeout") }
                    else { (Outcome::ServerTrouble, Error::Server("broken answer".into()), "broken") };
                return Err(self.lost(call, started, word, outcome, error));
            }
        };
        self.gate.note(call.path(), &status.to_string(), started.elapsed(), bytes.len());
        let json: Option<Value> = serde_json::from_slice(&bytes).ok();
        let reason = json.as_ref().and_then(|j| j["error"].as_str().or(j["message"].as_str())).unwrap_or("").to_owned();
        // The refusal of a method comes as JSON inside the text.
        let refusal: Value = serde_json::from_str(&reason).unwrap_or_default();
        let reason = refusal["error"]["reason"].as_str().map_or(reason.clone(), str::to_owned);
        if status == 429 || reason.contains("error-too-many-requests") || refusal["error"]["error"] == "too-many-requests" {
            let number = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
            let asked = number("retry-after").map(|s| s * 1000).or(number("x-ratelimit-reset").map(|t| t - now)).filter(|ms| *ms > 0);
            self.gate.report(Outcome::TooMany(asked.map(|ms| Duration::from_millis(ms as u64))));
            return Err(Error::TooMany);
        }
        if status >= 500 || refusal["error"]["error"] == 500 {
            self.gate.report(Outcome::ServerTrouble);
            return Err(Error::Server(format!("HTTP {status}")));
        }
        self.gate.report(Outcome::Fine);
        match (status, json) {
            (200, Some(j)) => Ok(j),
            _ if reason.contains("totp-required") => Err(Error::CodeNeeded),
            (401, _) if signed_in => Err(Error::LoggedOut),
            (401, _) => Err(Error::Rejected("Wrong username or password.".into())),
            (200, None) => Err(Error::Rejected("That address does not answer like a Rocket.Chat server.".into())),
            _ if reason.is_empty() => Err(Error::Rejected(format!("The server said no (HTTP {status})."))),
            _ => Err(Error::Rejected(reason)),
        }
    }

    /// Step one of sending a file: its bytes. `moved` counts those taken from the file, out of `total`,
    /// and `report` hears of it at most every [`REPORT_EVERY`]. Returns the id the server gave the file.
    pub(crate) async fn media(&self, s: &Session, rid: &str, part: multipart::Part, moved: &AtomicU64, total: u64, _pass: Pass, mut report: impl FnMut(u64)) -> Result<String, Error> {
        let call = Call::Media;
        let url = address(&s.server, call, &[rid])?;
        let request = signed(self.uploads.post(url), Some(s)).multipart(multipart::Form::new().part("file", part));
        let started = Instant::now();
        let reply = read(request);
        tokio::pin!(reply);
        // The first look comes a while after the caller's own report of the start.
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + REPORT_EVERY, REPORT_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let (mut seen, mut since) = (0, Instant::now());
        let answer = loop {
            tokio::select! {
                reply = &mut reply => break self.answer(call, true, started, reply)?,
                _ = tick.tick() => {
                    let sent = moved.load(Ordering::Relaxed);
                    if sent != seen {
                        (seen, since) = (sent, Instant::now());
                        report(sent);
                    }
                    if since.elapsed() > if sent == total { UPLOAD_ANSWER } else { UPLOAD_SILENCE } {
                        return Err(self.lost(call, started, "timeout", Outcome::ServerTrouble, Error::Server("no answer".into())));
                    }
                }
            }
        };
        answer["file"]["_id"].as_str().map(str::to_owned).ok_or_else(|| Error::Rejected("The server's answer was incomplete.".into()))
    }

    /// Step two: the message that shows the file. `on_sent` is called when it can no longer be taken back.
    pub(crate) async fn confirm(&self, s: &Session, rid: &str, file: &str, text: &str, thread: Option<&str>, on_sent: impl FnOnce()) -> Result<Option<Message>, Error> {
        let call = Call::MediaConfirm;
        let url = address(&s.server, call, &[rid, file])?;
        let mut body = json!({ "msg": text });
        if let Some(thread) = thread {
            body["tmid"] = json!(thread);
        }
        let _pass = self.gate.enter(call, Who::User).await.map_err(Error::Stopped)?;
        on_sent();
        let request = signed(self.http.post(url), Some(s)).json(&body).timeout(UPLOAD_ANSWER);
        let started = Instant::now();
        let answer = self.answer(call, true, started, read(request).await)?;
        Ok(Message::parse(&answer["message"]))
    }

    pub async fn login(&self, server: &str, user: &str, password: &str, code: Option<&str>) -> Result<Session, Error> {
        let mut body = json!({ "user": user, "password": password });
        if let Some(c) = code {
            body["code"] = json!(c);
        }
        let r = self.send(server, None, Call::Login, Who::User, &[], Some(body), || ()).await?;
        let get = |v: &Value| v.as_str().map(str::to_owned).ok_or(Error::Rejected("The login answer was incomplete.".into()));
        let d = &r["data"];
        Ok(Session {
            server: check_server(server)?.origin().ascii_serialization(),
            uid: get(&d["userId"])?,
            username: get(&d["me"]["username"])?,
            token: get(&d["authToken"])?,
        })
    }

    pub async fn logout(&self, s: &Session) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::Logout, Who::User, &[], Some(json!({})), || ()).await.map(|_| ())
    }

    /// The chat list, complete or only what changed since `cursor`.
    pub async fn lists(&self, s: &Session, cursor: Option<i64>) -> Result<Lists, Error> {
        let query: Vec<_> = cursor.map(|c| ("updatedSince", to_iso(c))).into_iter().collect();
        let (subs, rooms) = tokio::try_join!(
            self.send(&s.server, Some(s), Call::Subscriptions, Who::User, &query, None, || ()),
            self.send(&s.server, Some(s), Call::Rooms, Who::User, &query, None, || ()),
        )?;
        let list = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
        let (su, ru) = (list(&subs, "update"), list(&rooms, "update"));
        let newest = |l: &[Value]| l.iter().filter_map(|v| time(&v["_updatedAt"])).max().unwrap_or(0);
        Ok(Lists {
            avatars: ru.iter().filter_map(crate::avatars::of_room).collect(),
            // What went before the last list was made is not news.
            gone: cursor.is_some_and(|c| list(&subs, "remove").iter().any(|v| time(&v["_deletedAt"]).is_none_or(|t| t > c + OVERLAP))),
            cursor: newest(&su).max(newest(&ru)).saturating_sub(OVERLAP).max(cursor.unwrap_or(0)),
            subscriptions: su.iter().filter_map(Subscription::parse).collect(),
            rooms: ru.iter().filter_map(RoomInfo::parse).collect(),
        })
    }

    /// Everyone who is not offline, with the etag of their photo if they have one.
    pub async fn presence(&self, s: &Session) -> Result<Vec<(Person, Status, Option<String>)>, Error> {
        let r = self.send(&s.server, Some(s), Call::Presence, Who::User, &[], None, || ()).await?;
        Ok(r["users"].as_array().into_iter().flatten()
            .filter_map(|u| Some((Person::parse(u)?, Status::from_name(u["status"].as_str()?), u["avatarETag"].as_str().map(str::to_owned)))).collect())
    }

    /// The status text stays as it is.
    pub async fn set_status(&self, s: &Session, status: Status) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::SetStatus, Who::User, &[], Some(json!({ "status": status.name() })), || ()).await.map(|_| ())
    }

    /// Whether the server has a /giphy.
    pub async fn has_giphy(&self, s: &Session) -> Result<bool, Error> {
        let r = self.send(&s.server, Some(s), Call::Commands, Who::User, &[("count", "100".to_owned())], None, || ()).await?;
        Ok(Gif::offered(&r))
    }

    /// The GIFs /giphy offers for these words. No words get any.
    pub async fn gifs(&self, s: &Session, rid: &str, words: &str) -> Result<Vec<Gif>, Error> {
        let query = [("command", "giphy".to_owned()), ("params", words.to_owned()), ("roomId", rid.to_owned())];
        let r = self.send(&s.server, Some(s), Call::GifSearch, Who::User, &query, None, || ()).await?;
        Ok(Gif::parse_list(&r))
    }

    /// Has the server send one of them, in the chat or in a thread there.
    pub async fn send_gif(&self, s: &Session, rid: &str, thread: Option<&str>, words: &str, gif: &Gif) -> Result<(), Error> {
        let mut body = json!({ "command": "giphy", "params": words, "roomId": rid, "previewItem": { "id": gif.id, "type": "image", "value": gif.url } });
        if let Some(thread) = thread {
            body["tmid"] = json!(thread);
        }
        self.send(&s.server, Some(s), Call::GifSend, Who::User, &[], Some(body), || ()).await.map(|_| ())
    }

    /// Up to [`PAGE`] messages, ending at `before` or at the present. Reading does not mark anything as read.
    pub async fn history(&self, s: &Session, rid: &str, before: Option<i64>, who: Who, on_sent: impl FnOnce()) -> Result<Vec<Message>, Error> {
        // The server leaves out what was written at the end itself, so the end is one later.
        let end = before.map(|ts| json!({ "$date": ts + 1 }));
        // Null: don't count what is unread, which would be work for nothing. True: with the replies in threads, or
        // the app would take them for deleted.
        let ask = json!({ "msg": "method", "id": "1", "method": "loadHistory", "params": [rid, end, PAGE, null, true] });
        let r = self.send(&s.server, Some(s), Call::History, who, &[], Some(json!({ "message": ask.to_string() })), on_sent).await?;
        let answer: Value = r["message"].as_str().and_then(|m| serde_json::from_str(m).ok()).unwrap_or_default();
        let messages = answer["result"]["messages"].as_array().ok_or_else(|| Error::Rejected("The server does not let you read this chat.".into()))?;
        Ok(messages.iter().filter_map(Message::parse).collect())
    }
}

impl Api {
    /// A thread's newest answers, whether these are all of them, and with `first` also the message it started from.
    pub async fn thread(&self, s: &Session, id: &str, first: bool) -> Result<(Vec<Message>, bool), Error> {
        let query = [("tmid", id.to_owned()), ("count", PAGE.to_string()), ("sort", r#"{"ts":-1}"#.into())];
        let r = self.send(&s.server, Some(s), Call::Thread, Who::User, &query, None, || ()).await?;
        let mut all: Vec<Message> = r["messages"].as_array().into_iter().flatten().filter_map(Message::parse).collect();
        let complete = all.len() < PAGE;
        if first {
            let r = self.send(&s.server, Some(s), Call::Message, Who::User, &[("msgId", id.to_owned())], None, || ()).await?;
            all.extend(Message::parse(&r["message"]));
        }
        Ok((all, complete))
    }

    /// Who is in a chat, up to a few hundred, how many there are, and who has a role there. The newer call that gives
    /// all of it is not used, because it can make the server write to its database.
    pub async fn members(&self, s: &Session, rid: &str, private: bool) -> Result<Roster, Error> {
        let (call, mut all, mut asked) = (if private { Call::GroupMembers } else { Call::ChannelMembers }, vec![], 0);
        loop {
            let query = [("roomId", rid.to_owned()), ("count", MEMBERS.to_string()), ("offset", asked.to_string())];
            let r = self.send(&s.server, Some(s), call, Who::User, &query, None, || ()).await?;
            let page = r["members"].as_array().map_or(&[][..], |p| p.as_slice());
            all.extend(page.iter().filter_map(|u| Some((Person::parse(u)?, Status::from_name(u["status"].as_str().unwrap_or_default())))));
            asked += page.len();
            let total = r["total"].as_u64().map_or(asked, |n| n as usize);
            if page.is_empty() || asked >= total || asked >= MEMBERS * MEMBER_PAGES {
                let call = if private { Call::GroupRoles } else { Call::ChannelRoles };
                let r = self.send(&s.server, Some(s), call, Who::User, &[("roomId", rid.to_owned())], None, || ()).await?;
                return Ok(Roster { people: all, total, roles: Roster::parse_roles(&r) });
            }
        }
    }

    /// What the user has set for all chats.
    pub async fn preferences(&self, s: &Session, who: Who) -> Result<Preferences, Error> {
        self.send(&s.server, Some(s), Call::Me, who, &[], None, || ()).await.map(|me| Preferences::parse(&me))
    }

    pub async fn set_preferences(&self, s: &Session, changes: Map<String, Value>) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::Prefer, Who::User, &[], Some(json!({ "data": changes })), || ()).await.map(|_| ())
    }

    pub async fn set_alerts(&self, s: &Session, rid: &str, changes: Map<String, Value>) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::Alerts, Who::User, &[], Some(json!({ "roomId": rid, "notifications": changes })), || ()).await.map(|_| ())
    }

    /// `grants` is what is stored already, so that only later changes are asked for.
    pub async fn rights(&self, s: &Session, mut grants: Grants) -> Result<(Rights, Grants), Error> {
        let since: Vec<_> = (grants.newest > 0).then(|| ("updatedSince", to_iso(grants.newest))).into_iter().collect();
        let (me, permissions) = tokio::try_join!(
            self.send(&s.server, Some(s), Call::Me, Who::User, &[], None, || ()),
            self.send(&s.server, Some(s), Call::Permissions, Who::User, &since, None, || ()),
        )?;
        grants.update(&permissions);
        Ok((Rights::new(&me, &grants), grants))
    }

    /// Changes the topic or the announcement. An empty text removes it.
    pub async fn describe(&self, s: &Session, rid: &str, private: bool, what: Detail, text: &str) -> Result<(), Error> {
        let (call, body) = match what {
            Detail::Topic => (Call::Topic { private }, json!({ "roomId": rid, "topic": text })),
            Detail::Announcement => (Call::Announcement { private }, json!({ "roomId": rid, "announcement": text })),
        };
        self.send(&s.server, Some(s), call, Who::User, &[], Some(body), || ()).await.map(|_| ())
    }

    pub async fn set_role(&self, s: &Session, rid: &str, private: bool, uid: &str, role: Role, on: bool) -> Result<(), Error> {
        let call = Call::Role { role, on, private };
        self.send(&s.server, Some(s), call, Who::User, &[], Some(json!({ "roomId": rid, "userId": uid })), || ()).await.map(|_| ())
    }

    pub async fn rules(&self, s: &Session) -> Result<Rules, Error> {
        let query = [("_id", Rules::NAMES.join(",")), ("count", "20".into())];
        self.send(&s.server, Some(s), Call::Settings, Who::Background, &query, None, || ()).await.map(|r| Rules::parse(&r["settings"]))
    }

    pub async fn react(&self, s: &Session, id: &str, emoji: &str, on: bool) -> Result<(), Error> {
        let body = json!({ "messageId": id, "emoji": emoji, "shouldReact": on });
        self.send(&s.server, Some(s), Call::React, Who::User, &[], Some(body), || ()).await.map(|_| ())
    }

    pub async fn delete(&self, s: &Session, rid: &str, id: &str) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::Delete, Who::User, &[], Some(json!({ "roomId": rid, "msgId": id })), || ()).await.map(|_| ())
    }

    pub async fn favourite(&self, s: &Session, rid: &str, on: bool) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::Favourite, Who::User, &[], Some(json!({ "roomId": rid, "favorite": on })), || ()).await.map(|_| ())
    }

    /// A chat's pinned messages, or with `star` the ones the user has starred there: the newest [`KEPT`], and how many
    /// there are.
    pub async fn kept(&self, s: &Session, rid: &str, star: bool) -> Result<(Vec<Message>, usize), Error> {
        let call = if star { Call::StarredMessages } else { Call::PinnedMessages };
        let query = [("roomId", rid.to_owned()), ("count", KEPT.to_string()), ("offset", "0".into()), ("sort", r#"{"ts":-1}"#.into())];
        let r = self.send(&s.server, Some(s), call, Who::User, &query, None, || ()).await?;
        let all: Vec<Message> = r["messages"].as_array().into_iter().flatten().filter_map(Message::parse).collect();
        let total = r["total"].as_u64().map_or(all.len(), |n| n as usize);
        Ok((all, total))
    }

    /// Pins a message or takes the pin away, or with `star` the same for the user's star.
    pub async fn keep(&self, s: &Session, id: &str, star: bool, on: bool) -> Result<(), Error> {
        let call = match (star, on) {
            (false, true) => Call::Pin,
            (false, false) => Call::Unpin,
            (true, true) => Call::Star,
            (true, false) => Call::Unstar,
        };
        self.send(&s.server, Some(s), call, Who::User, &[], Some(json!({ "messageId": id })), || ()).await.map(|_| ())
    }

    pub async fn show(&self, s: &Session, rid: &str) -> Result<(), Error> {
        self.send(&s.server, Some(s), Call::Show, Who::User, &[], Some(json!({ "roomId": rid })), || ()).await.map(|_| ())
    }
}

/// The address of a call, with what names the chat or file after it.
fn address(server: &str, call: Call, names: &[&str]) -> Result<Url, Error> {
    let invalid = || Error::Rejected("Invalid address.".into());
    let mut url = check_server(server)?.join(&format!("/api/v1/{}", call.path())).map_err(|_| invalid())?;
    url.path_segments_mut().map_err(|()| invalid())?.extend(names);
    Ok(url)
}

fn signed(request: RequestBuilder, auth: Option<&Session>) -> RequestBuilder {
    match auth {
        Some(s) => request.header("X-Auth-Token", &s.token).header("X-User-Id", &s.uid),
        None => request,
    }
}

type Reply = (u16, HeaderMap, Vec<u8>);

/// Sends a request and waits for all of the answer.
async fn read(request: RequestBuilder) -> reqwest::Result<Reply> {
    let response = request.send().await?;
    let (status, headers) = (response.status().as_u16(), response.headers().clone());
    Ok((status, headers, response.bytes().await?.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_encrypted_or_on_this_pc() {
        for ok in ["http://localhost:3000", "http://127.0.0.1:3100/", "chat.example.com", "https://chat.example.com"] {
            assert!(check_server(ok).is_ok(), "{ok}");
        }
        for no in ["http://chat.example.com", "http://localhost.example.com", "http://localhost@example.com", "ftp://localhost", "file:///c:/", ""] {
            assert!(check_server(no).is_err(), "{no}");
        }
    }

    #[test]
    fn a_trial_allows_one_address_more() {
        let trial = Url::parse("https://chat.example.com").unwrap();
        for ok in ["https://chat.example.com", "chat.example.com", " https://chat.example.com/ ", "https://chat.example.com:443", "http://localhost:3000"] {
            assert!(check(ok, Some(&trial)).is_ok(), "{ok}");
        }
        for no in ["http://chat.example.com", "https://chat.example.com:8443", "https://example.com", "https://chat.example.com.evil.com", "https://chat.example.com@evil.com", "https://www.chat.example.com", "wss://chat.example.com"] {
            assert!(check(no, Some(&trial)).is_err(), "{no}");
        }
        for no in ["http://chat.example.com", "chat.example.com", "https://someone@chat.example.com", "https://chat.example.com/path", "https://chat.example.com?x", ""] {
            assert!(allow_trial(no).is_err(), "{no}");
        }
        assert!(TRIAL.get().is_none());
    }

    #[test]
    fn only_files_of_our_own_server_are_asked_for() {
        let server = "http://localhost:3000";
        let url = |p: &str| file_url(server, p).map(String::from);
        assert_eq!(url("/file-upload/abc/menu%20one.png").unwrap(), "http://localhost:3000/file-upload/abc/menu%20one.png");
        assert_eq!(url("/file-upload/abc/Καλημέρα 50%25.png?download&rc_token=x#y").unwrap(), "http://localhost:3000/file-upload/abc/%CE%9A%CE%B1%CE%BB%CE%B7%CE%BC%CE%AD%CF%81%CE%B1%2050%25.png");
        assert!(url("http://localhost:3000/file-upload/abc/x").is_some());
        for no in [
            "", "/", "/api/v1/users.list", "file-upload-not/abc", "/file-upload", "/file-uploads/abc/x",
            "//other.host/file-upload/abc/x", "http://other.host/file-upload/abc/x", "https://localhost:3000/file-upload/abc/x", "http://localhost:3001/file-upload/abc/x",
            "http://127.0.0.1:3000/file-upload/abc/x", "http://someone@localhost:3000/file-upload/abc/x", "file:///file-upload/abc/x",
            "/file-upload/../api/v1/users.list", "/file-upload/abc/../../api/v1/me", "/file-upload/%2e%2e/api/v1/me", "/file-upload/.%2E/api", "/file-upload/abc%2f..%2f..%2fapi",
            "/file-upload/%252e%252e/api", "/file-upload\\..\\api", "\\\\other.host\\file-upload\\x", "/file-upload/abc/%5c..", "/file-upload/.\t./api", " //other.host/file-upload/a/b",
        ] {
            assert_eq!(url(no), None, "{no:?}");
        }
    }

    #[test]
    fn a_session_never_prints_its_token() {
        let s = Session { server: "http://localhost".into(), uid: "u".into(), username: "bo".into(), token: "very-secret".into() };
        assert!(!format!("{s:?}").contains("very-secret"));
    }
}
