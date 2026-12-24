//! Runs in the background: keeps the database up to date and tells the window what changed.
//! The window never waits for it. It reads the same database directly.

use crate::avatars::{self, Avatar, Photos, Told};
use crate::api::{Api, Error, Lists, Miss, Session, allow_trial, file_url};
use crate::files::{self, Attachment, NotSent, Outbound, Progress, Sending, Stage, Wanted, picture_file};
use crate::gate::{Call, FILES_AT_ONCE, Gate, Who, Write};
use crate::live::{self, Ask, DROPPED, Live};
use crate::alerts::{Alerts, Preferences};
use crate::model::{Detail, Gif, Grants, Message, Notification, Person, Rights, Role, RoomInfo, RoomKind, Roster, Rules, Status};
use crate::store::{self, Marks, Outgoing, Room, Store};
use crate::vault::Vault;
use crate::web::{self, Web};
use futures_util::future::{AbortHandle, LocalBoxFuture, abortable};
use futures_util::stream::{FuturesUnordered, StreamExt};
use std::cell::Cell;
use rand::Rng;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;

pub struct Config {
    /// Folder for the database and the request log.
    pub data: PathBuf,
    /// Keep the login in Windows Credential Manager.
    pub remember: bool,
    /// Never send, and never mark anything on the server.
    pub read_only: bool,
    /// A first try on a real server.
    pub trial: Option<Trial>,
}

/// The app is read-only then, keeps no login, and leaves the server for good when the time is over.
pub struct Trial {
    /// The only address it may talk to, besides this PC.
    pub server: String,
    pub time: Duration,
}

/// What `Event::Stopped` says then. Trying again is not possible.
pub const TRIAL_OVER: &str = "The trial is over. The app has left the server and won't contact it again.";

impl Config {
    pub fn database(&self) -> PathBuf {
        self.data.join("chat.sqlite")
    }
}

/// A chat on screen, and the thread that is open in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub rid: String,
    pub thread: Option<String>,
}

pub enum Command {
    Login { server: String, user: String, password: String, code: Option<String> },
    /// The chats on screen. Their messages come first. It replaces the previous list.
    Open(Vec<Shown>),
    /// The user scrolled past the oldest stored message.
    Older(String),
    /// Downloads all of a chat's history in the background, bit by bit, or stops doing so. It goes on after a restart.
    Whole { rid: String, on: bool },
    /// A new message, or an answer in the thread of another one. `quote` is the id of a message in the same chat.
    Send { rid: String, body: String, thread: Option<String>, quote: Option<String> },
    /// Passes a message on to other chats, with an optional text of one's own: a message there that quotes it.
    Forward { rids: Vec<String>, id: String, body: String },
    /// Changes the text of one of the user's own messages.
    Edit { id: String, body: String },
    Delete(String),
    React { id: String, emoji: String, on: bool },
    /// Looks for people on the server, for names that are not known here. Answered with `Event::People`.
    FindPeople(String),
    /// Who is in a channel, a group or a team. Answered with `Event::Members`.
    Members(String),
    /// A chat's pinned messages, or in a direct chat the starred ones. Answered with `Event::Kept`.
    Kept(String),
    /// Pins a message or takes the pin away, or in a direct chat the user's star.
    Keep { message: Box<Message>, on: bool },
    /// Stores a message that came with `Event::Kept`, so that the chat can show it. Answered with `Event::Remembered`.
    Remember(Box<Message>),
    /// What the user may do in chats. Asked of the server once per login, and answered with `Event::Rights`.
    Rights,
    /// Changes the topic or the announcement of a chat. An empty text removes it.
    Describe { rid: String, what: Detail, text: String },
    /// Gives someone a role in a chat, or takes it away. Shown with `Event::Role`.
    Role { rid: String, uid: String, role: Role, on: bool },
    /// Opens the direct chat with someone, and starts it if there is none. Answered with `Event::Direct`.
    Direct(String),
    /// Send a failed message once more. It keeps its id, so the server can't store it twice.
    Retry(String),
    Discard(String),
    Draft { rid: String, body: String },
    Read(String),
    /// Takes a chat off the list. It comes back when somebody else writes in it, or with `Show`.
    Hide(String),
    Favourite { rid: String, on: bool },
    /// Changes what the server tells the user about one chat.
    Alerts { rid: String, alerts: Alerts },
    /// Asks what the user has set for all chats, which may have been changed elsewhere. Answered with `Event::Preferences`.
    Preferences,
    Prefer(Preferences),
    Show(String),
    /// Mark as unread: from this message on, or only the chat itself.
    Unread { rid: String, from: Option<String> },
    /// The pictures on screen right now, most important first. It replaces the previous list, and what was not
    /// asked for yet and is not on the new one is forgotten. Each one fetched or failed is answered with
    /// `Event::Picture`, and one that failed before at once. One that is stored already is not answered: the
    /// window finds the file itself.
    Pictures(Vec<Wanted>),
    /// Whose profile photos are on screen right now, most important first. It replaces the previous list. Each
    /// photo that comes, changes or goes is answered with `Event::Avatar`; stored ones are read by the window.
    Avatars(Vec<Avatar>),
    /// The user clicked a file. A click on one that is already waiting or running for that folder does nothing.
    Download { path: String, name: String, folder: PathBuf },
    /// Sends a file, with a text, to a chat or a thread in it. One goes at a time, in the order asked. `key` is the
    /// window's own number for it, and every upload ends with one `Done` or `Failed` in `Event::Upload`.
    Upload { key: u32, rid: String, thread: Option<String>, text: String, file: Attachment },
    /// Too late once the message has been asked for: it then ends as it would have.
    CancelUpload(u32),
    /// The user pressed "try again" after the app stopped itself.
    Resume,
    Logout,
    /// The user's own status.
    SetStatus(Status),
    /// Whether the server has a /giphy. Asked of it once per login, and answered with `Event::Giphy`.
    Giphy,
    /// The GIFs for these words, asked for with /giphy in this chat. Answered with `Event::Gifs`.
    FindGifs { rid: String, words: String },
    /// Sends one of them, to the chat or to a thread there. Answered with `Event::GifSent`.
    SendGif { rid: String, thread: Option<String>, words: String, gif: Gif },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    LoggedOut { reason: Option<String>, code_needed: bool },
    LoggedIn { username: String, uid: String, server: String },
    Connecting,
    Online,
    Offline { retry_in: Duration },
    Stopped(String),
    Rooms,
    Messages(String),
    Statuses(Vec<(String, Status)>),
    /// Someone else started writing in the open chat, or in the thread of a message there, or stopped.
    Typing { rid: String, thread: Option<String>, who: String, on: bool },
    Notification(Notification),
    /// Who is in this chat. Or why it is not known.
    Members { rid: String, result: Result<Roster, String> },
    /// Someone has this role in the chat now, or no longer. It is sent again the other way if the server says no.
    Role { rid: String, uid: String, role: Role, on: bool },
    /// Somebody's roles in this chat have changed, so what `Members` said is old.
    RolesChanged(String),
    Rights(Rights),
    /// What the user has set for all chats is stored, and may have changed.
    Preferences,
    /// The pinned or starred messages of this chat, newest first, and how many there are. Or why they are not known.
    Kept { rid: String, result: Result<(Vec<Message>, usize), String> },
    /// A message as it is now, for a list of pinned or starred ones.
    Changed(Box<Message>),
    Deleted(String),
    /// A message was pinned that is not stored here.
    Unlisted(String),
    Remembered(Box<Message>),
    /// The server's answer to `FindPeople` is stored.
    People,
    /// The id of the chat. It may take a moment longer until the chat is in the list.
    Direct(String),
    /// Something the user asked for did not work.
    Refused(String),
    /// A page is on its way. `wait` is how long the app holds back first, to go easy on the server.
    Loading { rid: String, wait: Duration },
    Loaded { rid: String, error: Option<String> },
    /// Chats whose recent history is stored, out of all chats with messages.
    Progress { done: usize, total: usize },
    /// Without an error the picture is stored and can be read now.
    Picture { id: String, error: Option<String> },
    /// The stored photo of this one is different now.
    Avatar(Avatar),
    Download { path: String, state: Progress },
    Upload { key: u32, rid: String, state: Sending },
    Giphy(bool),
    /// What was found for /giphy, or why nothing is shown.
    Gifs { rid: String, words: String, result: Result<Vec<Gif>, String> },
    /// The server sends the GIF, or why not.
    GifSent { rid: String, thread: Option<String>, words: String, result: Result<(), String> },
}

#[derive(Clone)]
pub struct Handle(UnboundedSender<Command>);

impl Handle {
    pub fn send(&self, c: Command) {
        let _ = self.0.send(c);
    }
}

pub fn start(config: Config) -> Result<(Handle, UnboundedReceiver<Event>, Vault), Box<dyn std::error::Error>> {
    if let Some(t) = &config.trial {
        allow_trial(&t.server)?;
    }
    std::fs::create_dir_all(&config.data)?;
    // Held until the program ends, so there is never a second live connection from this PC.
    let lock = std::fs::File::create(config.data.join("running.lock"))?;
    lock.try_lock().map_err(|_| "RocketOxide is already running.")?;
    let vault = Vault::open(&config.data)?;
    let problem = store::protect(&config.database(), &vault);
    let store = Store::open(&config.database(), &vault)?;
    // What an older version left readable. The first time there is no other way to see the pictures, so it waits.
    let (own, started) = (vault.clone(), SystemTime::now());
    let seal = move || {
        own.adopt(&files::pictures_folder(own.folder()), |_, name| Ok(name.to_owned()));
        avatars::adopt(&own);
    };
    if vault.is_new() {
        seal();
    } else {
        std::thread::spawn(seal);
    }
    // On a thread of its own, so a full folder doesn't slow the start down.
    let (pictures, faces) = (files::pictures_folder(&config.data), avatars::folder(&config.data));
    std::thread::spawn(move || {
        files::tidy(&pictures, files::FOLDER_LIMIT, started);
        files::tidy(&faces, avatars::FOLDER_LIMIT, started);
    });
    let (tx, commands) = unbounded_channel();
    let (events, rx) = unbounded_channel();
    if let Some(why) = problem {
        let _ = events.send(Event::Refused(why));
    }
    let own = vault.clone();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    std::thread::Builder::new().name("engine".into()).spawn(move || {
        let _lock = lock;
        let gate = Arc::new(Gate::new(Some(config.data.join("requests.log"))));
        let engine = Engine {
            store, api: Api::new(gate.clone()), gate, events, remember: config.remember && config.trial.is_none(), read_only: config.read_only || config.trial.is_some(), trial: config.trial.map(|t| t.time), ends: None, session: None, live: None, connected: false, synced: false,
            syncing: false, early: false, starting: false, ahead: HashSet::new(), open: vec![], current: HashSet::new(), checked: HashSet::new(),
            refused: HashSet::new(), mine: Status::default(), jobs: FuturesUnordered::new(), pages: Vec::new(), generation: 0, epoch: 0, progress: (0, 0),
            marks: VecDeque::new(), writing: HashMap::new(), written: 0,
            wanted: Vec::new(), pictures: Vec::new(), web: Web::new(), no_picture: HashMap::new(), not_now: HashMap::new(),
            rules: None, preferences_asked: false, commands_asked: false, whole_next: false, rights_asked: false, rights_ahead: false, people: HashSet::new(), threads: HashSet::new(),
            downloads: VecDeque::new(), downloading: None, uploads: VecDeque::new(), uploading: None,
            photos: Photos::new(own.clone()), photo: None, vault: own,
        };
        let local = tokio::task::LocalSet::new();
        if let Err(e) = local.block_on(&runtime, engine.run(commands)) {
            eprintln!("the database failed: {e}");
        }
    })?;
    Ok((Handle(tx), rx, vault))
}

