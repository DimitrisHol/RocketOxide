//! The engine without a window, for tests: commands come in on stdin, events go out as JSON lines.
use rocketoxide_core::{avatars::Avatar, engine::{self, Command, Config, Event, Shown, Trial}, files::{Attachment, Progress as File, Sending, Source, Wanted, file_id}, model::Gif, store::Store};
use serde_json::{Value, json};
use std::io::BufRead;
use std::time::{Duration, Instant};

fn main() {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
    let config = Config { data: var("RO_DATA").into(), remember: false, read_only: std::env::var_os("RO_READ_ONLY").is_some(),
        trial: std::env::var("RO_TRIAL_SECONDS").ok().map(|s| Trial { server: "https://chat.example.com".into(), time: Duration::from_secs(s.parse().expect("a number")) }) };
    let database = config.database();
    let started = Instant::now();
    let say = move |mut v: Value| {
        v["at"] = json!(started.elapsed().as_millis() as u64);
        println!("{v}");
    };
    let (engine, mut events, vault) = engine::start(config).expect("engine starts");
    std::thread::spawn(move || {
        while let Some(e) = events.blocking_recv() {
            say(match e {
                Event::LoggedOut { reason, code_needed } => json!({"e": "logged-out", "reason": reason, "code": code_needed}),
                Event::LoggedIn { username, .. } => json!({"e": "logged-in", "username": username}),
                Event::Connecting => json!({"e": "connecting"}),
                Event::Online => json!({"e": "online"}),
                Event::Offline { retry_in } => json!({"e": "offline", "retry": retry_in.as_millis() as u64}),
                Event::Stopped(why) => json!({"e": "stopped", "why": why}),
                Event::Rooms => json!({"e": "rooms"}),
                Event::Messages(rid) => json!({"e": "messages", "rid": rid}),
                Event::Notification(n) => json!({"e": "notification", "rid": n.rid, "title": n.title, "text": n.text}),
                Event::Members { rid, result } => json!({ "e": "members", "rid": rid, "names": result.as_ref().ok().map(|all| all.people.iter().map(|(p, _)| p.username.clone()).collect::<Vec<_>>()), "error": result.err() }),
                Event::Role { rid, uid, role, on } => json!({"e": "role", "rid": rid, "uid": uid, "role": format!("{role:?}"), "on": on}),
                Event::RolesChanged(rid) => json!({"e": "roles-changed", "rid": rid}),
                Event::Preferences => json!({"e": "preferences"}),
                Event::Rights(_) => json!({"e": "rights"}),
                Event::People => json!({"e": "people"}),
                Event::Kept { rid, result } => json!({ "e": "kept", "rid": rid, "ids": result.as_ref().ok().map(|(all, _)| all.iter().map(|m| m.id.clone()).collect::<Vec<_>>()), "error": result.err() }),
                Event::Changed(m) => json!({"e": "changed", "rid": m.rid, "id": m.id, "pinned": m.extra.pinned, "starred": m.extra.starred}),
                Event::Deleted(id) => json!({"e": "deleted", "id": id}),
                Event::Unlisted(rid) => json!({"e": "unlisted", "rid": rid}),
                Event::Remembered(m) => json!({"e": "remembered", "id": m.id}),
                Event::Direct(rid) => json!({"e": "direct", "rid": rid}),
                Event::Typing { rid, thread, who, on } => json!({"e": "typing", "rid": rid, "thread": thread, "who": who, "on": on}),
                Event::Refused(why) => json!({"e": "refused", "why": why}),
                Event::Statuses(l) => json!({"e": "statuses", "n": l.len(), "first": format!("{:?}", l.first())}),
                Event::Loading { rid, wait } => json!({"e": "loading", "rid": rid, "wait": wait.as_millis() as u64}),
                Event::Loaded { rid, error } => json!({"e": "loaded", "rid": rid, "error": error}),
                Event::Progress { done, total } => json!({"e": "progress", "done": done, "total": total}),
                Event::Picture { id, error } => json!({"e": "picture", "id": id, "error": error}),
                Event::Avatar(who) => match who {
                    Avatar::Person(name) => json!({"e": "avatar", "person": name}),
                    Avatar::Room(rid) => json!({"e": "avatar", "room": rid}),
                },
                Event::Download { path, state } => match state {
                    File::Running { received, total } => json!({"e": "download", "path": path, "received": received, "total": total}),
                    File::Done(file) => json!({"e": "downloaded", "path": path, "file": file}),
                    File::Failed(why) => json!({"e": "download-failed", "path": path, "why": why}),
                },
                Event::Upload { key, rid, state } => match state {
                    Sending::Waiting => json!({"e": "upload-waiting", "key": key, "rid": rid}),
                    Sending::Running { sent, total } => json!({"e": "upload", "key": key, "rid": rid, "sent": sent, "total": total}),
                    Sending::Done => json!({"e": "uploaded", "key": key, "rid": rid}),
                    Sending::Failed(why) => json!({"e": "upload-failed", "key": key, "rid": rid, "why": why}),
                },
                Event::Giphy(has) => json!({"e": "giphy", "has": has}),
                Event::Gifs { words, result, .. } => json!({"e": "gifs", "words": words, "n": result.as_ref().ok().map(Vec::len), "error": result.err()}),
                Event::GifSent { words, result, .. } => json!({"e": "gif-sent", "words": words, "error": result.err()}),
            });
        }
    });
    let store = Store::open(&database, &vault).expect("database opens");
    let mut shown: Vec<Shown> = vec![];
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let rid = || store.rooms().unwrap().into_iter().find(|r| r.name == rest).map(|r| r.rid);
        match word {
            "login" => engine.send(Command::Login { server: var("RO_SERVER"), user: var("RO_USER"), password: if rest.is_empty() { var("RO_PASS") } else { rest.into() }, code: None }),
            // Several names stand for chats side by side.
            "open" => {
                shown = rest.split_whitespace().filter_map(|n| Some(Shown { rid: store.rooms().unwrap().into_iter().find(|r| r.name == n)?.rid, thread: None })).collect();
                engine.send(Command::Open(shown.clone()));
            }
            "older" => if let Some(rid) = rid() { engine.send(Command::Older(rid)) },
            "whole" | "enough" => if let Some(rid) = rid() { engine.send(Command::Whole { rid, on: word == "whole" }) },
            // Paths hold no spaces, as the server sends them.
            "pictures" => engine.send(Command::Pictures(rest.split_whitespace().map(|p| Wanted { id: file_id(p).unwrap_or_default(), path: p.into() }).collect())),
            // People by username, rooms by "#" and their name.
            "avatars" => engine.send(Command::Avatars(rest.split_whitespace().map(|w| match w.strip_prefix('#') {
                Some(name) => Avatar::Room(store.rooms().unwrap().into_iter().find(|r| r.name == name).unwrap().rid),
                None => Avatar::Person(w.into()),
            }).collect())),
            // download <folder>|<path>|<name>
            "download" => {
                let mut part = rest.splitn(3, '|');
                let mut next = || part.next().unwrap_or_default().to_owned();
                let (folder, path, name) = (next(), next(), next());
                engine.send(Command::Download { path, name, folder: folder.into() });
            }
            // upload <key>|<chat>|<thread>|<name>|<path>|<text>. "paste:" before the path sends its bytes, as from the clipboard.
            "upload" => {
                let mut part = rest.splitn(6, '|');
                let mut next = || part.next().unwrap_or_default().to_owned();
                let (key, chat, thread, name, path, text) = (next(), next(), next(), next(), next(), next());
                let rid = store.rooms().unwrap().into_iter().find(|r| r.name == chat).unwrap().rid;
                let source = match path.strip_prefix("paste:") {
                    Some(path) => Source::Bytes(std::fs::read(path).unwrap()),
                    None => Source::Path(path.into()),
                };
                engine.send(Command::Upload { key: key.parse().unwrap(), rid, thread: Some(thread).filter(|t| !t.is_empty()), text: text.replace("\\n", "\n"), file: Attachment { name, source } });
            }
            "cancel" => engine.send(Command::CancelUpload(rest.parse().unwrap())),
            "resume" => engine.send(Command::Resume),
            "logout" => engine.send(Command::Logout),
            "say" => {
                let (name, body) = rest.split_once(' ').unwrap();
                let rid = store.rooms().unwrap().into_iter().find(|r| r.name == name).unwrap().rid;
                engine.send(Command::Send { rid, body: body.replace("\\n", "\n"), thread: None, quote: None });
            }
            // <chat> <id> <text>, where the id is what is answered or quoted.
            "reply" | "quote" => {
                let mut part = rest.splitn(3, ' ');
                let mut next = || part.next().unwrap_or_default().to_owned();
                let (name, id, body) = (next(), Some(next()), next());
                let rid = store.rooms().unwrap().into_iter().find(|r| r.name == name).unwrap().rid;
                engine.send(if word == "reply" { Command::Send { rid, body, thread: id, quote: None } } else { Command::Send { rid, body, thread: None, quote: id } });
            }
            "edit" => {
                let (id, body) = rest.split_once(' ').unwrap();
                engine.send(Command::Edit { id: id.into(), body: body.into() });
            }
            "delete" => engine.send(Command::Delete(rest.into())),
            // react <id> <emoji> on|off
            "react" => {
                let part: Vec<&str> = rest.split(' ').collect();
                engine.send(Command::React { id: part[0].into(), emoji: part[1].into(), on: part[2] == "on" });
            }
            "giphy" => engine.send(Command::Giphy),
            // gifs <chat> <words>, and send-gif the same with a made-up choice.
            "gifs" | "send-gif" => {
                let (name, words) = rest.split_once(' ').unwrap();
                let (rid, words) = (store.rooms().unwrap().into_iter().find(|r| r.name == name).unwrap().rid, words.to_owned());
                let gif = Gif { id: "1".into(), url: "https://example.com/1.gif".into() };
                engine.send(if word == "gifs" { Command::FindGifs { rid, words } } else { Command::SendGif { rid, thread: None, words, gif } });
            }
            "find-people" => engine.send(Command::FindPeople(rest.into())),
            "people" => say(json!({"e": "known", "list": store.people(rest, 8).unwrap().iter().map(|p| &p.username).collect::<Vec<_>>()})),
            "members" => engine.send(Command::Members(rest.into())),
            "direct" => engine.send(Command::Direct(rest.into())),
            // In the first of them.
            "thread" => {
                shown[0].thread = Some(rest.into()).filter(|r: &String| !r.is_empty());
                engine.send(Command::Open(shown.clone()));
            }
            "message" => {
                let m = store.message(rest).unwrap();
                say(json!({"e": "message", "id": rest, "body": m.as_ref().map(|m| &m.body), "edited": m.as_ref().map(|m| m.edited), "thread": m.as_ref().map(|m| &m.thread), "extra": m.as_ref().map(|m| &m.extra),
                    "answers": store.thread(rest).unwrap().iter().map(|m| &m.id).collect::<Vec<_>>()}));
            }
            "retry" => engine.send(Command::Retry(rest.into())),
            "discard" => engine.send(Command::Discard(rest.into())),
            "read" => if let Some(rid) = rid() { engine.send(Command::Read(rid)) },
            "unread" => if let Some(rid) = rid() { engine.send(Command::Unread { rid, from: None }) },
            "hide" => if let Some(rid) = rid() { engine.send(Command::Hide(rid)) },
            "show" => if let Some(r) = store.hidden().unwrap().into_iter().find(|r| r.name == rest) { engine.send(Command::Show(r.rid)) },
            "hidden" => say(json!({"e": "hidden", "list": store.hidden().unwrap().iter().map(|r| &r.name).collect::<Vec<_>>()})),
            "unread-from" => {
                let (name, id) = rest.split_once(' ').unwrap();
                let rid = store.rooms().unwrap().into_iter().find(|r| r.name == name).unwrap().rid;
                engine.send(Command::Unread { rid, from: Some(id.into()) });
            }
            "outbox" => if let Some(rid) = rid() {
                say(json!({"e": "outbox", "list": store.outbox(&rid).unwrap().iter().map(|m| json!({"id": m.id, "body": m.body, "error": m.error})).collect::<Vec<_>>()}));
            },
            "marks" => if let Some(r) = rid().and_then(|rid| store.room(&rid).unwrap()) {
                say(json!({"e": "marks", "unread": r.unread, "mentions": r.mentions, "alert": r.alert}));
            },
            "state" => {
                let rooms = store.rooms().unwrap();
                say(json!({"e": "state", "rooms": rooms.len(), "unread": rooms.iter().map(|r| r.unread).sum::<i64>(),
                    "covered": rooms.iter().filter(|r| r.coverage.is_some()).count(), "messages": store.message_count().unwrap()}));
            }
            "last" => {
                let l = rid().map(|r| store.latest(&r, 1000).unwrap()).unwrap_or_default();
                say(json!({"e": "last", "n": l.len(), "sorted": l.is_sorted_by_key(|m| m.ts), "bodies": l.iter().rev().take(5).map(|m| &m.body).collect::<Vec<_>>(), "ids": l.iter().rev().take(5).map(|m| &m.id).collect::<Vec<_>>()}));
            }
            "search" => say(json!({"e": "found", "n": store.search(rest, 50).unwrap().len()})),
            _ => break,
        }
    }
}
