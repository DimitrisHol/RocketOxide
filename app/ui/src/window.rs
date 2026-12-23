//! The one window: login, chat list, messages, writing and search.

use crate::actions;
use crate::content::{self, Tools};
use crate::files::{self, Files, Look};
use crate::format::{short, snippet};
use crate::icons::icon;
use crate::popups::{self, Show};
use crate::rows::{self, Act, OnAct, Place, Row};
use crate::taskbar;
use crate::themes;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use raw_window_handle::RawWindowHandle;
use rocketoxide_core::engine::{Command, Event, Handle};
use rocketoxide_core::files::{Attachment, Progress, Wanted};
use rocketoxide_core::markup::Target;
use rocketoxide_core::model::{File, Message, Notification, Person, RoomKind, Status};
use rocketoxide_core::store::{Hit, Room, Store, fold};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

mod listed;
mod picker;
mod sending;
mod thread;
mod typing;
mod within;
mod writing;

pub use within::{FindInChat, Newer, Older};
pub use writing::{Down, Take, Up};

actions!(rocketoxide, [FocusSearch, CloseSearch, NextResult, PreviousResult, NextChat, PreviousChat, MarkUnread]);

pub fn keys() -> Vec<KeyBinding> {
    let mut keys = vec![
        KeyBinding::new("ctrl-k", FocusSearch, None),
        KeyBinding::new("alt-down", NextChat, None),
        KeyBinding::new("alt-up", PreviousChat, None),
        KeyBinding::new("alt-u", MarkUnread, None),
        KeyBinding::new("escape", CloseSearch, Some("Chats")),
        KeyBinding::new("down", NextResult, Some("ChatSearch > Input")),
        KeyBinding::new("up", PreviousResult, Some("ChatSearch > Input")),
    ];
    keys.extend(writing::keys());
    keys.extend(within::keys());
    keys
}

/// Messages put on screen when a chat opens. More are added while scrolling back.
const SCREEN: usize = 200;
/// Around a search result, at most this many newer messages are loaded with it.
const AROUND: usize = 2000;
const EVERYTHING: usize = 1_000_000;
/// A chat counts as read after it has been in view this long, so that passing by doesn't mark it.
const LOOKED_AT: Duration = Duration::from_secs(1);
const NOTICE: Duration = Duration::from_secs(8);
/// Pictures that are in view for less than this are not asked for.
const PASSING: Duration = Duration::from_millis(200);

pub struct Problem(pub SharedString);

impl Render for Problem {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child(self.0.clone())
    }
}

enum Connection {
    Connecting,
    Online,
    Offline { until: Instant },
    Stopped(SharedString),
}

enum Item {
    Title(&'static str),
    Chat(usize),
}

enum Found {
    Title(SharedString),
    Chat(Room),
    /// Someone the user has no direct chat with yet.
    Person(Person),
    Message { hit: Box<Hit>, line: SharedString, marks: Vec<Range<usize>>, about: SharedString, time: SharedString },
}

struct Login {
    server: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    code: Entity<InputState>,
    code_needed: bool,
    busy: bool,
    error: Option<SharedString>,
}

/// How long something took from the click to the finished picture. Written only when RO_TIMING names a file.
/// `work` leaves out the wait for the screen's next refresh, which depends on the screen and not on us.
pub struct Timing {
    pub what: &'static str,
    pub started: Instant,
    pub database: Duration,
    pub work: Duration,
}

impl Timing {
    fn write(self) {
        let Some(file) = std::env::var_os("RO_TIMING") else { return };
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let ms = |d: Duration| d.as_secs_f64() * 1000.;
            let _ = writeln!(f, "{} {:.2} {:.2} {:.2}", self.what, ms(self.started.elapsed()), ms(self.work), ms(self.database));
        }
    }
}

pub struct ChatWindow {
    engine: Handle,
    store: Store,
    session: Option<SharedString>,
    connection: Connection,
    login: Login,
    rooms: Vec<Room>,
    hidden: Vec<Room>,
    typing: Vec<typing::Typing>,
    items: Vec<Item>,
    statuses: HashMap<String, Status>,
    progress: (usize, usize),
    list_scroll: UniformListScrollHandle,

    open: Option<String>,
    messages: Vec<Message>,
    rows: Rc<Vec<Row>>,
    marked: Option<SharedString>,
    scroller: Entity<MessageScrollerState>,
    /// False when showing the surroundings of an old search result that don't reach the present.
    at_latest: bool,
    around: bool,
    asked_older: bool,
    no_older: bool,
    loading: Option<Instant>,
    error: Option<SharedString>,

    thread: Option<thread::Thread>,
    within: Option<within::Within>,
    picker: Option<picker::Picker>,
    /// The message the next one will quote.
    quoting: Option<Message>,
    /// The message being changed, and in which message box.
    editing: Option<(Message, Place)>,
    /// The user is asked whether to really delete it.
    deleting: Option<Message>,
    names: Option<writing::Names>,
    /// Files that go with the next message, under the id of its chat or thread.
    attached: HashMap<String, Vec<Attachment>>,
    uploads: Vec<sending::Upload>,
    last_upload: u32,
    /// The short wait before the server is asked for people.
    finding: Option<Task<()>>,
    /// A direct chat that was just started, and opens as soon as it is stored.
    /// Where in it to go is known only for a search result.
    expected: Option<(String, Option<Message>)>,
    files: Rc<RefCell<Files>>,
    pictures: Entity<files::Kept>,
    /// The pictures last asked for, and the short wait before that, so that scrolling past doesn't ask.
    asked: Vec<Wanted>,
    asking: Option<Task<()>>,
    /// A picture shown large, over everything else.
    viewing: Option<File>,

    search: Entity<InputState>,
    search_store: Arc<Mutex<Store>>,
    search_serial: Arc<AtomicU64>,
    found: Option<Vec<Found>>,
    chosen: usize,
    found_scroll: UniformListScrollHandle,

    composer: Entity<TextareaState>,
    drafts: HashMap<String, String>,
    unsaved: HashSet<String>,
    notice: Option<(SharedString, Instant)>,

    read_only: bool,
    /// This window is the one in front.
    active: bool,
    /// Marks the chat in view as read when it finishes. Dropping it cancels that.
    reading: Option<(String, Task<()>)>,
    /// Marked as unread by the user, so it stays that way until they open it again.
    held: Option<String>,
    /// The open chat keeps its place in the list: whether that is under "Unread".
    kept: Option<(String, bool)>,
    /// Chats with a pop-up that may still be on screen.
    popped: HashSet<String>,
    pop_up_limit: popups::Limit,
    count: i64,
    window: AnyWindowHandle,

    leaving: bool,
    focus: FocusHandle,
    themes: Entity<themes::Picker>,
    actions: Entity<actions::List>,
    timing: Option<Timing>,
    _subscriptions: Vec<Subscription>,
}

