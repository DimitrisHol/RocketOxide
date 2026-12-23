//! The one live connection. The server sends every new message, change and status over it,
//! and it carries what the user changes: messages sent, and chats marked as read or unread.

use crate::api::{Session, check_server};
use crate::avatars::Avatar;
use crate::gate::{Gate, Outcome, Write, backoff};
use crate::model::{Message, Notification, RoomInfo, Status, Subscription};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message as Frame;

#[derive(Clone, Debug, PartialEq)]
pub enum Live {
    /// Connected and subscribed. From here on nothing is missed.
    Ready,
    Lost { retry_in: Duration },
    LoggedOut,
    Message(Message),
    Deleted { id: String },
    Chat(Subscription),
    ChatGone(String),
    Room(RoomInfo),
    Status(String, Status),
    /// Someone started writing in a chat that is on screen, or stopped.
    Typing { rid: String, thread: Option<String>, who: String, on: bool },
    /// A photo changed: its new etag, or none when it was removed.
    Avatar(Avatar, Option<String>),
    Notification(Notification),
    /// The answer to `Ask::Write` with this key.
    Written { key: u32, result: Result<Value, String> },
}

pub enum Ask {
    /// The chats on screen. Only there we hear about deletions and who is writing.
    Open(Vec<String>),
    Write { key: u32, what: Write, params: Value },
}

pub const DROPPED: &str = "The connection dropped, so this may not have been sent.";

/// How long a chat must stay open before we ask for its deletions, so quick switching stays free.
const SETTLE: Duration = Duration::from_secs(2);
/// What we subscribe to for each of them.
const IN_CHAT: [&str; 2] = ["deleteMessage", "user-activity"];
const QUIET: Duration = Duration::from_secs(40);

enum End {
    Lost,
    LoggedOut,
    Closed,
}

/// Runs until the session ends or the app closes `asks`.
pub async fn run(session: Session, gate: Arc<Gate>, mut asks: UnboundedReceiver<Ask>, out: UnboundedSender<Live>) {
    let mut open: Vec<String> = vec![];
    let mut attempt = 0;
    loop {
        let started = Instant::now();
        match connection(&session, &gate, &mut asks, &mut open, &out).await {
            End::Closed => return,
            End::LoggedOut => {
                let _ = out.send(Live::LoggedOut);
                return;
            }
            End::Lost => {}
        }
        // Only a connection that lasted counts as recovered, so a flapping server sees fewer and fewer tries.
        attempt = if started.elapsed() > Duration::from_secs(60) { 1 } else { attempt + 1 };
        let wait = backoff(attempt);
        gate.note("live", "lost", started.elapsed(), 0);
        if out.send(Live::Lost { retry_in: wait }).is_err() {
            return;
        }
        let end = Instant::now() + wait;
        loop {
            tokio::select! {
                _ = sleep_until(end) => break,
                a = asks.recv() => match a {
                    Some(Ask::Open(rid)) => open = rid,
                    Some(Ask::Write { key, .. }) => { let _ = out.send(Live::Written { key, result: Err(DROPPED.into()) }); }
                    None => return,
                },
            }
        }
    }
}

/// None is Windows' own list of whom to trust. Only a test build can add the benchmark's server.
fn trusting() -> Option<tokio_tungstenite::Connector> {
    #[cfg(feature = "driver")]
    if let Some(root) = crate::api::test_root().and_then(|pem| native_tls::Certificate::from_pem(&pem).ok()) {
        return native_tls::TlsConnector::builder().add_root_certificate(root).build().ok().map(tokio_tungstenite::Connector::NativeTls);
    }
    None
}

