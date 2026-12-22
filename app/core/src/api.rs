//! The REST calls version 1 needs. Nothing here writes to the server except logging in and out.

use crate::gate::{Call, Gate, Outcome, Who};
use crate::model::{Message, RoomInfo, RoomKind, Status, Subscription, time, to_iso};
use reqwest::Url;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Until both the user and the server's admin agree, the app refuses every other address.
const ALLOWED_HOSTS: [&str; 2] = ["localhost", "127.0.0.1"];
pub const PAGE: usize = 100;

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

pub fn check_server(address: &str) -> Result<Url, Error> {
    let address = address.trim().trim_end_matches('/');
    let full = if address.contains("://") { address.to_owned() } else { format!("https://{address}") };
    let url = Url::parse(&full).map_err(|_| Error::Rejected("That is not a valid server address.".into()))?;
    match url.host_str() {
        Some(h) if ALLOWED_HOSTS.contains(&h) && matches!(url.scheme(), "http" | "https") => Ok(url),
        _ => Err(Error::Rejected("This version only connects to the test server on this PC.".into())),
    }
}

pub struct Lists {
    pub subscriptions: Vec<Subscription>,
    pub removed: Vec<String>,
    pub rooms: Vec<RoomInfo>,
    /// Pass this back next time to get only what changed.
    pub cursor: i64,
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    pub gate: Arc<Gate>,
}

impl Api {
    pub fn new(gate: Arc<Gate>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("RocketOxide/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none()) // never follow the server to another address
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build().expect("valid settings");
        Self { http, gate }
    }

    async fn send(&self, server: &str, auth: Option<&Session>, call: Call, who: Who, query: &[(&str, String)], body: Option<Value>, on_sent: impl FnOnce()) -> Result<Value, Error> {
        let mut url = check_server(server)?.join(&format!("/api/v1/{}", call.path())).map_err(|_| Error::Rejected("Invalid address.".into()))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let _pass = self.gate.enter(call, who).await.map_err(Error::Stopped)?;
        on_sent();
        let mut request = if call.is_post() { self.http.post(url) } else { self.http.get(url) };
        if let Some(s) = auth {
            request = request.header("X-Auth-Token", &s.token).header("X-User-Id", &s.uid);
        }
        if let Some(b) = body {
            request = request.json(&b);
        }
        let started = Instant::now();
        let reply = match request.send().await {
            Ok(r) => {
                let (status, headers) = (r.status().as_u16(), r.headers().clone());
                r.bytes().await.map(|b| (status, headers, b))
            }
            Err(e) => Err(e),
        };
        let (status, headers, bytes) = match reply {
            Ok(r) => r,
            Err(e) => {
                // A refused connection costs the server nothing. Silence may mean it is overloaded.
                let (outcome, error, word) = if e.is_connect() { (Outcome::Unreachable, Error::Unreachable, "unreachable") }
                    else if e.is_timeout() { (Outcome::ServerTrouble, Error::Server("no answer".into()), "timeout") }
                    else { (Outcome::ServerTrouble, Error::Server("broken answer".into()), "broken") };
                self.gate.note(call.path(), word, started.elapsed(), 0);
                self.gate.report(outcome);
                return Err(error);
            }
        };
        self.gate.note(call.path(), &status.to_string(), started.elapsed(), bytes.len());
        let json: Option<Value> = serde_json::from_slice(&bytes).ok();
        let reason = json.as_ref().and_then(|j| j["error"].as_str().or(j["message"].as_str())).unwrap_or("").to_owned();
        if status == 429 || reason.contains("error-too-many-requests") {
            let number = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
            let asked = number("retry-after").map(|s| s * 1000).or(number("x-ratelimit-reset").map(|t| t - now)).filter(|ms| *ms > 0);
            self.gate.report(Outcome::TooMany(asked.map(|ms| Duration::from_millis(ms as u64))));
            return Err(Error::TooMany);
        }
        if status >= 500 {
            self.gate.report(Outcome::ServerTrouble);
            return Err(Error::Server(format!("HTTP {status}")));
        }
        self.gate.report(Outcome::Fine);
        match (status, json) {
            (200, Some(j)) => Ok(j),
            _ if reason.contains("totp-required") => Err(Error::CodeNeeded),
            (401, _) if auth.is_some() => Err(Error::LoggedOut),
            (401, _) => Err(Error::Rejected("Wrong username or password.".into())),
            (200, None) => Err(Error::Rejected("That address does not answer like a Rocket.Chat server.".into())),
            _ if reason.is_empty() => Err(Error::Rejected(format!("The server said no (HTTP {status})."))),
            _ => Err(Error::Rejected(reason)),
        }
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
            removed: list(&subs, "remove").iter().filter_map(|v| v["rid"].as_str().map(str::to_owned)).collect(),
            // A minute of overlap covers writes that were in progress.
            cursor: newest(&su).max(newest(&ru)).saturating_sub(60_000).max(cursor.unwrap_or(0)),
            subscriptions: su.iter().filter_map(Subscription::parse).collect(),
            rooms: ru.iter().filter_map(RoomInfo::parse).collect(),
        })
    }

    /// Everyone who is not offline.
    pub async fn presence(&self, s: &Session) -> Result<Vec<(String, Status)>, Error> {
        let r = self.send(&s.server, Some(s), Call::Presence, Who::User, &[], None, || ()).await?;
        Ok(r["users"].as_array().into_iter().flatten()
            .filter_map(|u| Some((u["_id"].as_str()?.to_owned(), Status::from_name(u["status"].as_str()?)))).collect())
    }

    /// Up to [`PAGE`] messages, ending at `before` or at the present. Reading does not mark anything as read.
    pub async fn history(&self, s: &Session, rid: &str, kind: RoomKind, before: Option<i64>, who: Who, on_sent: impl FnOnce()) -> Result<Vec<Message>, Error> {
        // Without being asked, the server leaves replies in threads out, and the app would take them for deleted.
        let mut query = vec![("roomId", rid.to_owned()), ("count", PAGE.to_string()), ("showThreadMessages", "true".into())];
        if let Some(ts) = before {
            query.push(("latest", to_iso(ts)));
            query.push(("inclusive", "true".into()));
        }
        let r = self.send(&s.server, Some(s), history_call(kind), who, &query, None, on_sent).await?;
        Ok(r["messages"].as_array().into_iter().flatten().filter_map(Message::parse).collect())
    }
}

pub fn history_call(kind: RoomKind) -> Call {
    match kind {
        RoomKind::Channel => Call::ChannelHistory,
        RoomKind::Group => Call::GroupHistory,
        RoomKind::Direct => Call::DirectHistory,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_pc_is_allowed() {
        for ok in ["http://localhost:3000", "http://127.0.0.1:3100/"] {
            assert!(check_server(ok).is_ok(), "{ok}");
        }
        for no in ["chat.example.com", "https://chat.example.com", "http://localhost.example.com", "http://localhost@example.com", "ftp://localhost", "file:///c:/", ""] {
            assert!(check_server(no).is_err(), "{no}");
        }
    }

    #[test]
    fn a_session_never_prints_its_token() {
        let s = Session { server: "http://localhost".into(), uid: "u".into(), username: "bo".into(), token: "very-secret".into() };
        assert!(!format!("{s:?}").contains("very-secret"));
    }
}