impl ChatWindow {
    pub fn new(engine: Handle, events: UnboundedReceiver<Event>, store: Store, search_store: Store, files: Files, read_only: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let server = store.meta("server").ok().flatten().unwrap_or_else(|| "http://localhost:3000".into());
        let user = store.meta("username").ok().flatten().unwrap_or_default();
        let login = Login {
            server: cx.new(|cx| InputState::new(window, cx).default_value(server)),
            user: cx.new(|cx| InputState::new(window, cx).default_value(user)),
            password: cx.new(|cx| InputState::new(window, cx).masked(true)),
            code: cx.new(|cx| InputState::new(window, cx)),
            code_needed: false, busy: false, error: None,
        };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search chats and messages (Ctrl+K)"));
        let composer = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true));
        let handle = window.window_handle();
        let this = cx.weak_entity();
        cx.on_system_notification_response(move |answer, cx| {
            let this = this.clone();
            handle.update(cx, |_, window, cx| {
                window.activate_window();
                this.update(cx, |this, cx| if this.session.is_some() && answer.tag != popups::MANY { this.open_chat(answer.tag.to_string(), None, window, cx) }).ok();
            }).ok();
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&composer, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::Change => {
                    this.keep_draft(cx);
                    this.look_for_name(Place::Chat, cx);
                }
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                _ => {}
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if pretend_active().is_none() {
                    this.active = window.is_window_active();
                    if this.active {
                        this.remove_pop_up(popups::MANY, cx);
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::Change => this.run_search(cx),
                InputEvent::PressEnter { .. } => this.open_chosen(window, cx),
                _ => {}
            }),
            cx.observe_window_appearance(window, |_, window, cx| themes::apply_saved(window, cx)),
        ];
        for field in [&login.server, &login.user, &login.password, &login.code] {
            subscriptions.push(cx.subscribe_in(field, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.log_in(window, cx);
                }
            }));
        }
        Self::listen(events, cx);
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(ListAlignment::Bottom));
        Self {
            engine, store, session: None, connection: Connection::Connecting, login, rooms: vec![], hidden: vec![], typing: vec![], items: vec![], statuses: HashMap::new(), progress: (0, 0),
            list_scroll: UniformListScrollHandle::new(), open: None, messages: vec![], rows: Rc::default(), marked: None, scroller,
            at_latest: true, around: false, asked_older: false, no_older: false, loading: None, error: None, search,
            thread: None, within: None, picker: None, quoting: None, editing: None, deleting: None, names: None, attached: HashMap::new(), uploads: vec![], last_upload: 0, finding: None, expected: None, files: Rc::new(RefCell::new(files)), pictures: cx.new(|_| files::Kept::default()), asked: vec![], asking: None, viewing: None,
            search_store: Arc::new(Mutex::new(search_store)), search_serial: Arc::default(), found: None, chosen: 0,
            found_scroll: UniformListScrollHandle::new(), composer, drafts: HashMap::new(), unsaved: HashSet::new(), notice: None, read_only,
            active: pretend_active().unwrap_or(window.is_window_active()), reading: None, held: None, kept: None, popped: HashSet::new(), pop_up_limit: popups::Limit::default(), count: 0, window: handle, leaving: false, focus: cx.focus_handle(), themes: cx.new(|cx| themes::Picker::new(window, cx)), actions: cx.new(|cx| actions::List::new(window, cx)), timing: None, _subscriptions: subscriptions,
        }
    }

    /// The page changed, and what had the keyboard is gone. Without this, no key works until the first click.
    fn take_keyboard(&self, cx: &mut Context<Self>) {
        let (window, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| this.update(cx, |this, cx| {
                if this.session.is_some() {
                    return this.focus_chat(window, cx);
                }
                let l = &this.login;
                let field = if l.code_needed { &l.code } else if l.user.read(cx).value().is_empty() { &l.user } else { &l.password };
                field.clone().update(cx, |f, cx| f.focus(window, cx));
            }).ok()).ok();
        });
    }

    fn listen(mut events: UnboundedReceiver<Event>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Some(first) = events.recv().await {
                // Everything that has already arrived is handled in one go, and drawn once.
                let mut batch = vec![first];
                while let Ok(e) = events.try_recv() {
                    if !batch.contains(&e) {
                        batch.push(e);
                    }
                }
                if this.update(cx, |this, cx| batch.into_iter().for_each(|e| this.event(e, cx))).is_err() {
                    return;
                }
            }
        }).detach();
        // Countdowns need a redraw every second, but only while one is on screen.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |this, cx| {
                    this.save_drafts();
                    if let Some(active) = pretend_active().filter(|a| *a != this.active) {
                        this.active = active;
                        cx.notify();
                    }
                    let over = this.notice.take_if(|(_, until)| *until <= Instant::now()).is_some();
                    if this.forget_typing() || over || this.loading.is_some() || matches!(this.connection, Connection::Offline { .. }) {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        }).detach();
    }

    fn event(&mut self, e: Event, cx: &mut Context<Self>) {
        match e {
            Event::LoggedIn { username, .. } => {
                self.session = Some(username.into());
                self.drafts = self.store.drafts().unwrap_or_default().into_iter().collect();
                (self.login.busy, self.login.error, self.login.code_needed) = (false, None, false);
                self.take_keyboard(cx);
            }
            Event::LoggedOut { reason, code_needed } => {
                self.session = None;
                self.login.busy = false;
                self.login.code_needed = code_needed;
                self.login.error = reason.map(Into::into);
                self.close_chat(cx);
                self.found = None;
                self.drafts.clear();
                self.unsaved.clear();
                self.popped.clear();
                self.files.borrow_mut().forget();
                self.pictures.update(cx, |p, cx| p.clear(cx));
                (self.viewing, self.thread, self.picker, self.quoting) = (None, None, None, None);
                (self.editing, self.deleting, self.names, self.finding, self.expected) = (None, None, None, None, None);
                self.attached.clear();
                self.uploads.clear();
                clear_pop_ups(cx);
                self.take_keyboard(cx);
                self.statuses.clear();
            }
            Event::Connecting => self.connection = Connection::Connecting,
            Event::Online => {
                self.connection = Connection::Online;
                self.files.borrow_mut().try_again();
                self.asked.clear();
            }
            Event::Offline { retry_in } => {
                self.connection = Connection::Offline { until: Instant::now() + retry_in };
                self.typing.clear();
                self.loading = None;
            }
            Event::Stopped(why) => {
                self.connection = Connection::Stopped(why.into());
                self.loading = None;
            }
            Event::Rooms => {
                self.load_rooms(cx);
                self.open_expected(cx);
            }
            Event::People => self.more_people(cx),
            Event::Upload { key, state, .. } => self.upload_changed(key, state),
            Event::Direct(rid) => {
                self.expected = Some((rid, None));
                self.open_expected(cx);
            }
            Event::Messages(rid) => if self.open.as_ref() == Some(&rid) {
                self.asked_older = false;
                self.reload(cx);
                self.reload_thread(&rid, cx);
            },
            Event::Statuses(list) => self.statuses.extend(list),
            Event::Typing { rid, thread, who, on } => self.someone_types(rid, thread, who, on),
            Event::Notification(n) => self.pop_up(n, cx),
            Event::Picture { id, error } => self.files.borrow_mut().arrived(id, error),
            Event::Download { path, state } => {
                match &state {
                    Progress::Running { .. } => {}
                    Progress::Done(file) => self.say(format!("Saved {} in {}", file.file_name().unwrap_or_default().to_string_lossy(), file.parent().and_then(|f| f.file_name()).unwrap_or_default().to_string_lossy())),
                    Progress::Failed(why) => self.say(format!("Not downloaded. {why}")),
                }
                self.files.borrow_mut().downloads.insert(path, state);
            }
            Event::Refused(why) => {
                self.expected = None;
                self.say(why);
            }
            Event::Loading { rid, wait } => if self.open.as_ref() == Some(&rid) {
                self.loading = Some(Instant::now() + wait);
            },
            Event::Loaded { rid, error } => if self.open.as_ref() == Some(&rid) {
                self.loading = None;
                self.no_older |= error.is_some();
                self.error = error.map(Into::into);
            },
            Event::Progress { done, total } => self.progress = (done, total),
        }
        cx.notify();
    }

    // ---- login

    fn log_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = |f: &Entity<InputState>, cx: &App| f.read(cx).value().to_string();
        let (server, user, password, code) = (read(&self.login.server, cx), read(&self.login.user, cx), read(&self.login.password, cx), read(&self.login.code, cx));
        if self.login.busy || self.session.is_some() {
            return;
        }
        if user.trim().is_empty() || password.is_empty() {
            self.login.error = Some("Enter your username and password.".into());
            return cx.notify();
        }
        self.login.busy = true;
        self.login.error = None;
        let code = Some(code.trim().to_owned()).filter(|c| !c.is_empty());
        if !self.login.code_needed || code.is_some() {
            self.login.code.update(cx, |f, cx| f.set_value("", window, cx));
        }
        self.engine.send(Command::Login { server, user: user.trim().to_owned(), password, code });
        cx.notify();
    }

    fn log_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leaving {
            self.leaving = true; // asks once more, and forgets the question after a few seconds
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                this.update(cx, |this, cx| { this.leaving = false; cx.notify(); }).ok();
            }).detach();
            return cx.notify();
        }
        self.leaving = false;
        self.login.password.update(cx, |f, cx| f.set_value("", window, cx));
        self.search.update(cx, |f, cx| f.set_value("", window, cx));
        self.engine.send(Command::Logout);
    }

    // ---- chats

    fn load_rooms(&mut self, cx: &mut Context<Self>) {
        self.rooms = self.store.rooms().unwrap_or_default();
        self.hidden = self.store.hidden().unwrap_or_default();
        if self.open.as_ref().is_some_and(|rid| !self.rooms.iter().any(|r| &r.rid == rid)) {
            self.close_chat(cx);
        }
        self.group();
        self.show_count(cx);
    }

    /// Opens the chat the user asked for, once it is in the list.
    fn open_expected(&mut self, cx: &mut Context<Self>) {
        let Some((rid, hit)) = self.expected.take_if(|(rid, _)| self.rooms.iter().any(|r| &r.rid == rid)) else { return };
        let (window, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| this.update(cx, |this, cx| {
                this.open_chat(rid, hit.as_ref(), window, cx);
                this.show_in_list();
            }).ok()).ok();
        });
    }

    /// Opens a chat, which may be one the user has hidden.
    fn go_to(&mut self, rid: String, hit: Option<Message>, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden.iter().any(|r| r.rid == rid) {
            self.engine.send(Command::Show(rid.clone()));
            (self.expected, self.notice) = (Some((rid, hit)), None);
        } else {
            self.open_chat(rid, hit.as_ref(), window, cx);
        }
    }

    fn hide(&mut self, rid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.rooms.iter().find(|r| r.rid == rid).map(|r| r.display.clone()).filter(|_| !self.read_only) else { return };
        if self.open.as_ref() == Some(&rid) {
            self.close_chat(cx);
            self.focus.focus(window, cx);
        }
        self.say(format!("{name} is hidden until someone writes there. Ctrl+K finds it."));
        self.engine.send(Command::Hide(rid));
        cx.notify();
    }

    fn is_unread(&self, r: &Room) -> bool {
        self.kept.as_ref().filter(|(rid, _)| rid == &r.rid).map_or(r.unread > 0 || r.alert, |(_, unread)| *unread)
    }

    fn group(&mut self) {
        let mut items = std::mem::take(&mut self.items);
        items.clear();
        let unread = |r: &Room| self.is_unread(r);
        let groups: [(&'static str, &dyn Fn(&Room) -> bool); 3] = [
            ("Unread", &unread),
            ("Channels", &|r| !unread(r) && r.kind != RoomKind::Direct),
            ("Direct messages", &|r| !unread(r) && r.kind == RoomKind::Direct),
        ];
        for (title, belongs) in groups {
            let start = items.len();
            items.push(Item::Title(title));
            items.extend(self.rooms.iter().enumerate().filter(|(_, r)| belongs(r)).map(|(i, _)| Item::Chat(i)));
            if items.len() == start + 1 {
                items.pop();
            }
        }
        self.items = items;
    }

    /// The number of unread messages, in the window's title and on its taskbar button.
    fn show_count(&mut self, cx: &mut Context<Self>) {
        let count = if self.session.is_some() { self.rooms.iter().map(|r| r.unread).sum() } else { 0 };
        if count == self.count {
            return;
        }
        self.count = count;
        let window = self.window;
        cx.spawn(async move |_, cx| {
            let handle = window.update(cx, |_, window, _| {
                window.set_window_title(&if count > 0 { format!("({count}) RocketOxide") } else { "RocketOxide".to_owned() });
                match raw_window_handle::HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
                    _ => None,
                }
            });
            // Outside of the update, because Windows may handle other messages during this call.
            if let Some(Err(e)) = handle.ok().flatten().map(|h| taskbar::show_count(h, count)) {
                eprintln!("the taskbar count was not shown: {e}");
            }
        }).detach();
    }

    fn close_chat(&mut self, cx: &mut Context<Self>) {
        self.close_thread();
        self.close_within();
        self.save_drafts();
        (self.quoting, self.editing, self.names) = (None, None, None);
        self.open = None;
        (self.held, self.kept, self.reading) = (None, None, None);
        self.messages.clear();
        self.rows = Rc::default();
        self.scroller.update(cx, |s, cx| s.reset(0, cx));
        self.engine.send(Command::Open(None));
    }

    fn open_chat(&mut self, rid: String, hit: Option<&Message>, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.messages = match hit {
            Some(m) => {
                let mut v = self.store.before(&rid, m.ts, 50).unwrap_or_default();
                v.extend(self.store.since(&rid, m.ts, AROUND).unwrap_or_default());
                v
            }
            None => self.store.latest(&rid, SCREEN).unwrap_or_default(),
        };
        self.around = hit.is_some();
        self.at_latest = hit.is_none_or(|m| self.messages.iter().filter(|x| x.ts >= m.ts).count() < AROUND);
        self.marked = hit.map(|m| m.id.clone().into());
        (self.asked_older, self.no_older, self.loading, self.error) = (false, false, None, None);
        self.rows = Rc::new(self.lines(&rid));
        let database = started.elapsed();
        let target = self.marked.as_ref().and_then(|id| self.rows.iter().position(|r| matches!(r, Row::Message { id: i, .. } | Row::Reply { id: i, .. } if i == id)));
        let count = self.rows.len();
        self.scroller.update(cx, |s, cx| {
            s.reset(count, cx);
            if let Some(ix) = target {
                s.scroll_to_item(ix.saturating_sub(3), cx); // a few lines above it, for context
            }
        });
        self.held = None;
        if self.open.as_ref() != Some(&rid) {
            self.close_thread();
            self.close_within();
            (self.quoting, self.editing, self.names, self.expected) = (None, None, None, None);
            self.save_drafts();
            self.engine.send(Command::Open(Some(rid.clone())));
            if let Some(room) = self.rooms.iter().find(|r| r.rid == rid) {
                self.kept = Some((rid.clone(), self.is_unread(room)));
                let (text, hint) = (self.drafts.get(&rid).cloned().unwrap_or_default(), format!("Message {}", room.display));
                self.open = Some(rid.clone());
                self.composer.update(cx, |c, cx| {
                    c.set_value(text, window, cx);
                    c.set_placeholder(hint, window, cx);
                });
            }
            self.group();
        }
        self.remove_pop_up(&rid, cx);
        self.open = Some(rid);
        self.focus_chat(window, cx);
        self.timing = Some(Timing { what: if hit.is_some() { "open-result" } else { "open-chat" }, started, database, work: started.elapsed() });
        cx.notify();
    }

    /// Reads the open chat again after a change, and replaces only the lines that differ.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(rid) = self.open.clone() else { return };
        self.messages = match self.messages.first() {
            Some(first) if self.around || self.messages.len() >= SCREEN => {
                self.store.since(&rid, first.ts, if self.at_latest { EVERYTHING } else { self.messages.len() })
            }
            _ => self.store.latest(&rid, SCREEN),
        }.unwrap_or_default();
        self.show(&rid, cx);
    }

    fn lines(&self, rid: &str) -> Vec<Row> {
        let coverage = self.store.room(rid).ok().flatten().and_then(|r| r.coverage);
        let outbox = if self.at_latest { self.store.outbox(rid).unwrap_or_default().into_iter().filter(|o| o.thread.is_none()).collect() } else { vec![] };
        rows::build(&self.messages, coverage, self.session.as_deref().unwrap_or(""), &outbox, Place::Chat)
    }

    fn show(&mut self, rid: &str, cx: &mut Context<Self>) {
        let new = self.lines(rid);
        if let Some((old, count)) = rows::difference(&self.rows, &new) {
            self.scroller.update(cx, |s, cx| {
                let hold = if s.is_following_tail() { None } else { rows::hold(&self.rows, &new, &old, s.logical_scroll_top()) };
                s.splice(old, count, cx);
                if let Some(top) = hold {
                    s.scroll_to_offset(top, cx);
                }
            });
            self.rows = Rc::new(new);
            cx.notify();
        }
    }

    /// Adds older messages from the database, or asks the server when it holds more than we do.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        let (Some(rid), Some(first)) = (self.open.clone(), self.messages.first()) else { return };
        let started = Instant::now();
        let mut older = self.store.before(&rid, first.ts + 1, SCREEN).unwrap_or_default();
        let database = started.elapsed();
        older.retain(|m| m.ts < first.ts || !self.messages.iter().take_while(|x| x.ts == m.ts).any(|x| x.id == m.id));
        if !older.is_empty() {
            older.append(&mut self.messages);
            self.messages = older;
            self.show(&rid, cx);
            self.timing = Some(Timing { what: "older", started, database, work: started.elapsed() });
            return;
        }
        let more = self.store.room(&rid).ok().flatten().and_then(|r| r.coverage).is_none_or(|c| c.has_older);
        if !more {
            self.no_older = true;
        } else if matches!(self.connection, Connection::Online) && !self.asked_older {
            self.asked_older = true;
            self.engine.send(Command::Older(rid));
        }
    }

    fn step_chat(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<usize> = self.items.iter().filter_map(|i| match i { Item::Chat(r) => Some(*r), _ => None }).collect();
        if order.is_empty() {
            return;
        }
        let at = order.iter().position(|r| Some(&self.rooms[*r].rid) == self.open.as_ref());
        let next = at.map_or(0, |i| (i as isize + by).clamp(0, order.len() as isize - 1) as usize);
        self.open_chat(self.rooms[order[next]].rid.clone(), None, window, cx);
        self.show_in_list();
    }

    /// Scrolls the chat list to the open chat.
    fn show_in_list(&self) {
        if let Some(line) = self.items.iter().position(|i| matches!(i, Item::Chat(r) if Some(&self.rooms[*r].rid) == self.open.as_ref())) {
            self.list_scroll.scroll_to_item(line, ScrollStrategy::Center);
        }
    }

    // ---- writing, reading and pop-ups

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        if self.is_editing(Place::Chat) {
            return;
        }
        let Some(rid) = self.open.clone() else { return };
        let text = self.composer.read(cx).value().to_string();
        self.keep_text(rid, text);
    }

    /// Unfinished text, kept under the id of its chat or thread.
    fn keep_text(&mut self, id: String, text: String) {
        if self.drafts.get(&id).map_or("", String::as_str) != text {
            self.unsaved.insert(id.clone());
            if text.is_empty() { self.drafts.remove(&id) } else { self.drafts.insert(id, text) };
        }
    }

    fn save_drafts(&mut self) {
        for rid in self.unsaved.drain() {
            let body = self.drafts.get(&rid).cloned().unwrap_or_default();
            self.engine.send(Command::Draft { rid, body });
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing(Place::Chat) {
            return self.save_edit(window, cx);
        }
        let Some(rid) = self.open.clone().filter(|_| !self.read_only) else { return };
        let body = self.composer.read(cx).value().to_string();
        let (empty, files) = (body.trim().is_empty(), self.has_files(&rid));
        if empty && files && self.quoting.is_some() {
            self.say("Write something to go with the quote.".into());
            return cx.notify();
        }
        if empty && !files || self.refuse_command(&body, cx) {
            return;
        }
        // A file can carry text but no quote, so that goes first as a message of its own.
        let quote = self.quoting.take().map(|m| m.id);
        if files && quote.is_none() {
            self.send_files(&rid, None, body);
        } else {
            self.engine.send(Command::Send { rid: rid.clone(), body, thread: None, quote });
            self.send_files(&rid, None, String::new());
        }
        self.composer.update(cx, |c, cx| c.set_value("", window, cx));
        self.keep_draft(cx);
        if self.at_latest {
            self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
        } else {
            self.open_chat(rid, None, window, cx);
        }
    }

    fn refuse_command(&mut self, body: &str, cx: &mut Context<Self>) -> bool {
        let refused = is_command(body);
        if refused {
            self.say("Commands that start with / don't work here yet. Put a space first to send it as text.".into());
            cx.notify();
        }
        refused
    }

    fn say(&mut self, what: String) {
        self.notice = Some((what.into(), Instant::now() + NOTICE));
    }

    /// Asks for the pictures on screen that are not stored yet, the newest first.
    fn want_pictures(&mut self, mut wanted: Vec<Wanted>, cx: &mut Context<Self>) {
        wanted.reverse();
        if wanted == self.asked {
            return;
        }
        self.asked = wanted.clone();
        self.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PASSING).await;
            this.update(cx, |this, _| this.engine.send(Command::Pictures(wanted))).ok();
        }));
    }

    fn follow(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let chat = match target {
            // Windows opens these, so only what is meant for a browser or a mail program gets there.
            Target::Link(l) => {
                let is = |s: &str| l.get(..s.len()).is_some_and(|x| x.eq_ignore_ascii_case(s));
                if is("mailto:") {
                    cx.open_url(l.split('?').next().unwrap_or(&l)); // only the address: more could attach files in some programs
                } else if is("http://") || is("https://") {
                    cx.open_url(&l);
                }
                return;
            }
            Target::User(name) => self.rooms.iter().find(|r| r.kind == RoomKind::Direct && r.name == name),
            Target::Channel(name) => self.rooms.iter().find(|r| r.kind != RoomKind::Direct && r.name == name),
        };
        if let Some(rid) = chat.map(|r| r.rid.clone()) {
            self.open_chat(rid, None, window, cx);
            self.show_in_list();
        }
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Open(target) => self.follow(target, window, cx),
            Act::Jump(id) => match self.store.message(&id).ok().flatten() {
                Some(m) => {
                    self.go_to(m.rid.clone(), Some(m.clone()), window, cx);
                    if let Some(thread) = m.thread {
                        self.open_thread(thread, window, cx);
                    }
                }
                None => self.say("That message is not stored on this PC yet.".into()),
            },
            Act::Thread(id) => self.open_thread(id.into(), window, cx),
            Act::Quote(id) => {
                if self.is_editing(Place::Chat) {
                    self.stop_editing(window, cx);
                }
                self.quoting = self.store.message(&id).ok().flatten();
                self.focus_chat(window, cx);
                cx.notify();
            }
            Act::Edit(id, place) => self.edit(&id, place, window, cx),
            Act::Delete(id) => {
                self.deleting = self.store.message(&id).ok().flatten();
                self.focus.focus(window, cx);
                cx.notify();
            }
            Act::Pick(id) => self.pick(id.into(), window, cx),
            Act::React { id, emoji, on } => self.engine.send(Command::React { id: id.into(), emoji, on }),
            Act::View(file) => {
                self.viewing = Some(file);
                self.focus.focus(window, cx);
                cx.notify();
            }
            Act::Download(file) => self.engine.send(Command::Download { path: file.path, name: file.name, folder: files::downloads() }),
            Act::ShowInFolder(file) => cx.reveal_path(&file),
            Act::Retry(id) => self.engine.send(Command::Retry(id.into())),
            Act::Discard(id) => self.engine.send(Command::Discard(id.into())),
            Act::UnreadFrom(id) => if let Some(rid) = self.open.clone() { self.mark_unread(rid, Some(id.into()), cx) },
        }
    }

    fn mark_unread(&mut self, rid: String, from: Option<String>, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if self.open.as_ref() == Some(&rid) {
            (self.held, self.kept) = (Some(rid.clone()), Some((rid.clone(), true)));
        }
        self.engine.send(Command::Unread { rid, from });
        cx.notify();
    }

    /// The newest messages of an unread chat are in view, in the window in front.
    fn looking(&self, cx: &App) -> Option<String> {
        let rid = self.open.as_ref().filter(|rid| self.held.as_ref() != Some(rid))?;
        let new = self.rooms.iter().any(|r| &r.rid == rid && (r.unread > 0 || r.mentions > 0 || r.alert));
        let seen = self.active && self.at_latest && !self.scroller.read(cx).is_scrolled_up();
        (new && seen && !self.read_only && matches!(self.connection, Connection::Online)).then(|| rid.clone())
    }

    fn notice_reading(&mut self, cx: &mut Context<Self>) {
        let now = self.looking(cx);
        if self.reading.as_ref().map(|(rid, _)| rid) == now.as_ref() {
            return;
        }
        self.reading = now.map(|rid| (rid, cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOOKED_AT).await;
            this.update(cx, |this, cx| {
                if let Some(rid) = this.looking(cx) {
                    this.remove_pop_up(&rid, cx);
                    this.engine.send(Command::Read(rid));
                }
                this.reading = None;
            }).ok();
        })));
    }

    /// Takes away the chat's pop-up, on screen and in Windows' list.
    fn remove_pop_up(&mut self, rid: &str, cx: &mut Context<Self>) {
        if self.popped.remove(rid) {
            cx.dismiss_system_notification(rid).detach();
        }
    }

    fn pop_up(&mut self, n: Notification, cx: &mut Context<Self>) {
        if self.active && self.open.as_ref() == Some(&n.rid) {
            return;
        }
        let n = match self.pop_up_limit.next(Instant::now()) {
            Show::This => n,
            Show::Many => Notification { rid: popups::MANY.into(), title: "More new messages".into(), text: "Several chats have new messages.".into() },
            Show::Nothing => return,
        };
        // Tests read this file instead of filling the screen with pop-ups.
        if let Some(file) = std::env::var_os("RO_POPUPS") {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
                let _ = writeln!(f, "{} | {} | {}", n.rid, n.title, n.text);
            }
            return;
        }
        self.popped.insert(n.rid.clone());
        cx.show_system_notification(SystemNotification { tag: n.rid.into(), title: n.title.into(), body: n.text.into(), actions: vec![] });
        let window = self.window;
        cx.defer(move |cx| { window.update(cx, |_, window, _| window.request_attention()).ok(); });
    }

    // ---- search

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value().to_string();
        let serial = self.search_serial.fetch_add(1, Ordering::Relaxed) + 1;
        let wanted = fold(typed.trim());
        if wanted.is_empty() {
            self.found = None;
            return cx.notify();
        }
        let started = Instant::now();
        let fits = |r: &&Room| {
            let name = fold(&format!("{} {}", r.display, r.name));
            wanted.split_whitespace().all(|w| name.contains(w))
        };
        let chats: Vec<Room> = self.rooms.iter().filter(fits).take(8).cloned().collect();
        let hidden: Vec<Room> = self.hidden.iter().filter(fits).take(5).cloned().collect();
        self.ask_for_people(typed.clone(), cx);
        let (store, current) = (self.search_store.clone(), self.search_serial.clone());
        cx.spawn(async move |this, cx| {
            let query = typed.clone();
            let result = cx.background_executor().spawn(async move {
                let store = store.lock().unwrap();
                // Another letter was typed while this one waited.
                (current.load(Ordering::Relaxed) == serial).then(|| {
                    let t = Instant::now();
                    let hits = store.search(&query, 100).unwrap_or_default();
                    (hits, t.elapsed())
                })
            }).await;
            let Some((hits, database)) = result else { return };
            this.update(cx, |this, cx| {
                if this.search_serial.load(Ordering::Relaxed) != serial {
                    return;
                }
                let mut found = Vec::new();
                for (title, chats) in [("Chats", chats), ("Hidden chats", hidden)] {
                    if !chats.is_empty() {
                        found.push(Found::Title(title.into()));
                        found.extend(chats.into_iter().map(Found::Chat));
                    }
                }
                found.extend(this.strangers(&typed));
                found.push(Found::Title(match hits.len() {
                    0 => "No stored messages match".into(),
                    100.. => "Messages (newest 100)".into(),
                    _ => "Messages".into(),
                }));
                found.extend(hits.into_iter().map(|h| {
                    let (line, marks) = snippet(&h.message.all_text(), &typed);
                    let place = match h.kind { RoomKind::Direct => h.room.clone(), _ => format!("#{}", h.room) };
                    Found::Message { line: line.into(), marks, about: format!("{} in {place}", h.message.sender).into(), time: short(h.message.ts).into(), hit: Box::new(h) }
                }));
                this.chosen = found.iter().position(|f| !matches!(f, Found::Title(_))).unwrap_or(0);
                this.found = Some(found);
                this.found_scroll.scroll_to_item(0, ScrollStrategy::Top);
                this.timing = Some(Timing { what: "search", started, database, work: started.elapsed() });
                cx.notify();
            }).ok();
        }).detach();
    }

    /// Typing goes to the message box from here on, if there is one.
    fn focus_chat(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only || self.open.is_none() {
            self.focus.focus(window, cx);
        } else {
            self.composer.update(cx, |c, cx| c.focus(window, cx));
        }
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.viewing.take().is_some() {
            self.focus_chat(window, cx);
            return cx.notify();
        }
        // One thing at a time, the innermost first.
        if self.names.take().is_some() {
            return cx.notify();
        }
        if self.deleting.is_none() && self.picker.is_none() && self.found.is_none() && self.stop_editing(window, cx) {
            return;
        }
        if self.deleting.take().is_some() || self.picker.take().is_some() || self.found.is_none() && (self.quoting.take().is_some() || self.close_within() || self.close_thread()) {
            self.focus_chat(window, cx);
            return cx.notify();
        }
        self.search_serial.fetch_add(1, Ordering::Relaxed);
        self.search.update(cx, |f, cx| f.set_value("", window, cx));
        self.found = None;
        self.show_in_list();
        self.focus_chat(window, cx);
        cx.notify();
    }

    fn step_result(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(found) = &self.found else { return };
        let mut i = self.chosen as isize + by;
        while found.get(i.max(0) as usize).is_some_and(|f| matches!(f, Found::Title(_))) && i > 0 {
            i += by;
        }
        if i > 0 && (i as usize) < found.len() {
            self.chosen = i as usize;
            self.found_scroll.scroll_to_item(self.chosen, ScrollStrategy::Center);
            cx.notify();
        }
    }

    fn open_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.found.as_ref().and_then(|f| f.get(self.chosen)) else { return };
        match found {
            Found::Title(_) => {}
            Found::Person(p) => {
                self.engine.send(Command::Direct(p.username.clone()));
                self.close_search(window, cx);
            }
            Found::Chat(r) => {
                let rid = r.rid.clone();
                self.close_search(window, cx);
                self.go_to(rid, None, window, cx);
                self.show_in_list();
            }
            // The results stay, so the next one is one key away.
            Found::Message { hit, .. } => {
                let m = hit.message.clone();
                self.go_to(m.rid.clone(), Some(m), window, cx);
            }
        }
    }

    // ---- drawing

    fn dot(&self, r: &Room, cx: &App) -> AnyElement {
        let t = cx.theme();
        if r.kind != RoomKind::Direct {
            return div().w(px(14.)).flex_none().text_center().text_color(t.muted_foreground).child(if r.kind == RoomKind::Channel { "#" } else { "◆" }).into_any_element();
        }
        let status = r.other_uid.as_ref().and_then(|u| self.statuses.get(u)).copied().unwrap_or_default();
        let dot = div().size(px(9.)).rounded_full();
        div().w(px(14.)).flex_none().flex().justify_center().child(match status {
            Status::Online => dot.bg(t.success),
            Status::Away => dot.bg(t.warning),
            Status::Busy => dot.bg(t.danger),
            Status::Offline => dot.border_1().border_color(t.muted_foreground),
        }).into_any_element()
    }

    fn draw_item(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        match &self.items[i] {
            Item::Title(title) => div().h(px(30.)).px_3().pt_2().text_xs().font_semibold().text_color(t.muted_foreground).child(*title).into_any_element(),
            Item::Chat(r) => {
                let r = &self.rooms[*r];
                let (selected, unread) = (self.open.as_ref() == Some(&r.rid), r.unread > 0 || r.alert);
                let rid = r.rid.clone();
                let (row_id, over) = (SharedString::from(format!("chat-{}", r.name)), if selected { t.list_active } else { t.list_hover });
                let hide = (!self.read_only).then(|| {
                    let rid = r.rid.clone();
                    // To the left of the number of unread messages, over the end of a long name.
                    div().absolute().right_full().top(px(-13.)).mr_1().rounded_md().bg(t.sidebar).invisible().group_hover(row_id.clone(), |d| d.visible())
                        .child(div().rounded_md().bg(over).child(Button::new("hide").ghost().with_size(px(20.)).size(px(26.)).icon(IconName::EyeOff).tooltip("Hide this chat")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.hide(rid.clone(), window, cx);
                            }))))
                });
                let row = h_flex().id(row_id.clone()).group(row_id).role(Role::Button).aria_label(r.display.clone())
                    .h(px(30.)).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
                    .when(selected, |d| d.bg(t.list_active)).when(!selected, |d| d.hover(|d| d.bg(t.list_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_chat(rid.clone(), None, window, cx)))
                    .child(self.dot(r, cx))
                    .child(div().flex_1().min_w_0().truncate().when(unread, |d| d.font_semibold()).child(r.display.clone()))
                    .child(div().flex_none().relative().children(hide).when(r.unread > 0, |d| d.child(div().px_1p5().rounded_full().text_xs().text_color(t.primary_foreground)
                        .bg(if r.mentions > 0 { t.danger } else { t.primary }).child(r.unread.to_string()))));
                let (this, rid, marked) = (cx.weak_entity(), r.rid.clone(), r.unread > 0 || r.alert);
                div().w_full().px_2().child(row.test_support().context_menu(move |menu, _, _| {
                    let (mark, hide, rid, other) = (this.clone(), this.clone(), rid.clone(), rid.clone());
                    menu.item(PopupMenuItem::new(if marked { "Mark as read" } else { "Mark as unread" }).on_click(move |_, _, cx| {
                        let rid = rid.clone();
                        mark.update(cx, |this, cx| if marked { this.engine.send(Command::Read(rid)) } else { this.mark_unread(rid, None, cx) }).ok();
                    })).item(PopupMenuItem::new("Hide").on_click(move |_, window, cx| {
                        hide.update(cx, |this, cx| this.hide(other.clone(), window, cx)).ok();
                    }))
                })).into_any_element()
            }
        }
    }

    fn draw_found(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let Some(f) = self.found.as_ref().and_then(|f| f.get(i)) else { return div().into_any_element() };
        if let Found::Title(title) = f {
            return div().h(px(48.)).px_3().pt(px(26.)).text_xs().font_semibold().text_color(t.muted_foreground).child(title.clone()).into_any_element();
        }
        let row = h_flex().id(("found", i)).h(px(48.)).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
            .when(i == self.chosen, |d| d.bg(t.list_active)).when(i != self.chosen, |d| d.hover(|d| d.bg(t.list_hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.chosen = i;
                this.open_chosen(window, cx);
            }));
        let row = match f {
            Found::Person(p) => row.child(div().w(px(14.)).flex_none().text_center().text_color(t.muted_foreground).child("+")).child(v_flex().flex_1().min_w_0()
                .child(div().truncate().child(p.name.clone())).child(div().text_xs().text_color(t.muted_foreground).truncate().child(p.username.clone()))),
            Found::Chat(r) => row.child(self.dot(r, cx)).child(div().flex_1().min_w_0().truncate().child(r.display.clone())),
            Found::Message { line, marks, about, time, .. } => {
                let mark = HighlightStyle { font_weight: Some(FontWeight::BOLD), background_color: Some(t.warning.opacity(themes::FOUND)), ..Default::default() };
                row.child(v_flex().flex_1().min_w_0()
                    .child(h_flex().gap_2().text_xs().text_color(t.muted_foreground).child(div().flex_1().min_w_0().truncate().child(about.clone())).child(time.clone()))
                    .child(div().truncate().child(StyledText::new(line.clone()).with_highlights(marks.iter().map(|r| (r.clone(), mark))))))
            }
            Found::Title(_) => row,
        };
        div().w_full().px_2().child(row.test_support()).into_any_element()
    }

    fn draw_side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (muted, border, side) = (t.muted_foreground, t.sidebar_border, t.sidebar);
        let list = match &self.found {
            Some(f) => uniform_list("found", f.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.draw_found(i, cx)).collect::<Vec<_>>()))
                .track_scroll(&self.found_scroll),
            None => uniform_list("chats", self.items.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.draw_item(i, cx)).collect::<Vec<_>>()))
                .track_scroll(&self.list_scroll),
        };
        let (done, total) = self.progress;
        v_flex().w(px(300.)).flex_none().h_full().border_r_1().border_color(border).bg(side)
            .child(div().key_context("ChatSearch").p_2().child(Input::new(&self.search).id("search").small().cleanable(true).aria_label("Search").prefix(Icon::new(IconName::Search).small().text_color(muted))))
            .children(self.draw_connection(cx))
            .child(list.flex_1().min_h_0().pb_2())
            .child(h_flex().flex_none().px_3().py_1().gap_2().border_t_1().border_color(border).text_xs().text_color(muted)
                .child(div().flex_1().min_w_0().truncate().child(if done < total { format!("Storing recent history: {done} of {total} chats") } else { self.session.clone().unwrap_or_default().to_string() }))
                .child(themes::button(&self.themes))
                .children((!self.leaving).then(actions::button)) // the question needs the room
                .child(Button::new("log-out").ghost().xsmall().label(if self.leaving { "Delete stored messages and log out?" } else { "Log out" })
                    .on_click(cx.listener(|this, _, window, cx| this.log_out(window, cx)))))
    }

    fn draw_connection(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = cx.theme();
        let (text, stopped): (SharedString, bool) = match &self.connection {
            Connection::Online => return None,
            Connection::Connecting => ("Connecting…".into(), false),
            Connection::Offline { until } => (match until.saturating_duration_since(Instant::now()).as_secs() {
                0 => "Offline. Connecting…".to_owned(),
                s => format!("Offline. Trying again in {s} s."),
            }.into(), false),
            Connection::Stopped(why) => (why.clone(), true),
        };
        Some(h_flex().mx_2().mb_1().px_2().py_1().gap_2().rounded_md().text_xs().bg(t.warning.opacity(0.18)).child(div().flex_1().min_w_0().child(text))
            .when(stopped, |d| d.child(Button::new("resume").xsmall().label("Try again").on_click(cx.listener(|this, _, _, cx| {
                this.engine.send(Command::Resume);
                cx.notify();
            })))))
    }

    fn tools(&self, place: Place, cx: &mut Context<Self>) -> Tools {
        let this = cx.weak_entity();
        let act: OnAct = Rc::new(move |act, window, cx| { this.update(cx, |this, cx| this.act(act, window, cx)).ok(); });
        Tools { act, me: self.session.clone().unwrap_or_default(), files: self.files.clone(), pictures: self.pictures.clone(), place }
    }

    fn draw_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        let tools = self.tools(Place::Chat, cx);
        let t = cx.theme();
        let (muted, border, over) = (t.muted_foreground, t.border, t.link.opacity(0.08));
        let note: Option<SharedString> = match (&self.notice, &self.error, self.loading) {
            (Some((n, _)), ..) => Some(n.clone()),
            (None, Some(e), _) => Some(e.clone()),
            (None, None, Some(until)) => Some(match until.saturating_duration_since(Instant::now()).as_secs() {
                0 => "Loading…".into(),
                s => format!("Loading in {s} s, to go easy on the server").into(),
            }),
            _ => None,
        };
        let Some(room) = self.open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid)) else {
            return v_flex().size_full().items_center().justify_center().gap_2().text_color(muted).child("Pick a chat on the left, or press Ctrl+K to search.")
                .children(note.map(|n| div().text_sm().child(n))).into_any_element();
        };
        let (rows, marked) = (self.rows.clone(), self.marked.clone());
        v_flex().size_full().min_w_0().drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(over))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| this.drop_files(Place::Chat, files, window, cx)))
            .child(h_flex().flex_none().h(px(44.)).px_5().gap_2().border_b_1().border_color(border)
                .child(self.dot(room, cx)).child(div().font_semibold().truncate().child(room.display.clone()))
                .child(div().flex_1()).children(note.map(|n| div().text_xs().text_color(muted).child(n)))
                .child(Button::new("find").ghost().small().icon(IconName::Search).tooltip("Search in this chat (Ctrl+F)").on_click(cx.listener(|this, _, window, cx| this.find_in_chat(window, cx)))))
            .children(self.draw_within(room, cx))
            .child(div().flex_1().min_h_0().child(
                MessageScroller::new("messages", self.scroller.clone(), move |i, _, cx| match rows.get(i) {
                    Some(row) => rows::draw(row, matches!((row, &marked), (Row::Message { id, .. } | Row::Reply { id, .. }, Some(m)) if id == m), &tools, cx),
                    None => div().into_any_element(),
                }).with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))))
            .when(!self.at_latest, |d| d.child(h_flex().flex_none().justify_center().py_1().child(Button::new("newest").small().label("Show newest messages")
                .on_click(cx.listener(|this, _, window, cx| if let Some(rid) = this.open.clone() { this.open_chat(rid, None, window, cx) })))))
            .child(if self.read_only {
                div().flex_none().px_5().py_2().border_t_1().border_color(border).text_xs().text_color(muted).child("Read-only. Nothing is sent, and no chat is marked as read.").into_any_element()
            } else {
                self.draw_compose(Place::Chat, Textarea::new(&self.composer).accessibility_id("compose").aria_label("Message"), cx).into_any_element()
            })
            .into_any_element()
    }

    fn draw_picture(&self, file: &File, cx: &mut Context<Self>) -> impl IntoElement {
        let light = hsla(0., 0., 1., 0.85);
        let mut files = self.files.borrow_mut();
        let (large, note) = match files.look(&file.path) {
            Look::Here(p) => (Some(p), None),
            Look::Coming => (None, Some("Loading…".into())),
            Look::Failed(why) => (None, Some(why)),
        };
        // The small one stands in for it until then.
        let shown = large.or_else(|| match file.picture.as_ref().map(|p| files.look(&p.path)) { Some(Look::Here(p)) => Some(p), _ => None });
        let (saved, close) = (file.clone(), cx.listener(|this, _: &ClickEvent, _, cx| { this.viewing = None; cx.notify(); }));
        v_flex().id("picture-large").test_support().absolute().inset_0().occlude().bg(hsla(0., 0., 0., 0.88)).text_color(light).on_click(close)
            .child(h_flex().flex_none().h(px(44.)).px_5().gap_3().child(div().font_semibold().truncate().child(file.name.clone()))
                .children(note.map(|n: SharedString| div().text_xs().child(n))).child(div().flex_1())
                .child(Button::new("save-picture").small().label("Save to Downloads").on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); this.act(Act::Download(saved.clone()), window, cx) })))
                .child(div().text_xs().child("Esc closes")))
            .child(div().flex_1().min_h_0().p_4().flex().items_center().justify_center()
                .children(shown.map(|p| img(p).image_cache(&self.pictures).object_fit(ObjectFit::ScaleDown).size_full())))
    }

    fn draw_login(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let field = |name: &'static str, state: &Entity<InputState>| v_flex().gap_1().child(div().text_sm().child(name)).child(Input::new(state).id(name).aria_label(name));
        div().size_full().flex().items_center().justify_center().bg(t.background).text_color(t.foreground).child(
            v_flex().w(px(340.)).gap_3()
                .child(div().text_xl().font_semibold().child("RocketOxide"))
                .child(field("Server", &self.login.server)).child(field("Username", &self.login.user)).child(field("Password", &self.login.password))
                .when(self.login.code_needed, |d| d.child(field("Code", &self.login.code)))
                .children(self.login.error.clone().map(|e| div().text_sm().text_color(t.danger).child(e)))
                .child(Button::new("log-in").primary().label(if self.login.busy { "Logging in…" } else { "Log in" }).disabled(self.login.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.log_in(window, cx))))
                .child(div().text_xs().text_color(t.muted_foreground).child("This version only connects to the test server on this PC.")),
        ).child(self.themes.clone()).into_any_element()
    }
}

