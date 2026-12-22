//! The one live connection. The server sends every new message, change and status over it.

use crate::api::{Session, check_server};
use crate::gate::{Gate, backoff};
use crate::model::{Message, RoomInfo, Status, Subscription};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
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
}

/// How long a chat must stay open before we ask for its deletions, so quick switching stays free.
const SETTLE: Duration = Duration::from_secs(2);
const QUIET: Duration = Duration::from_secs(40);

enum End {
    Lost,
    LoggedOut,
    Closed,
}

/// Runs until the session ends or the app closes `watch`, the channel that names the open chat.
pub async fn run(session: Session, gate: Arc<Gate>, mut watch: UnboundedReceiver<Option<String>>, out: UnboundedSender<Live>) {
    let mut open: Option<String> = None;
    let mut attempt = 0;
    loop {
        let started = Instant::now();
        match connection(&session, &gate, &mut watch, &mut open, &out).await {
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
                w = watch.recv() => match w { Some(rid) => open = rid, None => return },
            }
        }
    }
}

async fn connection(s: &Session, gate: &Gate, watch: &mut UnboundedReceiver<Option<String>>, open: &mut Option<String>, out: &UnboundedSender<Live>) -> End {
    let Ok(mut url) = check_server(&s.server) else { return End::LoggedOut };
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    if url.set_scheme(scheme).is_err() {
        return End::LoggedOut;
    }
    url.set_path("/websocket");
    let started = Instant::now();
    let Ok(Ok((socket, _))) = timeout(Duration::from_secs(15), tokio_tungstenite::connect_async(url.as_str())).await else { return End::Lost };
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

    let mut waiting_for = 4;
    let ready_by = started + Duration::from_secs(30);
    let (mut last_heard, mut pinged) = (Instant::now(), false);
    // The chat whose deletions we follow, and when to switch to another one.
    let mut following: Option<String> = None;
    let mut switch_at = Some(Instant::now());
    let mut serial = 0u32;
    loop {
        let ready = waiting_for == 0;
        let quiet_at = if ready { last_heard + if pinged { QUIET * 2 } else { QUIET } } else { ready_by };
        tokio::select! {
            w = watch.recv() => match w {
                None => return End::Closed,
                Some(rid) => {
                    *open = rid;
                    switch_at = Some(Instant::now() + SETTLE);
                }
            },
            _ = sleep_until(switch_at.unwrap_or(started)), if ready && switch_at.is_some() => {
                switch_at = None;
                if *open != following {
                    if following.is_some() {
                        send!(json!({"msg": "unsub", "id": format!("del{serial}")}));
                    }
                    following = open.clone();
                    if let Some(rid) = &following {
                        serial += 1;
                        send!(subscribe(&format!("del{serial}"), "stream-notify-room", format!("{rid}/deleteMessage")));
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
                        send!(subscribe("chats", "stream-notify-user", format!("{}/subscriptions-changed", s.uid)));
                        send!(subscribe("rooms", "stream-notify-user", format!("{}/rooms-changed", s.uid)));
                        send!(subscribe("status", "stream-notify-logged", "user-status".into()));
                    }
                    "ready" => {
                        let ours = v["subs"].as_array().into_iter().flatten().filter(|id| !id.as_str().unwrap_or("").starts_with("del")).count();
                        if waiting_for > 0 && ours > 0 {
                            waiting_for = usize::saturating_sub(waiting_for, ours);
                            if waiting_for == 0 {
                                gate.note("live", "ready", started.elapsed(), 0);
                                if out.send(Live::Ready).is_err() { return End::Closed; }
                            }
                        }
                    }
                    "nosub" if !v["error"].is_null() && !v["id"].as_str().unwrap_or("").starts_with("del") => {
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

fn event(v: &Value) -> Option<Live> {
    let args = &v["fields"]["args"];
    let name = v["fields"]["eventName"].as_str().unwrap_or("");
    match v["collection"].as_str()? {
        "stream-room-messages" => Message::parse(&args[0]).map(Live::Message),
        "stream-notify-room" if name.ends_with("/deleteMessage") => Some(Live::Deleted { id: args[0]["_id"].as_str()?.to_owned() }),
        "stream-notify-user" if name.ends_with("/subscriptions-changed") => {
            if args[0] == "removed" { Some(Live::ChatGone(args[1]["rid"].as_str()?.to_owned())) } else { Subscription::parse(&args[1]).map(Live::Chat) }
        }
        "stream-notify-user" if name.ends_with("/rooms-changed") && args[0] != "removed" => RoomInfo::parse(&args[1]).map(Live::Room),
        "stream-notify-logged" if name == "user-status" => {
            let u = if args[0].is_array() { &args[0] } else { args };
            Some(Live::Status(u[0].as_str()?.to_owned(), Status::from_number(u[2].as_i64()?)))
        }
        _ => None,
    }
}