async fn connection(s: &Session, gate: &Gate, asks: &mut UnboundedReceiver<Ask>, open: &mut Vec<String>, out: &UnboundedSender<Live>) -> End {
    let Ok(mut url) = check_server(&s.server) else { return End::LoggedOut };
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    if url.set_scheme(scheme).is_err() {
        return End::LoggedOut;
    }
    url.set_path("/websocket");
    let started = Instant::now();
    let Ok(Ok((socket, _))) = timeout(Duration::from_secs(15), tokio_tungstenite::connect_async_tls_with_config(url.as_str(), None, false, trusting())).await else { return End::Lost };
    gate.note("live", "connected", started.elapsed(), 0);
    let (mut tx, mut rx) = socket.split();
    macro_rules! send {
        ($v:expr) => {
            if tx.send(Frame::text($v.to_string())).await.is_err() {
                return End::Lost;
            }
        };
    }
    let subscribe = |id: &str, name: &str, param: String| json!({"msg": "sub", "id": id, "name": name, "params": [param, false]});
    send!(json!({"msg": "connect", "version": "1", "support": ["1"]}));

    let mut waiting_for = 6;
    let mut writing: HashMap<u32, (Write, Instant)> = HashMap::new();
    let ready_by = started + Duration::from_secs(30);
    let (mut last_heard, mut pinged) = (Instant::now(), false);
    // The chats we follow, each with the number of its subscriptions, and when to look at them again.
    let mut following: Vec<(String, u32)> = vec![];
    let mut switch_at = Some(Instant::now());
    let mut serial = 0u32;
    loop {
        let ready = waiting_for == 0;
        let quiet_at = if ready { last_heard + if pinged { QUIET * 2 } else { QUIET } } else { ready_by };
        tokio::select! {
            a = asks.recv() => match a {
                None => return End::Closed,
                Some(Ask::Open(rid)) => {
                    *open = rid;
                    switch_at = Some(Instant::now() + SETTLE);
                }
                Some(Ask::Write { key, .. }) if !ready => if out.send(Live::Written { key, result: Err(DROPPED.into()) }).is_err() { return End::Closed; },
                Some(Ask::Write { key, what, params }) => {
                    writing.insert(key, (what, Instant::now()));
                    send!(json!({"msg": "method", "id": format!("w{key}"), "method": what.method(), "params": params}));
                }
            },
            _ = sleep_until(switch_at.unwrap_or(started)), if ready && switch_at.is_some() => {
                switch_at = None;
                let (stay, leave): (Vec<_>, Vec<_>) = following.into_iter().partition(|(rid, _)| open.contains(rid));
                following = stay;
                for (_, n) in leave {
                    for what in IN_CHAT {
                        send!(json!({"msg": "unsub", "id": format!("chat{n}/{what}")}));
                    }
                }
                for rid in open.iter() {
                    if !following.iter().any(|(r, _)| r == rid) {
                        serial += 1;
                        for what in IN_CHAT {
                            send!(subscribe(&format!("chat{serial}/{what}"), "stream-notify-room", format!("{rid}/{what}")));
                        }
                        following.push((rid.clone(), serial));
                    }
                }
            },
            _ = sleep_until(quiet_at) => {
                if !ready || pinged {
                    return End::Lost;
                }
                pinged = true;
                send!(json!({"msg": "ping"}));
            },
            frame = rx.next() => {
                let text = match frame {
                    Some(Ok(Frame::Text(t))) => t,
                    Some(Ok(Frame::Close(_)) | Err(_)) | None => return End::Lost,
                    Some(Ok(_)) => continue,
                };
                (last_heard, pinged) = (Instant::now(), false);
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                match v["msg"].as_str().unwrap_or("") {
                    "ping" => send!(json!({"msg": "pong"})),
                    "connected" => send!(json!({"msg": "method", "id": "login", "method": "login", "params": [{"resume": s.token}]})),
                    "failed" => return End::Lost,
                    "result" if v["id"] == "login" => {
                        if !v["error"].is_null() {
                            // Only a real refusal ends the session. Anything else is tried again later.
                            let refused = v["error"]["error"].as_i64() == Some(403) || v["error"]["error"].as_i64() == Some(401);
                            return if refused { End::LoggedOut } else { End::Lost };
                        }
                        send!(subscribe("messages", "stream-room-messages", "__my_messages__".into()));
                        send!(subscribe("list", "stream-notify-user", format!("{}/subscriptions-changed", s.uid)));
                        send!(subscribe("rooms", "stream-notify-user", format!("{}/rooms-changed", s.uid)));
                        send!(subscribe("status", "stream-notify-logged", "user-status".into()));
                        send!(subscribe("photos", "stream-notify-logged", "updateAvatar".into()));
                        send!(subscribe("notifications", "stream-notify-user", format!("{}/notification", s.uid)));
                    }
                    "result" => if let Some((key, (what, sent))) = v["id"].as_str().and_then(|id| id.strip_prefix('w')?.parse().ok()).and_then(|k| writing.remove_entry(&k)) {
                        let result = written(&v);
                        gate.note(what.method(), if result.is_ok() { "answered" } else { "refused" }, sent.elapsed(), text.len());
                        gate.report(outcome(&v));
                        if out.send(Live::Written { key, result }).is_err() { return End::Closed; }
                    },
                    "ready" => {
                        let ours = v["subs"].as_array().into_iter().flatten().filter(|id| !id.as_str().unwrap_or("").starts_with("chat")).count();
                        if waiting_for > 0 && ours > 0 {
                            waiting_for = usize::saturating_sub(waiting_for, ours);
                            if waiting_for == 0 {
                                gate.note("live", "ready", started.elapsed(), 0);
                                if out.send(Live::Ready).is_err() { return End::Closed; }
                            }
                        }
                    }
                    "nosub" if !v["error"].is_null() && !v["id"].as_str().unwrap_or("").starts_with("chat") => {
                        gate.note("live", "subscription-refused", started.elapsed(), 0);
                        return End::Lost;
                    }
                    "changed" => if let Some(e) = event(&v) {
                        if out.send(e).is_err() { return End::Closed; }
                    },
                    _ => {}
                }
            }
        }
    }
}