impl Render for ChatWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawing = Instant::now();
        if self.session.is_none() {
            return self.draw_login(cx);
        }
        if !self.no_older && !self.asked_older && !self.messages.is_empty() && self.scroller.read(cx).logical_scroll_top().item_ix < 10 {
            let this = cx.weak_entity();
            window.defer(cx, move |_, cx| { this.update(cx, |this, cx| this.load_older(cx)).ok(); });
        }
        self.notice_reading(cx);
        self.files.borrow_mut().wanted.clear();
        let t = cx.theme();
        let root = h_flex().size_full().items_start().bg(t.background).text_color(t.foreground).key_context("Chats").track_focus(&self.focus);
        self.listed(root, cx)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| this.search.update(cx, |f, cx| f.focus(window, cx))))
            .on_action(cx.listener(|this, _: &within::FindInChat, window, cx| this.find_in_chat(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSearch, window, cx| this.close_search(window, cx)))
            .on_action(cx.listener(|this, _: &NextResult, _, cx| this.step_result(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousResult, _, cx| this.step_result(-1, cx)))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| this.step_chat(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChat, window, cx| this.step_chat(-1, window, cx)))
            .on_action(cx.listener(|this, _: &MarkUnread, _, cx| if let Some(rid) = this.open.clone() { this.mark_unread(rid, None, cx) }))
            .child(self.draw_side(cx))
            .when(self.thread.is_none() || Self::beside(window), |d| d.child(div().flex_1().h_full().min_w_0().child(self.draw_chat(cx))))
            .children(self.thread.as_ref().map(|t| self.draw_thread(t, window, cx)))
            .children(self.viewing.as_ref().map(|f| self.draw_picture(f, cx)))
            .children(self.picker.as_ref().map(|p| self.draw_picker(p, cx)))
            .children(self.deleting.as_ref().map(|m| self.draw_delete(m, cx)))
            .child(self.themes.clone())
            .child(self.actions.clone())
            // By now every picture on screen has been looked for.
            .child({
                let (files, this) = (self.files.clone(), cx.weak_entity());
                canvas(|_, _, _| (), move |_, _, _, cx| {
                    let wanted = std::mem::take(&mut files.borrow_mut().wanted);
                    cx.defer(move |cx| { this.update(cx, |this, cx| this.want_pictures(wanted, cx)).ok(); });
                }).absolute().size_0()
            })
            // Painted last, so everything else is done by then.
            .children(self.timing.take().or_else(|| self.actions.update(cx, |a, _| a.timing.take())).map(|mut t| canvas(|_, _, _| (), move |_, _, _, _| {
                t.work += drawing.elapsed();
                t.write();
            }).absolute().size_0()))
            .into_any_element()
    }
}

pub fn clear_pop_ups(cx: &mut App) {
    if std::env::var_os("RO_POPUPS").is_some() {
        return; // a test, which shows none
    }
    // Outside of any update, like everything that asks Windows.
    cx.spawn(async move |_| if let Err(e) = popups::clear() {
        eprintln!("old pop-ups were not removed: {e}");
    }).detach();
}

/// Lets a test say whether the window is in front: it is while the file RO_ACTIVE names exists.
fn pretend_active() -> Option<bool> {
    if cfg!(feature = "driver") { std::env::var_os("RO_ACTIVE").map(|f| std::path::Path::new(&f).exists()) } else { None }
}

/// "/invite someone" and the like. Other clients act on these, and sending them as text could embarrass someone.
fn is_command(body: &str) -> bool {
    let Some(rest) = body.strip_prefix('/') else { return false };
    let word = rest.split_whitespace().next().unwrap_or("");
    !rest.starts_with(char::is_whitespace) && !word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn commands_are_told_from_text() {
        assert!(is_command("/invite @bo") && is_command("/me") && is_command("/leave\nnow"));
        assert!(!is_command(" /invite @bo") && !is_command("/usr/bin is full") && !is_command("/ or not") && !is_command("a /b"));
    }
}