enum Done {
    Login(Result<Session, Error>),
    Logout(Result<(), Error>),
    /// `epoch` is empty for the list asked for before the live connection was there.
    Lists { result: Result<Lists, Error>, whole: bool, epoch: Option<u32> },
    Presence(Result<Vec<(Person, Status, Option<String>)>, Error>),
    Page { rid: String, before: Option<i64>, epoch: u32, result: Result<Vec<Message>, Error> },
    Picture { id: String, epoch: u32, result: Result<Vec<u8>, Miss> },
    Photo { who: Avatar, result: Result<Option<Vec<u8>>, Miss> },
    Download { path: String, result: Result<PathBuf, String> },
    Upload(Result<Option<Message>, NotSent>),
    Rules(Result<Rules, Error>),
    Thread { id: String, rid: String, epoch: u32, result: Result<(Vec<Message>, bool), Error> },
    /// The status was set, or not.
    Status { before: Status, chosen: Status, result: Result<(), Error> },
    /// A message was changed, or not. `before` is how it was.
    Changed { before: Box<Message>, what: &'static str, result: Result<(), Error> },
    /// A hidden chat was asked for.
    Shown { rid: String, result: Result<(), Error> },
    Favourite { rid: String, on: bool, result: Result<(), Error> },
    Alerts { rid: String, before: Alerts, after: Alerts, result: Result<(), Error> },
    Preferences(Result<Preferences, Error>),
    Preferred { before: Preferences, after: Preferences, result: Result<(), Error> },
    Members { rid: String, result: Result<Roster, Error> },
    Rights { result: Result<(Rights, Grants), Error>, whole: bool },
    Described { rid: String, what: Detail, before: String, text: String, result: Result<(), Error> },
    Role { rid: String, uid: String, role: Role, on: bool, result: Result<(), Error> },
    Kept { rid: String, star: bool, result: Result<(Vec<Message>, usize), Error> },
    /// A pin or a star was changed, or not. `before` is how the message was.
    Keep { before: Box<Message>, stored: bool, star: bool, on: bool, result: Result<(), Error> },
    Giphy(Result<bool, Error>),
    Gifs { rid: String, words: String, result: Result<Vec<Gif>, Error> },
    GifSent { rid: String, thread: Option<String>, words: String, result: Result<(), Error> },
    Nothing,
}

struct PageJob {
    rid: String,
    before: Option<i64>,
    who: Who,
    sent: Rc<Cell<bool>>,
    abort: AbortHandle,
}

struct PictureJob {
    id: String,
    /// From another site.
    web: bool,
    sent: Rc<Cell<bool>>,
    abort: AbortHandle,
}

struct PhotoJob {
    who: Avatar,
    sent: Rc<Cell<bool>>,
    abort: AbortHandle,
}

struct Download {
    path: String,
    name: String,
    folder: PathBuf,
}

struct Upload {
    key: u32,
    out: Outbound,
}

struct UploadJob {
    key: u32,
    rid: String,
    stage: Rc<Cell<Stage>>,
    abort: AbortHandle,
}

/// A change we asked for. `before` puts the chat's marks back if the server refuses.
enum Change {
    Send { id: String },
    Edit { before: Box<Message> },
    People,
    Direct { with: String },
    Mark { rid: String, before: Marks, what: Write },
}

struct Mark {
    rid: String,
    before: Marks,
    what: Write,
    params: Value,
}

/// A message is forwarded to at most this many chats at once.
pub const FORWARD_MOST: usize = 10;

/// How long the server may take to answer a change.
const ANSWER: Duration = Duration::from_secs(15);

struct LiveLink {
    asks: UnboundedSender<Ask>,
    events: UnboundedReceiver<Live>,
}

struct Engine {
    store: Store,
    api: Api,
    gate: Arc<Gate>,
    events: UnboundedSender<Event>,
    remember: bool,
    read_only: bool,
    /// How long a trial may last, and when this one ends.
    trial: Option<Duration>,
    ends: Option<Instant>,
    session: Option<Session>,
    live: Option<LiveLink>,
    connected: bool,
    /// The chat list is up to date on this connection.
    synced: bool,
    syncing: bool,
    /// The first chat list of a login is on its way. It doesn't wait for the live connection.
    early: bool,
    /// Logged in, and the first live connection is still being made.
    starting: bool,
    /// Chats on screen that were asked for before the chat list was up to date.
    ahead: HashSet<String>,
    /// The chats on screen, and since when.
    open: Vec<(Shown, Instant)>,
    /// Chats with nothing missing up to now. The live connection keeps them that way until it drops.
    current: HashSet<String>,
    /// Chats whose newest page was compared with the server on this connection, for edits and deletions.
    checked: HashSet<String>,
    refused: HashSet<String>,
    /// The user's own status, as far as known.
    mine: Status,
    jobs: FuturesUnordered<LocalBoxFuture<'static, (u32, Done)>>,
    pages: Vec<PageJob>,
    /// Goes up at every login and logout, so late answers for another session are thrown away.
    generation: u32,
    /// Goes up whenever the live connection drops. A newest page from before that may have a gap after it.
    epoch: u32,
    progress: (usize, usize),
    /// Read and unread marks that wait for their turn.
    marks: VecDeque<Mark>,
    writing: HashMap<u32, (Change, Instant)>,
    written: u32,
    vault: Vault,
    /// The pictures on screen.
    wanted: Vec<Wanted>,
    pictures: Vec<PictureJob>,
    /// For the pictures of link previews, which come from other sites.
    web: Web,
    /// Pictures the server refused, or that can't be shown. Not asked for again in this login.
    no_picture: HashMap<String, String>,
    /// Pictures that failed for another reason. Not asked for again on this connection.
    not_now: HashMap<String, String>,
    /// The server's settings, once they are asked for in this login.
    rules: Option<Rules>,
    preferences_asked: bool,
    /// Whether it is the turn of a chat that the user wants to have whole.
    whole_next: bool,
    /// The server was asked about its commands in this login.
    commands_asked: bool,
    /// The user's rights were asked for in this login, and also without anything needing them yet.
    rights_asked: bool,
    rights_ahead: bool,
    /// What was typed when the server was asked for people in this login.
    people: HashSet<String>,
    /// Threads compared with the server on this connection, or being compared.
    threads: HashSet<String>,
    downloads: VecDeque<Download>,
    downloading: Option<(Download, AbortHandle)>,
    uploads: VecDeque<Upload>,
    uploading: Option<UploadJob>,
    photos: Photos,
    photo: Option<PhotoJob>,
}

const SERVICE: &str = "RocketOxide";

/// How long the stored chat list, and who may do what, are only brought up to date, before all of it is asked for again.
const LIST_KEPT: i64 = 20 * 3_600_000;

/// Why /giphy did not work, in words for the user.
fn no_gifs(e: &Error) -> String {
    match e {
        Error::Rejected(why) if why.contains("does not exist") => "This server has no /giphy.".to_owned(),
        Error::Rejected(why) => format!("The server said no: {why}"),
        _ => e.to_string(),
    }
}

/// Different for every build of the app.
fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let built = std::env::current_exe().and_then(|f| f.metadata()).and_then(|m| m.modified()).ok();
        built.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(String::new(), |t| t.as_millis().to_string())
    })
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

type Stored = rusqlite::Result<()>;