/// What the server says about a change, in words for the user.
fn written(v: &Value) -> Result<Value, String> {
    let e = &v["error"];
    if e.is_null() {
        return Ok(v["result"].clone());
    }
    Err(match e["error"].as_str().unwrap_or("") {
        "too-many-requests" => "The server asked us to slow down.".into(),
        "error-not-allowed" => "You are not allowed to do this here.".into(),
        "error-message-size-exceeded" => "This message is too long for the server.".into(),
        _ => match e["reason"].as_str() {
            Some(r) if !r.is_empty() => format!("The server said no: {r}"),
            _ => "The server had a problem.".into(),
        },
    })
}

fn outcome(v: &Value) -> Outcome {
    let e = &v["error"]["error"];
    if e == "too-many-requests" { Outcome::TooMany(None) } else if e.as_i64() == Some(500) { Outcome::ServerTrouble } else { Outcome::Fine }
}

fn event(v: &Value) -> Option<Live> {
    let args = &v["fields"]["args"];
    let name = v["fields"]["eventName"].as_str().unwrap_or("");
    match v["collection"].as_str()? {
        "stream-room-messages" => Message::parse(&args[0]).map(Live::Message),
        "stream-notify-room" if name.ends_with("/deleteMessage") => Some(Live::Deleted { id: args[0]["_id"].as_str()?.to_owned() }),
        "stream-notify-room" if name.ends_with("/user-activity") => Some(Live::Typing {
            rid: name.strip_suffix("/user-activity")?.to_owned(), thread: args[2]["tmid"].as_str().map(str::to_owned),
            who: args[0].as_str().filter(|w| !w.is_empty())?.to_owned(), on: args[1].as_array()?.iter().any(|a| a == "user-typing"),
        }),
        "stream-notify-user" if name.ends_with("/subscriptions-changed") => {
            if args[0] == "removed" { Some(Live::ChatGone(args[1]["rid"].as_str()?.to_owned())) } else { Subscription::parse(&args[1]).map(Live::Chat) }
        }
        "stream-notify-user" if name.ends_with("/notification") => Notification::parse(&args[0]).map(Live::Notification),
        "stream-notify-user" if name.ends_with("/rooms-changed") && args[0] != "removed" => RoomInfo::parse(&args[1]).map(Live::Room),
        "stream-notify-logged" if name == "updateAvatar" => {
            let who = match args[0]["username"].as_str() {
                Some(name) => Avatar::Person(name.to_owned()),
                None => Avatar::Room(args[0]["rid"].as_str()?.to_owned()),
            };
            Some(Live::Avatar(who, args[0]["etag"].as_str().map(str::to_owned)))
        }
        "stream-notify-logged" if name == "user-status" => {
            let u = if args[0].is_array() { &args[0] } else { args };
            Some(Live::Status(u[0].as_str()?.to_owned(), Status::from_number(u[2].as_i64()?)))
        }
        _ => None,
    }
}