impl Engine {
    async fn run(mut self, mut commands: UnboundedReceiver<Command>) -> Stored {
        self.store.fail_outgoing("The app was closed before the server confirmed this.")?;
        self.restore()?;
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                c = commands.recv() => match c { Some(c) => self.command(c)?, None => return Ok(()) },
                e = async { match self.live.as_mut() { Some(l) => l.events.recv().await, None => std::future::pending().await } } => match e {
                    Some(e) => self.live_event(e)?,
                    None => self.live = None,
                },
                Some((generation, done)) = self.jobs.next(), if !self.jobs.is_empty() => if generation == self.generation { self.finished(done)? },
                _ = tick.tick() => {}
            }
            if self.ends.is_some_and(|t| t <= Instant::now()) {
                self.end_trial()?;
            }
            self.pump()?;
        }
    }

    /// The messages stay, to look at them. The server only hears that this login is over.
    fn end_trial(&mut self) -> Stored {
        self.ends = None;
        self.trial = None;
        self.gate.note("trial", "over", Duration::ZERO, 0);
        self.gate.close(TRIAL_OVER);
        self.disconnect();
        self.live = None;
        self.stop_files(TRIAL_OVER);
        self.tell(Event::Stopped(TRIAL_OVER.to_owned()));
        if let Some(s) = self.session.clone() {
            let api = self.api.clone();
            self.job(async move {
                let _ = tokio::time::timeout(Duration::from_secs(10), api.logout(&s)).await;
                Done::Nothing
            });
        }
        Ok(())
    }

    fn tell(&self, e: Event) {
        let _ = self.events.send(e);
    }

    fn job(&self, f: impl Future<Output = Done> + 'static) {
        let generation = self.generation;
        self.jobs.push(Box::pin(async move { (generation, f.await) }));
    }

    // ---- login

    fn restore(&mut self) -> Stored {
        let (server, uid, username) = (self.store.meta("server")?, self.store.meta("uid")?, self.store.meta("username")?);
        if let (true, Some(server), Some(uid), Some(username)) = (self.remember, server, uid, username) {
            if let Ok(token) = credential(&server, &uid).and_then(|c| c.get_password()) {
                self.begin(Session { server, uid, username, token });
                return Ok(());
            }
        }
        self.tell(Event::LoggedOut { reason: None, code_needed: false });
        Ok(())
    }

    fn begin(&mut self, s: Session) {
        self.ends = self.ends.or(self.trial.map(|t| Instant::now() + t)); // a second login gets no second trial
        let (asks, asked) = unbounded_channel();
        let (out, events) = unbounded_channel();
        tokio::task::spawn_local(live::run(s.clone(), self.gate.clone(), asked, out));
        self.live = Some(LiveLink { asks, events });
        self.tell(Event::LoggedIn { username: s.username.clone(), uid: s.uid.clone(), server: s.server.clone() });
        self.tell(Event::Rooms);
        self.tell(Event::Connecting);
        (self.early, self.starting) = (true, true);
        self.ask_lists(&s, None);
        self.session = Some(s);
    }

    /// Asks for the chat list: only what changed, if the stored one is good enough for that.
    fn ask_lists(&self, s: &Session, epoch: Option<u32>) {
        let (api, s, since) = (self.api.clone(), s.clone(), self.list_end().unwrap_or(None));
        self.job(async move { Done::Lists { result: api.lists(&s, since).await, whole: since.is_none(), epoch } });
    }

    /// Where the stored chat list ends. Nothing if all of it has to be asked for: now and then, and whenever another
    /// version of the app stored it, which may have understood less of a chat.
    fn list_end(&self) -> rusqlite::Result<Option<i64>> {
        let number = |k: &str| Ok::<_, rusqlite::Error>(self.store.meta(k)?.and_then(|v| v.parse::<i64>().ok()));
        let recent = number("list_whole")?.is_some_and(|t| (0..LIST_KEPT).contains(&(now_ms() - t)));
        let same = self.store.meta("list_version")?.is_some_and(|v| !v.is_empty() && v == version());
        if recent && same { number("list_end") } else { Ok(None) }
    }

    fn set_list_end(&mut self, end: i64, whole: bool) -> Stored {
        if whole {
            self.store.set_meta("list_whole", &now_ms().to_string())?;
            self.store.set_meta("list_version", version())?;
        }
        self.store.set_meta("list_end", &end.to_string())
    }

    /// Which roles may do what, as stored. Nothing if all of it has to be asked for, as for the chat list.
    fn grants(&self) -> rusqlite::Result<Grants> {
        let recent = self.store.meta("grants_whole")?.and_then(|t| t.parse::<i64>().ok()).is_some_and(|t| (0..LIST_KEPT).contains(&(now_ms() - t)));
        let same = self.store.meta("grants_version")?.is_some_and(|v| !v.is_empty() && v == version());
        let stored = self.store.meta("grants")?.and_then(|s| serde_json::from_str(&s).ok());
        Ok(stored.filter(|_| recent && same).unwrap_or_default())
    }

    fn set_grants(&mut self, grants: &Grants, whole: bool) -> Stored {
        if whole {
            self.store.set_meta("grants_whole", &now_ms().to_string())?;
            self.store.set_meta("grants_version", version())?;
        }
        self.store.set_meta("grants", &serde_json::to_string(grants).unwrap_or_default())
    }

    /// Ends the session on this PC. The stored messages go only when the user asked to log out.
    fn end(&mut self, reason: Option<String>, forget: bool) -> Stored {
        self.generation += 1;
        self.disconnect();
        self.stop_files("You were logged out, so this was not downloaded.");
        self.stop_uploads("You were logged out.");
        self.wanted.clear();
        self.photos.want(vec![]);
        if let Some(p) = self.photo.take() {
            p.abort.abort();
        }
        self.no_picture.clear();
        self.rules = None;
        self.preferences_asked = false;
        self.commands_asked = false;
        (self.rights_asked, self.rights_ahead) = (false, false);
        self.people.clear();
        self.give_up("You were logged out before the server confirmed this.")?;
        self.live = None;
        self.pages.clear();
        self.early = false;
        self.open.clear();
        self.refused.clear();
        self.mine = Status::default();
        if let Some(s) = self.session.take() {
            if let Ok(c) = credential(&s.server, &s.uid) {
                let _ = c.delete_credential();
            }
        }
        if forget {
            self.store.clear()?;
            files::clear_pictures(self.vault.folder());
            self.photos.forget();
            self.tell(Event::Rooms);
        }
        self.tell(Event::LoggedOut { reason, code_needed: false });
        Ok(())
    }

    fn disconnect(&mut self) {
        (self.connected, self.synced, self.syncing, self.starting) = (false, false, false, false);
        self.ahead.clear();
        self.current.clear();
        self.checked.clear();
        self.epoch += 1;
        self.cancel(|_| true);
        self.not_now.clear();
        self.threads.clear();
        self.cancel_pictures();
        self.photos.disconnect();
        self.cancel_photo(|_| true);
    }

    /// Takes back the question about a photo, if it has not been sent yet.
    fn cancel_photo(&mut self, unwanted: impl Fn(&Avatar) -> bool) {
        if let Some(p) = self.photo.take_if(|p| !p.sent.get() && unwanted(&p.who)) {
            p.abort.abort();
        }
    }

    /// Takes back pictures that have not been asked for yet.
    fn cancel_pictures(&mut self) {
        self.pictures.retain(|p| {
            if !p.sent.get() {
                p.abort.abort();
            }
            p.sent.get()
        });
    }

    /// Ends everything about files, what is on its way included.
    fn stop_files(&mut self, why: &str) {
        for p in self.pictures.drain(..) {
            p.abort.abort();
        }
        if let Some((d, abort)) = self.downloading.take() {
            abort.abort();
            self.failed(d.path, why);
        }
        self.fail_waiting(why);
    }

    fn fail_waiting(&mut self, why: &str) {
        for d in std::mem::take(&mut self.downloads) {
            self.failed(d.path, why);
        }
    }

    fn failed(&self, path: String, why: &str) {
        self.tell(Event::Download { path, state: Progress::Failed(why.to_owned()) });
    }

    fn upload(&self, key: u32, rid: String, state: Sending) {
        self.tell(Event::Upload { key, rid, state });
    }

    /// Gives up the running upload, and says why. What the server may have by now is said too.
    fn abort_upload(&mut self, why: &str) {
        let Some(job) = self.uploading.take() else { return };
        job.abort.abort();
        let sent = if job.stage.get() == Stage::Confirming { "may or may not have been sent" } else { "was not sent" };
        self.upload(job.key, job.rid, Sending::Failed(format!("{why} The file {sent}.")));
    }

    /// Fails the uploads that have not started.
    fn fail_waiting_uploads(&mut self, why: &str) {
        if self.uploading.as_ref().is_some_and(|job| job.stage.get() == Stage::Waiting) {
            self.abort_upload(why);
        }
        for u in std::mem::take(&mut self.uploads) {
            self.upload(u.key, u.out.rid, Sending::Failed(format!("{why} The file was not sent.")));
        }
    }

    fn stop_uploads(&mut self, why: &str) {
        self.abort_upload(why);
        self.fail_waiting_uploads(why);
    }

    /// Takes back requests that have not been sent yet, and forgets them so they can be asked again.
    fn cancel(&mut self, unwanted: impl Fn(&PageJob) -> bool) {
        self.pages.retain(|p| {
            let drop = !p.sent.get() && unwanted(p);
            if drop {
                p.abort.abort();
            }
            !drop
        });
    }

    fn command(&mut self, c: Command) -> Stored {
        match c {
            Command::Login { server, user, password, code } => {
                if self.session.is_some() {
                    return Ok(());
                }
                self.gate.resume();
                self.generation += 1;
                self.tell(Event::Connecting);
                let api = self.api.clone();
                self.job(async move { Done::Login(api.login(&server, &user, &password, code.as_deref()).await) });
            }
            Command::Open(shown) => {
                // A request nobody waits for any more is not sent.
                self.cancel(|p| p.who == Who::User && !shown.iter().any(|s| s.rid == p.rid));
                let before = std::mem::take(&mut self.open);
                self.open = shown.into_iter().map(|s| {
                    let since = before.iter().find(|(b, _)| b.rid == s.rid).map(|(_, since)| *since);
                    if since.is_none() {
                        self.refused.remove(&s.rid);
                    }
                    (s, since.unwrap_or_else(Instant::now))
                }).collect();
                let rids = |l: &[(Shown, Instant)]| l.iter().map(|(s, _)| s.rid.clone()).collect::<Vec<_>>();
                if rids(&before) != rids(&self.open) {
                    self.follow();
                }
            }
            Command::Draft { rid, body } => self.store.set_draft(&rid, &body)?,
            Command::Discard(id) => if let Some(m) = self.store.outgoing(&id)? {
                self.store.discard_outgoing(&id)?;
                self.tell(Event::Messages(m.rid));
            },
            Command::Send { .. } | Command::Forward { .. } | Command::Edit { .. } | Command::Delete(_) | Command::React { .. } | Command::Direct(_) | Command::Retry(_) | Command::Read(_) | Command::Hide(_) | Command::Favourite { .. } | Command::Alerts { .. } | Command::Prefer(_) | Command::Keep { .. } | Command::Show(_) | Command::Unread { .. } | Command::SetStatus(_) | Command::Describe { .. } | Command::Role { .. } | Command::Giphy | Command::FindGifs { .. } | Command::SendGif { .. } if self.read_only || self.session.is_none() => {}
            Command::Send { rid, body, thread, quote } => {
                let body = body.trim_end();
                if !body.trim().is_empty() {
                    self.store.queue(&Outgoing { id: new_id(), rid: rid.clone(), body: body.to_owned(), made: now_ms(), error: self.cannot_send(), thread, quote })?;
                    self.tell(Event::Messages(rid));
                }
            }
            Command::Forward { rids, id, body } => {
                // Said at once, rather than left as a failed message in each of the chats.
                if let Some(why) = self.cannot_send() {
                    return self.unchanged(&format!("Not forwarded. {why}"));
                }
                if !self.store.message(&id)?.is_some_and(|m| m.can_forward()) {
                    return self.unchanged("Not forwarded. That message is no longer here.");
                }
                for rid in rids.into_iter().take(FORWARD_MOST) {
                    if self.store.room(&rid)?.is_some() {
                        self.store.queue(&Outgoing { id: new_id(), rid: rid.clone(), body: body.trim_end().to_owned(), made: now_ms(), error: None, thread: None, quote: Some(id.clone()) })?;
                        self.tell(Event::Messages(rid));
                    }
                }
            }
            Command::FindPeople(_) if self.trial.is_some() => {}
            Command::FindPeople(typed) => if self.cannot_change().is_none() && !self.people.contains(&typed) && self.gate.may_write(Write::People) {
                self.ask(Change::People, Write::People, json!([typed, [], {"users": true, "rooms": false}]));
                self.people.insert(typed);
            },
            Command::Members(rid) => if let (Some(room), Some(s)) = (self.store.room(&rid)?.filter(|r| r.kind != RoomKind::Direct), self.session.clone()) {
                let api = self.api.clone();
                self.job(async move { let result = api.members(&s, &rid, room.kind == RoomKind::Group).await; Done::Members { rid, result } });
            }
            Command::Kept(rid) => if let (Some(room), Some(s)) = (self.store.room(&rid)?, self.session.clone()) {
                let (api, star) = (self.api.clone(), room.kind == RoomKind::Direct);
                self.job(async move { let result = api.kept(&s, &rid, star).await; Done::Kept { rid, star, result } });
            }
            Command::Keep { message, on } => if let (Some(room), Some(s)) = (self.store.room(&message.rid)?, self.session.clone()) {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                // An old message in the list may not be stored here, and stays that way.
                let (before, stored) = self.store.message(&message.id)?.map_or((*message, false), |m| (m, true));
                let star = room.kind == RoomKind::Direct;
                let mut after = before.clone();
                after.keep(star, &s.uid, on);
                if stored {
                    self.store.overwrite(&after)?;
                    self.tell(Event::Messages(after.rid.clone()));
                }
                let id = after.id.clone();
                self.tell(Event::Changed(Box::new(after)));
                let api = self.api.clone();
                self.job(async move {
                    let result = api.keep(&s, &id, star, on).await;
                    Done::Keep { before: Box::new(before), stored, star, on, result }
                });
            },
            Command::Remember(message) => if self.store.room(&message.rid)?.is_some() {
                // Alone, like the first message of a thread: nothing is known about what is around it.
                self.store.save_live(&message, false)?;
                self.tell(Event::Remembered(message));
            },
            Command::Rights => if let Some(s) = self.session.clone() {
                self.ask_rights(&s);
            }
            Command::Describe { rid, what, text } => if let (Some(room), Some(s)) = (self.store.room(&rid)?.filter(|r| r.kind != RoomKind::Direct), self.session.clone()) {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                let before = room.detail(what).to_owned();
                self.store.describe(&rid, what, &text)?;
                self.tell(Event::Rooms);
                let api = self.api.clone();
                self.job(async move {
                    let result = api.describe(&s, &rid, room.kind == RoomKind::Group, what, &text).await;
                    Done::Described { rid, what, before, text, result }
                });
            },
            Command::Role { rid, uid, role, on } => if let (Some(room), Some(s)) = (self.store.room(&rid)?.filter(|r| r.kind != RoomKind::Direct), self.session.clone()) {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                self.tell(Event::Role { rid: rid.clone(), uid: uid.clone(), role, on });
                let api = self.api.clone();
                self.job(async move {
                    let result = api.set_role(&s, &rid, room.kind == RoomKind::Group, &uid, role, on).await;
                    Done::Role { rid, uid, role, on, result }
                });
            },
            Command::Direct(username) => {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                if !self.gate.may_write(Write::Direct) {
                    return self.unchanged("That was too fast. Try again in a few seconds.");
                }
                let params = json!([username]);
                self.ask(Change::Direct { with: username }, Write::Direct, params);
            }
            Command::Edit { id, body } => {
                let body = body.trim();
                let Some(before) = self.store.message(&id)?.filter(|m| m.body != body && !body.is_empty()) else { return Ok(()) };
                if !self.gate.may_write(Write::Edit) {
                    return self.unchanged("That was too fast. Try again in a few seconds.");
                }
                if self.change(&before, |m| { m.body = body.to_owned(); m.edited = true; })? {
                    // The server builds quotes again from their links, so those have to stay.
                    let quoted: Vec<_> = before.extra.cards.iter().filter_map(|c| Some((c.quoted.clone()?, Some(c.from.clone()).filter(|f| !f.is_empty())))).collect();
                    let msg = self.with_quotes(&before.rid, &quoted, body)?;
                    self.ask(Change::Edit { before: Box::new(before.clone()) }, Write::Edit, json!([{"_id": id, "rid": before.rid, "msg": msg}]));
                }
            }
            Command::Delete(id) => if let (Some(before), Some(s)) = (self.store.message(&id)?, self.session.clone()) {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                self.store.delete_message(&id)?;
                self.tell(Event::Messages(before.rid.clone()));
                self.tell(Event::Deleted(id.clone()));
                let api = self.api.clone();
                self.job(async move {
                    let result = api.delete(&s, &before.rid, &id).await;
                    Done::Changed { before: Box::new(before), what: "Not deleted.", result }
                });
            },
            Command::React { id, emoji, on } => if let (Some(before), Some(s)) = (self.store.message(&id)?, self.session.clone()) {
                if self.change(&before, |m| m.react(&emoji, &s.username, on))? {
                    let api = self.api.clone();
                    self.job(async move {
                        let result = api.react(&s, &id, &emoji, on).await;
                        Done::Changed { before: Box::new(before), what: "Your reaction was not saved.", result }
                    });
                }
            },
            Command::SetStatus(chosen) => if let Some(s) = self.session.clone() {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                let before = self.mine;
                if chosen != before {
                    self.statuses(vec![(s.uid.clone(), chosen)]);
                    let api = self.api.clone();
                    self.job(async move {
                        let result = api.set_status(&s, chosen).await;
                        Done::Status { before, chosen, result }
                    });
                }
            },
            Command::Retry(id) => if let Some(m) = self.store.outgoing(&id)?.filter(|m| m.error.is_some()) {
                self.store.set_outgoing(&id, self.cannot_send().as_deref())?;
                self.tell(Event::Messages(m.rid));
            },
            Command::Read(rid) => self.mark(rid, Write::Read, |_| (0, 0, false), |rid| json!([rid, true]))?, // true: with the answers in its threads, which the chat shows too
            Command::Hide(rid) => {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                self.store.show(&rid, false)?;
                self.mark(rid, Write::Hide, |(unread, mentions, _)| (unread, mentions, false), |rid| json!([rid]))?;
            }
            Command::Show(rid) => if let Some(s) = self.session.clone() {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                // Hiding it may still wait for its turn, and would then come after this.
                self.marks.retain(|m| m.rid != rid || m.what != Write::Hide);
                self.store.show(&rid, true)?;
                self.tell(Event::Rooms);
                let api = self.api.clone();
                self.job(async move {
                    let result = api.show(&s, &rid).await;
                    Done::Shown { rid, result }
                });
            },
            Command::Favourite { rid, on } => if let Some(s) = self.session.clone() {
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                self.store.favourite(&rid, on)?;
                self.tell(Event::Rooms);
                let api = self.api.clone();
                self.job(async move {
                    let result = api.favourite(&s, &rid, on).await;
                    Done::Favourite { rid, on, result }
                });
            },
            Command::Alerts { rid, alerts: after } => if let (Some(room), Some(s)) = (self.store.room(&rid)?, self.session.clone()) {
                let (before, changes) = (room.alerts.clone(), room.alerts.changes(&after));
                if changes.is_empty() {
                    return Ok(());
                }
                if let Some(why) = self.cannot_change() {
                    return self.unchanged(&why);
                }
                self.store.set_alerts(&rid, &after)?;
                self.tell(Event::Rooms);
                let api = self.api.clone();
                self.job(async move {
                    let result = api.set_alerts(&s, &rid, changes).await;
                    Done::Alerts { rid, before, after, result }
                });
            },
            Command::Preferences => if let Some(s) = self.session.clone() {
                let api = self.api.clone();
                self.job(async move { Done::Preferences(api.preferences(&s, Who::User).await) });
            },
            Command::Prefer(after) => if let Some(s) = self.session.clone() {
                let before = self.store.preferences()?;
                let changes = before.changes(&after);
                if changes.is_empty() {
                    return Ok(());
                }
                if let Some(why) = self.cannot_change() {
                    self.tell(Event::Preferences);
                    return self.unchanged(&why);
                }
                self.store.set_preferences(&after)?;
                self.tell(Event::Preferences);
                let api = self.api.clone();
                self.job(async move {
                    let result = api.set_preferences(&s, changes).await;
                    Done::Preferred { before, after, result }
                });
            },
            Command::Unread { rid, from } => self.mark(rid, Write::Unread, |(unread, mentions, _)| (unread, mentions, true), |rid| match from {
                Some(id) => json!([{"_id": id}]),
                None => json!([null, rid]),
            })?,
            Command::Older(rid) => {
                if let Some(c) = self.store.room(&rid)?.and_then(|r| r.coverage) {
                    if self.synced && c.has_older {
                        self.fetch(&rid, Some(c.from), Who::User)?;
                    }
                }
            }
            Command::Whole { rid, on } => {
                self.store.set_whole(&rid, on)?;
                if !on {
                    self.cancel(|p| p.who == Who::Background && p.rid == rid && p.before.is_some());
                }
                self.tell(Event::Rooms);
            }
            Command::Pictures(list) => {
                // Asked for again below in the new order.
                self.cancel_pictures();
                // A file of the server, or a picture that a link preview shows.
                self.wanted = list.into_iter().filter(|w| files::file_id(&w.path).or_else(|| web::id(&self.vault, &w.path)).as_ref() == Some(&w.id)).collect();
                for w in &self.wanted {
                    if let Some(why) = self.no_picture.get(&w.id).or(self.not_now.get(&w.id)) {
                        self.tell(Event::Picture { id: w.id.clone(), error: Some(why.clone()) });
                    }
                }
            }
            Command::Avatars(list) => {
                self.photos.want(list);
                let photos = &self.photos;
                if let Some(p) = self.photo.take_if(|p| !p.sent.get() && !photos.wants(&p.who)) {
                    p.abort.abort();
                }
            }
            Command::Download { path, name, folder } => {
                let same = |d: &Download| d.path == path && d.folder == folder;
                if self.downloads.iter().any(same) || self.downloading.as_ref().is_some_and(|(d, _)| same(d)) {
                    return Ok(());
                }
                let refusal = match &self.session {
                    Some(s) if self.connected => self.gate.stopped().or_else(|| file_url(&s.server, &path).is_none().then(|| "That is not a file on this server.".into())),
                    _ => Some("You are offline, so this was not downloaded.".into()),
                };
                match refusal {
                    Some(why) => self.failed(path, &why),
                    None => {
                        self.tell(Event::Download { path: path.clone(), state: Progress::Running { received: 0, total: None } });
                        self.downloads.push_back(Download { path, name, folder });
                    }
                }
            }
            Command::Upload { key, rid, thread, text, file } => {
                let refusal = if self.read_only {
                    Some("The app is read-only, so nothing is sent.".to_owned())
                } else if self.session.is_none() {
                    Some("You are logged out, so this was not sent.".to_owned())
                } else if self.rules.as_ref().and_then(|r| r.letters).is_some_and(|most| text.chars().count() as i64 > most) {
                    Some("The text is longer than the server allows. Nothing was sent.".to_owned()) // before the file has gone up for nothing
                } else {
                    self.cannot_send()
                };
                match refusal {
                    Some(why) => self.upload(key, rid, Sending::Failed(why)),
                    None => {
                        self.upload(key, rid.clone(), Sending::Waiting);
                        self.uploads.push_back(Upload { key, out: Outbound { rid, thread, text: text.trim_end().to_owned(), file } });
                    }
                }
            }
            Command::CancelUpload(key) => {
                const CANCELLED: &str = "Cancelled.";
                if let Some(at) = self.uploads.iter().position(|u| u.key == key) {
                    let u = self.uploads.remove(at).expect("just found");
                    self.upload(key, u.out.rid, Sending::Failed(CANCELLED.into()));
                } else if self.uploading.as_ref().is_some_and(|job| job.key == key && job.stage.get() != Stage::Confirming) {
                    let job = self.uploading.take().expect("just found");
                    job.abort.abort();
                    self.upload(key, job.rid, Sending::Failed(CANCELLED.into()));
                }
            }
            Command::Giphy => if let Some(s) = self.session.clone().filter(|_| !self.commands_asked && self.cannot_change().is_none()) {
                self.commands_asked = true;
                let api = self.api.clone();
                self.job(async move { Done::Giphy(api.has_giphy(&s).await) });
            }
            Command::FindGifs { rid, words } => if let Some(s) = self.session.clone() {
                if let Some(why) = self.cannot_change().or_else(|| self.too_soon(Call::GifSearch)) {
                    self.tell(Event::Gifs { rid, words, result: Err(why) });
                    return Ok(());
                }
                let api = self.api.clone();
                self.job(async move { let result = api.gifs(&s, &rid, &words).await; Done::Gifs { rid, words, result } });
            }
            Command::SendGif { rid, thread, words, gif } => if let Some(s) = self.session.clone() {
                if let Some(why) = self.cannot_change().or_else(|| self.too_soon(Call::GifSend)) {
                    self.tell(Event::GifSent { rid, thread, words, result: Err(why) });
                    return Ok(());
                }
                let api = self.api.clone();
                self.job(async move {
                    let result = api.send_gif(&s, &rid, thread.as_deref(), &words, &gif).await;
                    Done::GifSent { rid, thread, words, result }
                });
            }
            Command::Resume => {
                self.gate.resume();
                self.not_now.clear();
                if let Some(why) = self.gate.stopped() {
                    return Ok(self.tell(Event::Stopped(why))); // for good
                }
                self.tell(if self.synced { Event::Online } else { Event::Connecting });
            }
            Command::Logout => {
                if let Some(s) = self.session.clone() {
                    self.end(None, true)?;
                    let api = self.api.clone();
                    self.job(async move {
                        // The window can be closed any moment now, so don't sit out a long pause.
                        Done::Logout(tokio::time::timeout(Duration::from_secs(10), api.logout(&s)).await.unwrap_or(Err(Error::Unreachable)))
                    });
                }
            }
        }
        Ok(())
    }

    // ---- answers

    /// Why a message can't leave right now, if it can't.
    fn cannot_send(&self) -> Option<String> {
        self.gate.stopped().or((!self.connected).then(|| "You were offline, so this was not sent.".to_owned()))
    }

    fn cannot_change(&self) -> Option<String> {
        self.gate.stopped().or((!self.connected).then(|| "You are offline.".to_owned()))
    }

    /// Rather than leave the user waiting up to a minute for their turn.
    fn too_soon(&self, call: Call) -> Option<String> {
        let wait = self.gate.delay(call, Who::User);
        (!wait.is_zero()).then(|| format!("The server allows only a few of these a minute. Try again in {} s.", wait.as_secs() + 1))
    }

    fn unchanged(&self, why: &str) -> Stored {
        self.tell(Event::Refused(why.to_owned()));
        Ok(())
    }

    /// Changes a message here at once. False when the server could not be told now, so nothing was changed.
    fn change(&mut self, before: &Message, how: impl FnOnce(&mut Message)) -> rusqlite::Result<bool> {
        if let Some(why) = self.cannot_change() {
            self.unchanged(&why)?;
            return Ok(false);
        }
        let mut m = before.clone();
        how(&mut m);
        self.store.overwrite(&m)?;
        self.tell(Event::Messages(m.rid));
        Ok(true)
    }

    /// Puts a message back as it was, unless the server has sent a newer version meanwhile.
    fn change_back(&mut self, before: &Message, why: &str) -> Stored {
        let newer = self.store.message(&before.id)?.is_some_and(|m| m.updated_at > before.updated_at);
        if !newer && self.store.room(&before.rid)?.is_some() {
            self.store.overwrite(before)?;
            self.tell(Event::Messages(before.rid.clone()));
        }
        self.unchanged(why)
    }

    /// The text as the server wants it: first a link to every quoted message, each with where it is, if that is known.
    fn with_quotes(&self, rid: &str, quoted: &[(String, Option<String>)], body: &str) -> rusqlite::Result<String> {
        let mut text = String::new();
        if let Some(s) = self.session.as_ref().filter(|_| !quoted.is_empty()) {
            let site = self.rules.as_ref().map(|r| r.site.as_str()).filter(|u| !u.is_empty()).unwrap_or(&s.server);
            for (id, from) in quoted {
                let place = match from {
                    Some(place) => Some(place.clone()),
                    None => {
                        let chat = self.store.message(id)?.map_or_else(|| rid.to_owned(), |m| m.rid);
                        self.store.room(&chat)?.map(|r| r.path())
                    }
                };
                if let Some(place) = place {
                    text.push_str(&format!("[ ]({site}/{place}?msg={id})\n"));
                }
            }
        }
        Ok(text + body)
    }

    /// A forwarded message that failed is in another chat than the one in view, so it has to be said.
    fn forward_failed(&mut self, m: &Outgoing, why: &str) -> Stored {
        let Some(quoted) = &m.quote else { return Ok(()) };
        if self.store.message(quoted)?.is_some_and(|q| q.rid != m.rid) {
            if let Some(room) = self.store.room(&m.rid)? {
                self.tell(Event::Refused(format!("Not forwarded to {}. {why}", room.display)));
            }
        }
        Ok(())
    }

    /// Marks a chat here at once, and then on the server.
    fn mark(&mut self, rid: String, what: Write, change: impl FnOnce(Marks) -> Marks, params: impl FnOnce(&str) -> Value) -> Stored {
        let Some(before) = self.store.room(&rid)?.map(|r| (r.unread, r.mentions, r.alert)) else { return Ok(()) };
        if self.cannot_send().is_some() || self.marks.iter().any(|m| m.rid == rid && m.what == what) {
            return Ok(());
        }
        self.store.mark(&rid, change(before))?;
        self.tell(Event::Rooms);
        let params = params(&rid);
        self.marks.push_back(Mark { rid, before, what, params });
        Ok(())
    }

    fn ask(&mut self, change: Change, what: Write, params: Value) {
        self.written += 1;
        if let Some(l) = &self.live {
            let _ = l.asks.send(Ask::Write { key: self.written, what, params });
        }
        self.writing.insert(self.written, (change, Instant::now()));
    }

    /// The server's answer to a change, or why there is none.
    fn answered(&mut self, change: Change, result: Result<Value, String>) -> Stored {
        match change {
            Change::Send { id } => {
                // It may have come back as a live message already.
                let Some(m) = self.store.outgoing(&id)? else { return Ok(()) };
                // For some refusals the server reports no error and returns nothing.
                match result.map(|v| Message::parse(&v).filter(|sent| sent.id == id)) {
                    Ok(Some(sent)) => {
                        self.store.save_live(&sent, self.current.contains(&sent.rid))?;
                        self.tell(Event::Rooms);
                    }
                    Ok(None) => {
                        let why = if m.body.len() > 5000 { "The server did not accept this message. It may be too long." } else { "The server did not accept this message." };
                        self.store.set_outgoing(&id, Some(why))?;
                        self.forward_failed(&m, why)?;
                    }
                    Err(why) => {
                        self.store.set_outgoing(&id, Some(&why))?;
                        self.forward_failed(&m, &why)?;
                    }
                }
                self.tell(Event::Messages(m.rid));
            }
            // Without an answer the people we know have to do.
            Change::People => if let Ok(v) = result {
                let found: Vec<Person> = v["users"].as_array().into_iter().flatten().filter_map(Person::parse).collect();
                self.store.save_people(&found)?;
                self.tell(Event::People);
            },
            // For a name it doesn't know, the server opens a chat of the user with themself.
            Change::Direct { with } => match result.map(|v| v["rid"].as_str().filter(|_| v["usernames"].as_array().is_some_and(|all| all.iter().any(|u| *u == *with))).map(str::to_owned)) {
                Ok(Some(rid)) => self.tell(Event::Direct(rid)),
                Ok(None) => self.unchanged("There is nobody with this name on the server.")?,
                Err(why) => self.unchanged(&format!("The chat was not opened. {why}"))?,
            },
            Change::Edit { before } => if let Err(why) = result {
                self.change_back(&before, &format!("Your change was not saved. {why}"))?;
            },
            Change::Mark { rid, before, what } => if let Err(why) = result {
                self.store.mark(&rid, before)?;
                match what {
                    Write::Unread => self.unchanged(&format!("Not marked as unread. {why}"))?,
                    Write::Hide => {
                        self.store.show(&rid, true)?;
                        self.unchanged(&format!("Not hidden. {why}"))?;
                    }
                    _ => {}
                }
                self.tell(Event::Rooms);
            },
        }
        Ok(())
    }

    /// Nothing that was on its way when the connection dropped is sent again by itself.
    fn give_up(&mut self, why: &str) -> Stored {
        for (_, (change, _)) in std::mem::take(&mut self.writing) {
            self.answered(change, Err(why.to_owned()))?;
        }
        for m in std::mem::take(&mut self.marks) {
            self.answered(Change::Mark { rid: m.rid, before: m.before, what: m.what }, Err(why.to_owned()))?;
        }
        while let Some(m) = self.store.next_outgoing()? {
            self.store.set_outgoing(&m.id, Some(why))?;
            self.forward_failed(&m, why)?;
            self.tell(Event::Messages(m.rid));
        }
        Ok(())
    }

    fn write(&mut self) -> Stored {
        let late: Vec<u32> = self.writing.iter().filter(|(_, (_, at))| at.elapsed() > ANSWER).map(|(k, _)| *k).collect();
        for key in late {
            if let Some((change, _)) = self.writing.remove(&key) {
                self.answered(change, Err("The server did not answer, so this may not have been sent.".into()))?;
            }
        }
        // One message at a time, so they arrive in the order they were written.
        if !self.writing.values().any(|(c, _)| matches!(c, Change::Send { .. })) {
            if let Some(m) = self.store.next_outgoing()? {
                if self.gate.may_write(Write::Send) {
                    let quoted: Vec<_> = m.quote.iter().map(|id| (id.clone(), None)).collect();
                    let msg = self.with_quotes(&m.rid, &quoted, &m.body)?;
                    let mut new = json!({"_id": m.id, "rid": m.rid, "msg": msg});
                    if let Some(thread) = m.thread {
                        new["tmid"] = json!(thread);
                    }
                    self.ask(Change::Send { id: m.id }, Write::Send, json!([new]));
                }
            }
        }
        if self.marks.front().is_some_and(|m| self.gate.may_write(m.what)) {
            if let Some(m) = self.marks.pop_front() {
                self.ask(Change::Mark { rid: m.rid, before: m.before, what: m.what }, m.what, m.params);
            }
        }
        Ok(())
    }

    fn finished(&mut self, done: Done) -> Stored {
        match done {
            Done::Nothing | Done::Logout(Ok(()) | Err(Error::LoggedOut)) => {}
            Done::Logout(Err(_)) => if self.session.is_none() {
                let reason = "Logged out on this PC. The server could not be told, so that login stays valid there until it expires.";
                self.tell(Event::LoggedOut { reason: Some(reason.into()), code_needed: false });
            },
            Done::Login(Ok(s)) => {
                let same = self.store.meta("server")?.as_ref() == Some(&s.server) && self.store.meta("uid")?.as_ref() == Some(&s.uid);
                if !same {
                    self.store.clear()?; // another account never sees these messages
                    files::clear_pictures(self.vault.folder());
                    self.photos.forget();
                }
                for (k, v) in [("server", &s.server), ("uid", &s.uid), ("username", &s.username)] {
                    self.store.set_meta(k, v)?;
                }
                if self.remember {
                    let _ = credential(&s.server, &s.uid).and_then(|c| c.set_password(&s.token));
                }
                self.begin(s);
            }
            Done::Login(Err(e)) => self.tell(Event::LoggedOut { code_needed: e == Error::CodeNeeded, reason: Some(e.to_string()) }),
            // From before the connection dropped, so there may be a gap after it.
            Done::Lists { epoch: Some(epoch), .. } if epoch != self.epoch => {}
            Done::Lists { result: Ok(l), whole, epoch } => {
                (self.syncing, self.early) = (false, false);
                let me = self.session.as_ref().map(|s| s.uid.clone()).unwrap_or_default();
                self.store.save_subscriptions(&l.subscriptions)?;
                self.store.save_rooms(&l.rooms, &me)?;
                for (who, told) in l.avatars {
                    self.photos.learn(who, told);
                }
                if whole {
                    self.store.keep_only(&l.subscriptions.iter().map(|s| s.rid.clone()).collect::<Vec<_>>())?;
                }
                self.set_list_end(l.cursor, whole)?;
                // Something happened between that answer and the live connection, so what changed since is asked for once more.
                let early = epoch.is_none();
                if early || l.gone && !whole {
                    if l.gone && !whole {
                        self.store.set_meta("list_whole", "")?; // only the whole list tells which chats are gone
                    }
                    self.tell(Event::Rooms);
                    return Ok(());
                }
                self.synced = true;
                self.current = self.store.rooms()?.into_iter().filter(|r| r.coverage.is_some_and(|c| c.to >= r.last_ts)).map(|r| r.rid).collect();
                self.tell(Event::Rooms);
                self.tell(Event::Online);
            }
            Done::Lists { result: Err(e), epoch, .. } => {
                (self.syncing, self.early) = (false, false);
                // Without the live connection, the app says that already.
                if epoch.is_some() || self.connected || e == Error::LoggedOut {
                    self.trouble(e)?;
                }
            }
            Done::Presence(Ok(list)) => {
                for (person, _, etag) in &list {
                    self.photos.learn(Avatar::Person(person.username.clone()), Told::new(etag.clone(), Told::NoEtag));
                }
                self.photos.ready = true;
                let (people, statuses): (Vec<Person>, Vec<Status>) = list.into_iter().map(|(p, s, _)| (p, s)).unzip();
                self.store.save_people(&people)?;
                let mut list: Vec<_> = people.into_iter().map(|p| p.uid).zip(statuses).collect();
                // Who is offline is left out, and that may be the user.
                if let Some(me) = self.session.as_ref().map(|s| &s.uid).filter(|me| list.iter().all(|(uid, _)| uid != *me)) {
                    list.push((me.clone(), Status::Offline));
                }
                self.statuses(list);
            }
            Done::Presence(Err(e)) => {
                self.photos.ready = true;
                self.trouble(e)?;
            }
            Done::Photo { who, result } => {
                self.photo = None;
                // A request the gate never let out says nothing about this photo.
                if let Some(why) = self.gate.stopped().filter(|_| result.is_err()) {
                    self.tell(Event::Stopped(why));
                } else if self.photos.arrived(&who, result) {
                    self.tell(Event::Avatar(who));
                }
            }
            Done::Picture { id, epoch, result } => {
                self.pictures.retain(|p| p.id != id);
                let result = result.and_then(|bytes| self.vault.write(&picture_file(self.vault.folder(), &id), bytes).map_err(|e| Miss::Later(format!("The picture could not be saved: {e}"))));
                let error = result.err().map(|miss| {
                    match &miss {
                        Miss::Refused(why) => { self.no_picture.insert(id.clone(), why.clone()); }
                        // After a new connection it may be tried once more.
                        Miss::Later(why) => if epoch == self.epoch { self.not_now.insert(id.clone(), why.clone()); },
                    }
                    miss.why().to_owned()
                });
                if error.is_some() {
                    if let Some(why) = self.gate.stopped() {
                        self.tell(Event::Stopped(why));
                    }
                }
                self.tell(Event::Picture { id, error });
            }
            Done::Download { path, result } => {
                self.downloading = None;
                let state = result.map_or_else(Progress::Failed, Progress::Done);
                if matches!(state, Progress::Failed(_)) {
                    if let Some(why) = self.gate.stopped() {
                        self.tell(Event::Stopped(why));
                    }
                }
                self.tell(Event::Download { path, state });
            }
            Done::Upload(result) => {
                let Some(job) = self.uploading.take() else { return Ok(()) };
                match result {
                    Ok(Some(sent)) => {
                        // It arrives over the live connection too. Stored now, it shows without waiting.
                        if self.store.room(&sent.rid)?.is_some() {
                            self.store.save_live(&sent, self.current.contains(&sent.rid))?;
                            self.tell(Event::Rooms);
                            self.tell(Event::Messages(sent.rid));
                        }
                        self.upload(job.key, job.rid, Sending::Done);
                    }
                    // For some refusals the server reports no error and returns nothing.
                    Ok(None) => self.upload(job.key, job.rid, Sending::Failed("The server did not accept this file.".into())),
                    Err(NotSent { why, error }) => {
                        self.upload(job.key, job.rid, Sending::Failed(why));
                        if let Some(e) = error {
                            self.trouble(e)?;
                        }
                    }
                }
            }
            Done::Rules(Ok(r)) => {
                self.store.set_meta("site", &r.site)?;
                self.rules = Some(r);
                self.tell(Event::Rooms);
            }
            Done::Rules(Err(e)) => self.trouble(e)?, // quotes then use the address the user typed
            Done::Status { result: Ok(()), .. } => {}
            Done::Status { before, chosen, result: Err(e) } => {
                // Unless it has been changed again meanwhile.
                if let Some(me) = self.session.as_ref().filter(|_| self.mine == chosen).map(|s| s.uid.clone()) {
                    self.statuses(vec![(me, before)]);
                }
                self.unchanged(&format!("Your status was not changed. {e}"))?;
                self.trouble(e)?;
            }
            Done::Changed { result: Ok(()), .. } => {}
            Done::Changed { before, what, result: Err(e) } => {
                self.change_back(&before, &format!("{what} {e}"))?;
                self.tell(Event::Changed(before)); // it may be back in a list
                self.trouble(e)?;
            }
            Done::Kept { rid, star, result: Ok((all, total)) } => {
                self.note_kept(&all, star)?;
                self.tell(Event::Kept { rid, result: Ok((all, total)) });
            }
            Done::Kept { rid, star, result: Err(e) } => {
                let which = if star { "starred" } else { "pinned" };
                self.tell(Event::Kept { rid, result: Err(format!("The {which} messages could not be loaded. {e}")) });
                self.trouble(e)?;
            }
            Done::Keep { result: Ok(()), .. } => {}
            Done::Keep { before, stored, star, on, result: Err(e) } => {
                let why = keep_refused(star, on, &e);
                if stored {
                    self.change_back(&before, &why)?;
                } else {
                    self.unchanged(&why)?;
                }
                let now = self.store.message(&before.id)?.map_or(before, Box::new);
                self.tell(Event::Changed(now));
                self.trouble(e)?;
            }
            Done::Shown { result: Ok(()), .. } => {}
            Done::Shown { rid, result: Err(e) } => {
                self.store.show(&rid, false)?;
                self.tell(Event::Rooms);
                self.unchanged(&format!("The chat is still hidden. {e}"))?;
                self.trouble(e)?;
            }
            Done::Giphy(Ok(has)) => self.tell(Event::Giphy(has)),
            // Asked again at the next slash.
            Done::Giphy(Err(e)) => {
                self.commands_asked = false;
                self.trouble(e)?;
            }
            Done::Gifs { rid, words, result } => {
                let failed = result.as_ref().err().cloned();
                self.tell(Event::Gifs { rid, words, result: result.map_err(|e| no_gifs(&e)) });
                if let Some(e) = failed {
                    self.trouble(e)?;
                }
            }
            Done::GifSent { rid, thread, words, result } => {
                let failed = result.as_ref().err().cloned();
                self.tell(Event::GifSent { rid, thread, words, result: result.map_err(|e| no_gifs(&e)) });
                if let Some(e) = failed {
                    self.trouble(e)?;
                }
            }
            Done::Favourite { result: Ok(()), .. } => {}
            Done::Favourite { rid, on, result: Err(e) } => {
                self.store.favourite(&rid, !on)?;
                self.tell(Event::Rooms);
                self.unchanged(&format!("Your favourites were not changed. {e}"))?;
                self.trouble(e)?;
            }
            Done::Alerts { result: Ok(()), .. } | Done::Preferred { result: Ok(()), .. } => {}
            Done::Alerts { rid, before, after, result: Err(e) } => {
                // Unless they have been changed again meanwhile.
                if self.store.room(&rid)?.is_some_and(|r| r.alerts == after) {
                    self.store.set_alerts(&rid, &before)?;
                    self.tell(Event::Rooms);
                }
                self.unchanged(&format!("The notifications were not changed. {e}"))?;
                self.trouble(e)?;
            }
            Done::Preferences(Ok(p)) => if p != self.store.preferences()? {
                self.store.set_preferences(&p)?;
                self.tell(Event::Preferences);
            },
            Done::Preferences(Err(e)) => self.trouble(e)?, // the ones from the last time stay
            Done::Preferred { before, after, result: Err(e) } => {
                if self.store.preferences()? == after {
                    self.store.set_preferences(&before)?;
                    self.tell(Event::Preferences);
                }
                self.unchanged(&format!("The settings were not changed. {e}"))?;
                self.trouble(e)?;
            }
            Done::Rights { result: Ok((rights, grants)), whole } => {
                self.set_grants(&grants, whole)?;
                self.tell(Event::Rights(rights));
            }
            Done::Rights { result: Err(e), .. } => {
                self.rights_asked = false; // the next time it is needed
                self.trouble(e)?;
            }
            Done::Described { result: Ok(()), .. } => {}
            Done::Described { rid, what, before, text, result: Err(e) } => {
                // Unless it has been changed again meanwhile.
                if self.store.room(&rid)?.is_some_and(|r| r.detail(what) == text) {
                    self.store.describe(&rid, what, &before)?;
                    self.tell(Event::Rooms);
                }
                let name = match what { Detail::Topic => "topic", Detail::Announcement => "announcement" };
                self.unchanged(&format!("The {name} was not changed. {e}"))?;
                self.trouble(e)?;
            }
            Done::Role { result: Ok(()), .. } => {}
            Done::Role { rid, uid, role, on, result: Err(e) } => {
                self.tell(Event::Role { rid, uid, role, on: !on });
                self.unchanged(&if e.to_string().contains("error-remove-last-owner") {
                    "A chat needs an owner. Make someone else an owner first.".to_owned()
                } else {
                    format!("The role was not changed. {e}")
                })?;
                self.trouble(e)?;
            }
            Done::Members { rid, result: Ok(all) } => self.tell(Event::Members { rid, result: Ok(all) }),
            Done::Members { rid, result: Err(e) } => {
                self.tell(Event::Members { rid, result: Err(format!("The members could not be loaded. {e}")) });
                self.trouble(e)?;
            }
            Done::Thread { id, rid, epoch, result } => match result {
                Ok((all, complete)) => if self.store.room(&rid)?.is_some() {
                    let (answers, first): (Vec<_>, Vec<_>) = all.into_iter().partition(|m| m.thread.as_ref() == Some(&id));
                    // Answers from before the connection dropped are good, but newer ones may be missing.
                    if epoch != self.epoch {
                        self.threads.remove(&id);
                    }
                    self.store.save_thread(&id, &answers, complete)?;
                    for m in first.iter().filter(|m| m.id == id) {
                        self.store.save_live(m, false)?;
                    }
                    self.tell(Event::Messages(rid));
                },
                Err(e) => {
                    self.tell(Event::Refused(format!("The thread could not be compared with the server. {e}")));
                    self.trouble(e)?;
                }
            },
            Done::Page { rid, before, epoch, result } => {
                self.pages.retain(|p| !(p.rid == rid && p.before == before));
                // Asked for before the live connection was there, so messages may be missing after this page. For a chat on
                // screen it is good enough to look at until it is asked for again.
                if before.is_none() && (epoch != self.epoch || !self.connected) {
                    match result {
                        Err(Error::LoggedOut) => return self.trouble(Error::LoggedOut),
                        Ok(page) if self.open.iter().any(|(s, _)| s.rid == rid) && self.store.room(&rid)?.is_some() => {
                            self.store.save_loose(&page)?;
                            self.tell(Event::Messages(rid.clone()));
                        }
                        _ => {}
                    }
                    self.tell(Event::Loaded { rid, error: None });
                    return Ok(());
                }
                match result {
                    Ok(page) => {
                        if self.store.room(&rid)?.is_none() {
                            return Ok(()); // left the chat meanwhile
                        }
                        self.store.save_page(&rid, &page, before, crate::api::PAGE)?;
                        if before.is_none() {
                            self.current.insert(rid.clone());
                            self.checked.insert(rid.clone());
                        }
                        self.tell(Event::Messages(rid.clone()));
                        self.tell(Event::Loaded { rid, error: None });
                    }
                    Err(e) => {
                        let shown = e.to_string();
                        if matches!(e, Error::Rejected(_)) {
                            self.refused.insert(rid.clone());
                        }
                        self.tell(Event::Loaded { rid, error: Some(shown) });
                        self.trouble(e)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn trouble(&mut self, e: Error) -> Stored {
        match e {
            Error::LoggedOut => self.end(Some(e.to_string()), false)?,
            Error::Stopped(why) => self.tell(Event::Stopped(why)),
            _ => if let Some(why) = self.gate.stopped() {
                self.tell(Event::Stopped(why));
            },
        }
        Ok(())
    }

    /// Passes statuses on, and notes the user's own.
    fn statuses(&mut self, list: Vec<(String, Status)>) {
        let me = self.session.as_ref().map(|s| &s.uid);
        if let Some((_, status)) = list.iter().find(|(uid, _)| Some(uid) == me) {
            self.mine = *status;
        }
        self.tell(Event::Statuses(list));
    }

    // ---- live events

    fn live_event(&mut self, e: Live) -> Stored {
        match e {
            Live::Ready => {
                (self.connected, self.starting) = (true, false);
                self.epoch += 1; // pages asked for before now may have a gap after them
                self.ahead.clear();
                self.follow();
                if let Some(s) = self.session.clone() {
                    let api = self.api.clone();
                    self.job(async move { Done::Presence(api.presence(&s).await) });
                }
            }
            Live::Lost { retry_in } => {
                self.disconnect();
                self.fail_waiting("The connection was lost, so this was not downloaded.");
                // A file that is on its way has its own connection and may well arrive.
                self.fail_waiting_uploads("The connection was lost.");
                self.give_up(DROPPED)?;
                self.tell(Event::Offline { retry_in });
            }
            Live::LoggedOut => self.end(Some(Error::LoggedOut.to_string()), false)?,
            Live::Message(m) => {
                // The server also sends messages from public channels the user never joined.
                if self.store.room(&m.rid)?.is_none() {
                    return Ok(());
                }
                self.store.save_live(&m, self.current.contains(&m.rid))?;
                if let Some((ts, author)) = &m.extra.pin_of {
                    self.pinned_elsewhere(&m.rid, *ts, author)?;
                }
                self.tell(Event::Changed(Box::new(m.clone())));
                if matches!(m.system.as_deref(), Some("subscription-role-added" | "subscription-role-removed" | "new-owner" | "owner-removed" | "new-moderator" | "moderator-removed" | "new-leader" | "leader-removed")) {
                    self.tell(Event::RolesChanged(m.rid.clone()));
                }
                self.tell(Event::Messages(m.rid));
                self.tell(Event::Rooms);
            }
            Live::Deleted { id } => {
                self.store.delete_message(&id)?;
                for (s, _) in &self.open {
                    self.tell(Event::Messages(s.rid.clone()));
                }
                self.tell(Event::Deleted(id));
            }
            Live::Chat(s) => {
                let new = self.store.room(&s.rid)?.is_none();
                self.store.save_subscriptions(std::slice::from_ref(&s))?;
                if new {
                    // Its first message may have arrived before we knew the chat, so have its history fetched.
                    self.store.save_rooms(&[RoomInfo { rid: s.rid, last_ts: Some(now_ms()), uids: vec![], last_message: None, team: None, topic: None, announcement: None }], "")?;
                }
                self.tell(Event::Rooms);
            }
            Live::ChatGone(rid) => {
                self.store.remove_rooms(std::slice::from_ref(&rid))?;
                self.current.remove(&rid);
                self.tell(Event::Rooms);
            }
            Live::Room(r) => {
                let me = self.session.as_ref().map(|s| s.uid.clone()).unwrap_or_default();
                self.store.save_rooms(&[RoomInfo { last_message: None, ..r }], &me)?;
                self.tell(Event::Rooms);
            }
            Live::Notification(n) => self.tell(Event::Notification(n)),
            Live::Written { key, result } => if let Some((change, _)) = self.writing.remove(&key) {
                self.answered(change, result)?;
            },
            Live::Avatar(who, etag) => self.photos.learn(who, Told::new(etag, Told::No)),
            Live::Status(uid, status) => self.statuses(vec![(uid, status)]),
            Live::Typing { rid, thread, who, on } => if self.session.as_ref().is_some_and(|s| s.username != who) {
                self.tell(Event::Typing { rid, thread, who, on });
            },
        }
        Ok(())
    }

    /// Marks the stored ones among pinned or starred messages. Those stored by an older version carry no mark yet.
    fn note_kept(&mut self, all: &[Message], star: bool) -> Stored {
        let Some(uid) = self.session.as_ref().map(|s| s.uid.clone()) else { return Ok(()) };
        for m in all {
            if let Some(mut stored) = self.store.message(&m.id)?.filter(|s| !s.is_kept(star, &uid)) {
                stored.keep(star, &uid, true);
                self.store.overwrite(&stored)?;
                self.tell(Event::Messages(stored.rid));
            }
        }
        Ok(())
    }

    /// Someone pinned the message that this author wrote then.
    fn pinned_elsewhere(&mut self, rid: &str, ts: i64, author: &str) -> Stored {
        match self.store.since(rid, ts, 5)?.into_iter().find(|m| m.ts == ts && m.username == author) {
            Some(mut m) if !m.extra.pinned => {
                m.extra.pinned = true;
                self.store.overwrite(&m)?;
                self.tell(Event::Changed(Box::new(m)));
            }
            Some(_) => {}
            None => self.tell(Event::Unlisted(rid.to_owned())),
        }
        Ok(())
    }

    // ---- deciding what to ask next

    fn pump(&mut self) -> Stored {
        let Some(s) = self.session.clone() else { return Ok(()) };
        if let Some(why) = self.gate.stopped() {
            self.stop_files(&why);
            self.stop_uploads(&why);
            return self.give_up(&why);
        }
        // What is new in the chats on screen doesn't wait for the chat list, nor for the first live connection.
        if self.starting || self.connected && !self.synced {
            for rid in self.open.iter().map(|(s, _)| s.rid.clone()).collect::<Vec<_>>() {
                if !self.refused.contains(&rid) && self.ahead.insert(rid.clone()) {
                    self.fetch(&rid, None, Who::User)?;
                }
            }
        }
        if !self.connected {
            return Ok(());
        }
        self.next_download(&s);
        self.next_upload(&s);
        if !self.synced {
            if !self.syncing && !self.early {
                self.syncing = true;
                self.ask_lists(&s, Some(self.epoch));
            }
            return Ok(());
        }
        self.write()?;
        self.next_pictures(&s);
        self.next_photo(&s);
        if self.rules.is_none() {
            self.rules = Some(Rules::default()); // asked for once, whatever comes of it
            let (api, s) = (self.api.clone(), s.clone());
            self.job(async move { Done::Rules(api.rules(&s).await) });
        }
        if !self.preferences_asked {
            self.preferences_asked = true;
            let (api, s) = (self.api.clone(), s.clone());
            self.job(async move { Done::Preferences(api.preferences(&s, Who::Background).await) });
        }
        // Menus depend on them, and the first one should not have to wait.
        if !self.read_only && !self.rights_ahead {
            self.rights_ahead = true;
            self.ask_rights(&s);
        }
        let threads: Vec<(String, String)> = self.open.iter().filter_map(|(s, _)| Some((s.rid.clone(), s.thread.clone()?))).filter(|(_, id)| !self.threads.contains(id)).collect();
        for (rid, id) in threads {
            self.threads.insert(id.clone());
            let (api, s, epoch, first) = (self.api.clone(), s.clone(), self.epoch, self.store.message(&id)?.is_none());
            self.job(async move { let result = api.thread(&s, &id, first).await; Done::Thread { id, rid, epoch, result } });
        }
        // The chats on screen come first.
        for rid in self.open.iter().map(|(s, _)| s.rid.clone()).collect::<Vec<_>>() {
            if !self.current.contains(&rid) && !self.refused.contains(&rid) {
                self.fetch(&rid, None, Who::User)?;
            }
        }
        let rooms: Vec<Room> = self.store.rooms()?.into_iter().filter(|r| r.last_ts > 0).collect();
        let progress = (rooms.iter().filter(|r| self.current.contains(&r.rid) || self.refused.contains(&r.rid)).count(), rooms.len());
        if progress != self.progress {
            self.progress = progress;
            self.tell(Event::Progress { done: progress.0, total: progress.1 });
        }
        // Then their edits and deletions, once they have been open for a moment. Then everything else, newest first.
        // Only if it may go out right now, because by the time it may, something else can matter more.
        if !self.gate.delay(Call::History, Who::Background).is_zero() {
            return Ok(());
        }
        let recheck = self.open.iter().filter(|(s, since)| self.current.contains(&s.rid) && !self.checked.contains(&s.rid) && !self.refused.contains(&s.rid)
            && since.elapsed() > Duration::from_secs(2)).find_map(|(s, _)| rooms.iter().find(|r| r.rid == s.rid)).map(|r| r.rid.clone());
        if let Some(rid) = &recheck {
            self.cancel(|p| p.who == Who::Background && &p.rid != rid);
        }
        if self.pages.iter().any(|p| p.who == Who::Background) {
            return Ok(());
        }
        // What lies further back, for the chats the user wants to have whole. While such a chat is on screen, it takes turns
        // with the others. Those that aren't come last.
        let older = |r: &Room| Some((r.rid.clone(), Some(r.coverage.filter(|c| r.whole && c.has_older && !self.refused.contains(&r.rid))?.from)));
        let whole = rooms.iter().filter(|r| self.open.iter().any(|(s, _)| s.rid == r.rid)).find_map(older);
        let newest = rooms.iter().find(|r| !self.current.contains(&r.rid) && !self.refused.contains(&r.rid) && !self.pages.iter().any(|p| p.rid == r.rid))
            .map(|r| (r.rid.clone(), None));
        let turns = if self.whole_next { whole.or(newest) } else { newest.or(whole) };
        let next = recheck.map(|rid| (rid, None)).or(turns).or_else(|| rooms.iter().find_map(older));
        self.whole_next = next.as_ref().is_some_and(|(_, before)| before.is_none());
        match next {
            Some((rid, before)) => self.fetch(&rid, before, Who::Background),
            None => Ok(()),
        }
    }

    /// Once in a login.
    fn ask_rights(&mut self, s: &Session) {
        if !self.rights_asked {
            self.rights_asked = true;
            let (api, s, grants) = (self.api.clone(), s.clone(), self.grants().unwrap_or_default());
            let whole = grants.newest == 0;
            self.job(async move { Done::Rights { result: api.rights(&s, grants).await, whole } });
        }
    }

    /// Asks to hear who is writing in the chats on screen, and what is deleted there.
    fn follow(&self) {
        if let Some(l) = &self.live {
            let _ = l.asks.send(Ask::Open(self.open.iter().map(|(s, _)| s.rid.clone()).collect()));
        }
    }

    fn next_pictures(&mut self, s: &Session) {
        for i in 0..self.wanted.len() {
            let w = &self.wanted[i];
            // Those of the server have paths, and those from elsewhere whole addresses.
            let web = !w.path.starts_with('/');
            // A trial talks to its server and to nothing else.
            if web && self.trial.is_some() || self.pictures.iter().filter(|p| p.web == web).count() >= if web { web::AT_ONCE } else { FILES_AT_ONCE }
                || self.no_picture.contains_key(&w.id) || self.not_now.contains_key(&w.id) || self.pictures.iter().any(|p| p.id == w.id)
                || picture_file(self.vault.folder(), &w.id).exists() || web && !self.web.may_start(std::time::Instant::now()) {
                continue;
            }
            let (w, api, s, epoch) = (w.clone(), self.api.clone(), s.clone(), self.epoch);
            let sent = Rc::new(Cell::new(false));
            let (mark, id) = (sent.clone(), w.id.clone());
            let client = self.web.client();
            let (picture, abort) = abortable(async move {
                if web {
                    mark.set(true);
                    web::fetch(client, w.path).await.ok_or_else(|| Miss::Refused("No picture.".into()))
                } else {
                    files::fetch_picture(&api, &s, &w.path, || mark.set(true)).await
                }
            });
            self.pictures.push(PictureJob { id: id.clone(), web, sent, abort });
            self.job(async move { picture.await.map_or(Done::Nothing, |result| Done::Picture { id, epoch, result }) });
        }
    }

    /// Not while the user waits for messages.
    fn next_photo(&mut self, s: &Session) {
        if self.photo.is_some() || self.pages.iter().any(|p| p.who == Who::User) {
            return;
        }
        let mut gone = Vec::new();
        let next = self.photos.next(&mut gone);
        for who in gone {
            self.tell(Event::Avatar(who));
        }
        let Some(who) = next else { return };
        let sent = Rc::new(Cell::new(false));
        let (api, s, mark, whose) = (self.api.clone(), s.clone(), sent.clone(), who.clone());
        let (photo, abort) = abortable(async move { avatars::fetch(&api, &s, &whose, || mark.set(true)).await });
        self.photo = Some(PhotoJob { who: who.clone(), sent, abort });
        self.job(async move { photo.await.map_or(Done::Nothing, |result| Done::Photo { who, result }) });
    }

    fn next_download(&mut self, s: &Session) {
        if self.downloading.is_some() {
            return;
        }
        let Some(d) = self.downloads.pop_front() else { return };
        let (api, s, events) = (self.api.clone(), s.clone(), self.events.clone());
        let (path, name, folder) = (d.path.clone(), d.name.clone(), d.folder.clone());
        let (file, abort) = abortable(async move {
            let report = |state| { let _ = events.send(Event::Download { path: path.clone(), state }); };
            let result = files::download(&api, &s, &path, &name, &folder, report).await;
            Done::Download { path, result }
        });
        self.downloading = Some((d, abort));
        self.job(async move { file.await.unwrap_or(Done::Nothing) });
    }

    fn next_upload(&mut self, s: &Session) {
        if self.uploading.is_some() {
            return;
        }
        let Some(Upload { key, out }) = self.uploads.pop_front() else { return };
        let (api, s, events, rid) = (self.api.clone(), s.clone(), self.events.clone(), out.rid.clone());
        let limit = self.rules.as_ref().and_then(|r| r.bytes);
        let stage = Rc::new(Cell::new(Stage::Waiting));
        let (mark, chat) = (stage.clone(), rid.clone());
        let (file, abort) = abortable(async move {
            let report = |state| { let _ = events.send(Event::Upload { key, rid: chat.clone(), state }); };
            files::upload(&api, &s, out, limit, &mark, report).await
        });
        self.uploading = Some(UploadJob { key, rid, stage, abort });
        self.job(async move { file.await.map_or(Done::Nothing, Done::Upload) });
    }

    fn fetch(&mut self, rid: &str, before: Option<i64>, who: Who) -> Stored {
        let (Some(s), Some(_)) = (self.session.clone(), self.store.room(rid)?) else { return Ok(()) };
        if let Some(p) = self.pages.iter().find(|p| p.rid == rid && p.before == before) {
            if p.who == Who::User || who == Who::Background || p.sent.get() {
                return Ok(());
            }
            // The user opened a chat that was only queued in the background: ask again, ahead of the queue.
            self.cancel(|p| p.rid == rid && p.before == before);
        }
        if who == Who::User {
            self.tell(Event::Loading { rid: rid.to_owned(), wait: self.gate.delay(Call::History, Who::User) });
        }
        let sent = Rc::new(Cell::new(false));
        let (api, rid, mark, epoch) = (self.api.clone(), rid.to_owned(), sent.clone(), self.epoch);
        let id = rid.clone();
        let (page, abort) = abortable(async move { api.history(&s, &id, before, who, || mark.set(true)).await });
        self.pages.push(PageJob { rid: rid.clone(), before, who, sent: sent.clone(), abort });
        self.job(async move {
            match page.await {
                Ok(result) => Done::Page { rid, before, epoch, result },
                // Taken back before it was sent.
                Err(_) => Done::Nothing,
            }
        });
        Ok(())
    }
}

/// Why a pin or a star was not changed. Pinning is often only for owners and moderators.
fn keep_refused(star: bool, on: bool, e: &Error) -> String {
    let (what, verb) = match (star, on) {
        (false, true) => ("Not pinned.", "pin"),
        (false, false) => ("Not unpinned.", "unpin"),
        (true, true) => ("Not starred.", "star"),
        (true, false) => ("Not unstarred.", "unstar"),
    };
    match e {
        Error::Rejected(why) if why.contains("not-authorized") || why.contains("not-allowed") => format!("{what} You are not allowed to {verb} messages here."),
        e => format!("{what} {e}"),
    }
}

/// 17 characters, like the ones Rocket.Chat's own clients make.
fn new_id() -> String {
    const LETTERS: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTWXYZabcdefghijkmnopqrstuvwxyz";
    let mut rng = rand::rng();
    (0..17).map(|_| LETTERS[rng.random_range(0..LETTERS.len())] as char).collect()
}

fn credential(server: &str, uid: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("{uid} at {server}"))
}

#[cfg(test)]
mod tests {
    use super::{Error, keep_refused};

    #[test]
    fn a_refused_pin_is_said_in_plain_words() {
        let no = Error::Rejected("Not Authorized [not-authorized]".into());
        assert_eq!(keep_refused(false, true, &no), "Not pinned. You are not allowed to pin messages here.");
        assert_eq!(keep_refused(false, false, &no), "Not unpinned. You are not allowed to unpin messages here.");
        assert_eq!(keep_refused(true, true, &Error::Unreachable), format!("Not starred. {}", Error::Unreachable));
    }
}
