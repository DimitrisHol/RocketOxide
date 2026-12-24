//! The one window: login, chat list, messages, writing and search.

use crate::actions;
use crate::avatars;
use crate::banners;
use crate::content::{self, Tools};
use crate::files::{self, Files, Look};
use crate::format::{short, snippet};
use crate::icons::icon;
use crate::looks;
use crate::popups::{self, PopUp, Show};
use crate::rows::{self, Act, OnAct, Place, Row};
use crate::settings::Settings;
use crate::taskbar;
use crate::themes;
use crate::titlebar;
use crate::zoom::{self, unit};
use gpui_kit::base::TextSelection;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{popover::Popover, switch::Switch};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{VirtualListScrollHandle, h_flex, tooltip::Tooltip, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use raw_window_handle::RawWindowHandle;
use rocketoxide_core::alerts::Preferences;
use rocketoxide_core::engine::{Command, Event, Handle, TRIAL_OVER};
use rocketoxide_core::files::{Attachment, Progress, Wanted};
use rocketoxide_core::markup::Target;
use rocketoxide_core::model::{Card, File, Message, Notification, Person, Rights, Role as ChatRole, RoomKind, Roster, Status};
use rocketoxide_core::store::{Hit, Room, Store, fold};
use rocketoxide_core::vault::Vault;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

mod about;
mod alerts;
mod arts;
mod drag;
mod forward;
mod gifs;
mod home;
mod kept;
mod list;
mod listed;
mod members;
mod menu;
mod options;
mod panes;
mod parts;
mod picker;
mod search;
mod sending;
mod thread;
mod typing;
mod within;
mod writing;

pub use list::{ByType, ToggleList, UnreadFirst};
pub use options::ShowSettings;
pub use panes::{ClosePane, LeftPane, RightPane, Split};
pub use members::ShowMembers;
pub use picker::ShowEmoji;
use parts::What;
pub use about::DescribeChat;
pub use alerts::{ChatAlerts, MuteChat};
pub use within::{FindInChat, Newer, Older};
pub use gifs::{LeftGif, RightGif};
pub use writing::{Down, Take, Up};

actions!(rocketoxide, [FocusSearch, CloseSearch, NextResult, PreviousResult, NextChat, PreviousChat, MarkUnread, Minimize]);

pub fn keys() -> Vec<KeyBinding> {
    let mut keys = vec![
        KeyBinding::new("ctrl-k", FocusSearch, None),
        KeyBinding::new("alt-down", NextChat, None),
        KeyBinding::new("alt-up", PreviousChat, None),
        KeyBinding::new("alt-u", MarkUnread, None),
        KeyBinding::new("ctrl-m", Minimize, None),
        KeyBinding::new("escape", CloseSearch, Some("Chats")),
        KeyBinding::new("down", NextResult, Some("ChatSearch > Input")),
        KeyBinding::new("up", PreviousResult, Some("ChatSearch > Input")),
        KeyBinding::new("down", NextResult, Some("ForwardSearch > Input")),
        KeyBinding::new("up", PreviousResult, Some("ForwardSearch > Input")),
    ];
    keys.extend(writing::keys());
    keys.extend(gifs::keys());
    keys.extend(within::keys());
    keys.extend(members::keys());
    keys.extend(options::keys());
    keys.extend(panes::keys());
    keys.extend(list::keys());
    keys.extend(picker::keys());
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
/// The setting that says which groups of the chat list are folded.
const FOLDED: &str = "folded_groups";
/// How strong the names of chats with nothing new are, so that the others stand out.
const READ: f32 = 0.75;
/// The statuses the user can choose.
const STATUSES: [(Status, &str); 4] = [(Status::Online, "Online"), (Status::Away, "Away"), (Status::Busy, "Busy"), (Status::Offline, "Offline")];

pub struct Problem(pub SharedString);

impl Render for Problem {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        titlebar::framed(div().size_full().flex().items_center().justify_center().child(self.0.clone()), window, cx)
    }
}

/// Until then a start or a new connection goes without a word. The bar would push the chat list down and up again, just when
/// someone wants to click in it.
const PATIENT: Duration = Duration::from_secs(3);

enum Connection {
    Connecting { since: Instant },
    Online,
    Offline { until: Instant },
    Stopped(SharedString),
}

enum Item {
    Title { name: &'static str, folded: bool, unread: i64, mentions: bool, new: bool },
    Chat(usize),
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
    /// The user's own id on the server.
    me: String,
    connection: Connection,
    login: Login,
    rooms: Vec<Room>,
    /// The addresses of the server: the one logged in to, and the one it calls itself.
    own: Rc<Vec<String>>,
    hidden: Vec<Room>,
    typing: Vec<typing::Typing>,
    items: Vec<Item>,
    statuses: HashMap<String, Status>,
    /// By chat, for as long as the window is open.
    members: HashMap<String, members::Members>,
    /// Pinned or starred messages, by chat.
    kept: HashMap<String, kept::Kept>,
    progress: (usize, usize),
    list_scroll: UniformListScrollHandle,

    /// What is on screen beside the list, from left to right. Never empty.
    panes: Vec<panes::Pane>,
    /// The active one.
    at: usize,
    parts: parts::Parts,
    /// There is no room for all of them, so only the active one shows.
    narrow: bool,
    /// The chat list was hidden by the user.
    list_hidden: bool,
    picker: Option<picker::Picker>,
    /// Where the emoji button of each message box was last drawn, by the box.
    smileys: Rc<RefCell<HashMap<EntityId, Bounds<Pixels>>>>,
    forwarding: Option<forward::Forwarding>,
    page: Option<options::Page>,
    tab: options::Tab,
    menu: Option<menu::Menu>,
    /// The chat the open menu is about.
    menu_chat: Option<String>,
    /// The open menu was made before it was known what the user may do.
    unsure: Option<(menu::Subject, Point<Pixels>)>,
    /// What the server allows, once it was asked.
    rights: Option<Rights>,
    /// The box with the topic and the announcement of a chat.
    about: Option<about::About>,
    alerting: Option<alerts::Alerting>,
    /// What the user has set for all chats.
    preferences: Preferences,
    /// Those to be marked in messages.
    words: Rc<[String]>,
    /// The user is asked whether to really give up a role: in which chat, and which one.
    leaving_role: Option<(String, ChatRole)>,
    /// Where the chat that is being dragged would land.
    target: Option<drag::Target>,
    /// The user is asked whether to really delete it.
    deleting: Option<Message>,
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
    /// The pictures last asked for.
    asked: Vec<Wanted>,
    /// New ones on screen, and the short wait before asking for them, so that scrolling past doesn't ask.
    passing: Vec<Wanted>,
    asking: Option<Task<()>>,
    /// After that wait everything is drawn again, to see which pictures are still there.
    counting: bool,
    /// Whether the server has a /giphy, once it has said.
    giphy: Option<bool>,
    /// A picture shown large, over everything else.
    viewing: Option<File>,

    search: Entity<InputState>,
    /// The search lies over the window.
    searching: bool,
    search_store: Arc<Mutex<Store>>,
    search_serial: Arc<AtomicU64>,
    /// Kept after going to a message, so that the next one is near.
    found: Option<Vec<search::Found>>,
    chosen: usize,
    found_scroll: VirtualListScrollHandle,
    /// When the user last wrote in a chat.
    wrote: HashMap<String, i64>,
    /// The chat picked with the keyboard on the page that shows while none is open.
    home_at: Option<String>,
    home_scroll: ScrollHandle,

    drafts: HashMap<String, String>,
    unsaved: HashSet<String>,
    notice: Option<(SharedString, Instant)>,

    read_only: bool,
    /// The address of the server this trial is for.
    trial: Option<String>,
    /// This window is the one in front.
    active: bool,
    /// Chats with a pop-up that may still be on screen.
    /// The pop-ups by chat, each with its number. One that is still being made has nothing else yet.
    popped: HashMap<String, (u64, Option<PopUp>)>,
    pop_up_clicks: UnboundedSender<String>,
    pop_up_limit: popups::Limit,
    pop_up_number: u64,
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
        let trial = Settings::get("trial", cx).map(str::to_owned);
        let server = store.meta("server").ok().flatten().or(trial.clone()).unwrap_or_default();
        let user = store.meta("username").ok().flatten().unwrap_or_default();
        let login = Login {
            server: cx.new(|cx| InputState::new(window, cx).placeholder("https://chat.example.com").default_value(server)),
            user: cx.new(|cx| InputState::new(window, cx).default_value(user)),
            password: cx.new(|cx| InputState::new(window, cx).masked(true)),
            code: cx.new(|cx| InputState::new(window, cx)),
            code_needed: false, busy: false, error: None,
        };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search chats and messages"));
        let handle = window.window_handle();
        let this = cx.weak_entity();
        let (pop_up_clicks, mut clicked) = unbounded_channel::<String>();
        cx.spawn(async move |_, cx| while let Some(rid) = clicked.recv().await {
            handle.update(cx, |_, window, cx| {
                if pretend_active().is_none() {
                    window.activate_window();
                }
                this.update(cx, |this, cx| if this.session.is_some() && rid != popups::MANY && rid != popups::TEST { this.open_chat(rid, None, window, cx) }).ok();
            }).ok();
        }).detach();
        let mut subscriptions = vec![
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
                InputEvent::PressEnter { secondary, shift } => this.open_chosen(*secondary || *shift, window, cx),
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
        let first = panes::Pane::new(window, cx);
        let pictures = cx.new(|_| files::Kept::default());
        let preferences = store.preferences().unwrap_or_default();
        Self {
            engine, store, session: None, me: String::new(), connection: Connection::Connecting { since: Instant::now() }, login, rooms: vec![], own: Rc::default(), hidden: vec![], typing: vec![], items: vec![], statuses: HashMap::new(), members: HashMap::new(), kept: HashMap::new(), progress: (0, 0),
            list_scroll: UniformListScrollHandle::new(), panes: vec![first], at: 0, parts: parts::all(&pictures, cx), narrow: false, list_hidden: false, search,
            picker: None, smileys: Rc::default(), forwarding: None, page: None, tab: Default::default(), menu: None, menu_chat: None, unsure: None, rights: None, about: None, alerting: None, words: preferences.words.clone().into(), preferences, leaving_role: None, target: None, deleting: None, attached: HashMap::new(), uploads: vec![], last_upload: 0, finding: None, expected: None, files: Rc::new(RefCell::new(files)), pictures, asked: vec![], passing: vec![], asking: None, counting: false, giphy: None, viewing: None,
            search_store: Arc::new(Mutex::new(search_store)), search_serial: Arc::default(), found: None, chosen: 0,
            found_scroll: VirtualListScrollHandle::new(), searching: false, wrote: HashMap::new(), home_at: None, home_scroll: ScrollHandle::new(), drafts: HashMap::new(), unsaved: HashSet::new(), notice: None, read_only, trial,
            active: pretend_active().unwrap_or(window.is_window_active()), popped: HashMap::new(), pop_up_clicks, pop_up_limit: popups::Limit::default(), pop_up_number: 0, count: 0, window: handle, leaving: false, focus: cx.focus_handle(), themes: cx.new(|cx| themes::Picker::new(window, cx)), actions: cx.new(|cx| actions::List::new(window, cx)), timing: None, _subscriptions: subscriptions,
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
                let empty = |f: &Entity<InputState>| f.read(cx).value().is_empty();
                let field = if l.code_needed { &l.code } else if empty(&l.server) { &l.server } else if empty(&l.user) { &l.user } else { &l.password };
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
                    if this.forget_typing() || over || this.panes.iter().any(|p| p.loading.is_some()) || matches!(this.connection, Connection::Offline { .. } | Connection::Connecting { .. }) {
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
            Event::LoggedIn { username, uid, .. } => {
                self.session = Some(username.into());
                self.me = uid;
                self.drafts = self.store.drafts().unwrap_or_default().into_iter().collect();
                (self.login.busy, self.login.error, self.login.code_needed) = (false, None, false);
                self.take_keyboard(cx);
            }
            Event::LoggedOut { reason, code_needed } => {
                self.session = None;
                self.login.busy = false;
                self.login.code_needed = code_needed;
                self.login.error = reason.map(Into::into);
                self.panes.truncate(1);
                self.at = 0;
                self.close_chat(0, cx);
                (self.searching, self.found) = (false, None);
                self.drafts.clear();
                self.unsaved.clear();
                self.popped.clear();
                self.files.borrow_mut().forget();
                avatars::forget(cx);
                self.pictures.update(cx, |p, cx| p.clear(cx));
                (self.viewing, self.picker, self.deleting, self.finding, self.expected) = (None, None, None, None, None);
                self.forwarding = None;
                (self.menu, self.unsure, self.rights, self.about, self.leaving_role) = (None, None, None, None, None);
                (self.page, self.alerting, self.preferences, self.words) = (None, None, Preferences::default(), Rc::default());
                self.attached.clear();
                self.uploads.clear();
                self.giphy = None;
                self.panes[0].gifs = None;
                clear_pop_ups(cx);
                self.take_keyboard(cx);
                self.statuses.clear();
                self.members.clear();
                self.kept.clear();
            }
            Event::Connecting => if !matches!(self.connection, Connection::Connecting { .. }) { self.connection = Connection::Connecting { since: Instant::now() } },
            Event::Online => {
                self.connection = Connection::Online;
                self.files.borrow_mut().try_again();
                self.asked.clear();
            }
            Event::Offline { retry_in } => {
                self.connection = Connection::Offline { until: Instant::now() + retry_in };
                self.typing.clear();
                self.panes.iter_mut().for_each(|p| p.loading = None);
            }
            Event::Stopped(why) => {
                self.connection = Connection::Stopped(why.into());
                self.panes.iter_mut().for_each(|p| p.loading = None);
            }
            Event::Rooms => {
                self.load_rooms(cx);
                self.open_expected(cx);
            }
            Event::People => self.more_people(cx),
            Event::Giphy(has) => self.giphy_known(has, cx),
            Event::Gifs { rid, words, result } => self.gifs_came(&rid, &words, result),
            Event::GifSent { rid, thread, words, result } => {
                let (window, this) = (self.window, cx.weak_entity());
                cx.defer(move |cx| {
                    window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.gif_sent(&rid, thread.as_deref(), &words, result, window, cx)).ok()).ok();
                });
            }
            Event::Members { rid, result } => self.members_came(rid, result),
            Event::Kept { rid, result } => self.kept_came(rid, result),
            Event::Changed(m) => self.kept_changed(&m),
            Event::Deleted(id) => self.kept_gone(&id),
            Event::Unlisted(rid) => self.kept_stale(rid),
            Event::Remembered(m) => self.remembered(m.id, cx),
            Event::Role { rid, uid, role, on } => self.role_changed(&rid, uid, role, on),
            Event::RolesChanged(rid) => self.roles_changed(rid),
            Event::Preferences => self.preferences_came(cx),
            Event::Rights(rights) => {
                self.rights = Some(rights);
                self.menu_again(cx);
            }
            Event::Upload { key, state, .. } => self.upload_changed(key, state),
            Event::Direct(rid) => {
                self.expected = Some((rid, None));
                self.open_expected(cx);
            }
            Event::Messages(rid) => if let Some(i) = self.pane_with(&rid) {
                self.panes[i].asked_older = false;
                self.reload(i, cx);
                self.look_again(i, cx);
                self.reload_thread(i, cx);
            },
            Event::Statuses(list) => self.statuses.extend(list),
            Event::Typing { rid, thread, who, on } => self.someone_types(rid, thread, who, on),
            Event::Notification(n) => self.pop_up(n, cx),
            Event::Picture { id, error } => self.files.borrow_mut().arrived(id, error),
            Event::Avatar(who) => avatars::changed(&who, cx),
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
            Event::Loading { rid, wait } => if let Some(i) = self.pane_with(&rid) {
                self.panes[i].loading = Some(Instant::now() + wait);
            },
            Event::Loaded { rid, error } => if let Some(i) = self.pane_with(&rid) {
                let p = &mut self.panes[i];
                p.loading = None;
                p.no_older |= error.is_some();
                p.error = error.map(Into::into);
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
        let missing = if server.trim().is_empty() {
            Some("Enter the address of your server.")
        } else {
            (user.trim().is_empty() || password.is_empty()).then_some("Enter your username and password.")
        };
        if let Some(missing) = missing {
            self.login.error = Some(missing.into());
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
        self.own = Rc::new(["server", "site"].into_iter().filter_map(|key| self.store.meta(key).ok().flatten()).collect());
        self.wrote = self.session.as_ref().and_then(|me| self.store.wrote(me).ok()).unwrap_or_default();
        for i in (0..self.panes.len()).rev() {
            if self.panes[i].open.as_ref().is_some_and(|rid| !self.rooms.iter().any(|r| &r.rid == rid)) {
                self.close_chat(i, cx);
            }
        }
        self.group(cx);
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
        if let Some(i) = self.pane_with(&rid) {
            self.close_chat(i, cx);
            self.focus_chat(window, cx);
        }
        self.say(format!("{name} is hidden until someone writes there. Ctrl+K finds it."));
        self.engine.send(Command::Hide(rid));
        cx.notify();
    }

    fn group(&mut self, cx: &App) {
        self.items.clear();
        for (name, chats) in list::groups(&self.rooms, list::by_type(cx), list::unread_first(cx)) {
            let folded = name.is_some_and(|name| folded(cx).any(|f| f == name));
            if let Some(name) = name {
                let rooms = || chats.iter().map(|i| &self.rooms[*i]);
                self.items.push(Item::Title { name, folded, unread: rooms().map(Room::loud).sum(), mentions: rooms().any(|r| r.mentions > 0 && r.count() > 0), new: rooms().any(Room::stands_out) });
            }
            if !folded {
                self.items.extend(chats.into_iter().map(Item::Chat));
            }
        }
    }

    /// Folds a group of the chat list, or opens it again. It stays that way.
    fn fold(&mut self, name: &'static str, cx: &mut Context<Self>) {
        let mut names: Vec<String> = folded(cx).filter(|f| *f != name).map(str::to_owned).collect();
        if !folded(cx).any(|f| f == name) {
            names.push(name.to_owned());
        }
        Settings::set(FOLDED, &names.join(","), cx);
        self.group(cx);
        cx.notify();
    }

    /// The number of unread messages, in the window's title and on its taskbar button.
    fn show_count(&mut self, cx: &mut Context<Self>) {
        let count = if self.session.is_some() { self.rooms.iter().map(Room::loud).sum() } else { 0 };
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

    fn step_chat(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        // One that is open on the other side is passed over.
        let free = |r: &usize| self.pane_with(&self.rooms[*r].rid).is_none_or(|i| i == self.at);
        let order: Vec<usize> = self.items.iter().filter_map(|i| match i { Item::Chat(r) => Some(*r), _ => None }).filter(free).collect();
        if order.is_empty() {
            return;
        }
        let at = order.iter().position(|r| Some(&self.rooms[*r].rid) == self.here().open.as_ref());
        let next = at.map_or(0, |i| (i as isize + by).clamp(0, order.len() as isize - 1) as usize);
        self.open_chat(self.rooms[order[next]].rid.clone(), None, window, cx);
        self.show_in_list();
    }

    /// Scrolls the chat list to the open chat.
    fn show_in_list(&self) {
        if let Some(line) = self.items.iter().position(|i| matches!(i, Item::Chat(r) if Some(&self.rooms[*r].rid) == self.here().open.as_ref())) {
            self.list_scroll.scroll_to_item(line, ScrollStrategy::Center);
        }
    }

    // ---- writing, reading and pop-ups

    fn keep_draft(&mut self, i: usize, cx: &mut Context<Self>) {
        let p = &self.panes[i];
        if p.is_editing(Place::Chat) {
            return;
        }
        let Some(rid) = p.open.clone() else { return };
        let text = p.composer.read(cx).value().to_string();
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
        if self.here().is_editing(Place::Chat) {
            return self.save_edit(window, cx);
        }
        let Some(rid) = self.here().open.clone().filter(|_| !self.read_only) else { return };
        let body = self.here().composer.read(cx).value().to_string();
        if self.enter_gifs(Place::Chat, &body, cx) {
            return;
        }
        let body = arts::drawn(&body).unwrap_or(body);
        let (empty, files) = (body.trim().is_empty(), self.has_files(&rid));
        if empty && files && self.here().quoting.is_some() {
            self.say("Write something to go with the quote.".into());
            return cx.notify();
        }
        if empty && !files || self.refuse_command(&body, cx) {
            return;
        }
        // A file can carry text but no quote, so that goes first as a message of its own.
        let quote = self.here_mut().quoting.take().map(|m| m.id);
        if files && quote.is_none() {
            self.send_files(&rid, None, body);
        } else {
            self.engine.send(Command::Send { rid: rid.clone(), body, thread: None, quote });
            self.send_files(&rid, None, String::new());
        }
        self.here().composer.update(cx, |c, cx| c.set_value("", window, cx));
        self.keep_draft(self.at, cx);
        if self.here().at_latest {
            self.here().scroller.update(cx, |s, cx| s.scroll_to_end(cx));
        } else {
            self.open_chat(rid, None, window, cx);
        }
    }

    fn refuse_command(&mut self, body: &str, cx: &mut Context<Self>) -> bool {
        let refused = is_command(body);
        if refused {
            self.say("Of the commands that start with /, only /shrug, /tableflip and the like work here. Put a space first to send it as text.".into());
            cx.notify();
        }
        refused
    }

    fn say(&mut self, what: String) {
        self.notice = Some((what.into(), Instant::now() + NOTICE));
    }

    /// Asks for the pictures that are on screen and not on this PC, once they have been there for a moment.
    fn want_pictures(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<_> = self.files.borrow().wanted.iter().rev().cloned().collect();
        if std::mem::take(&mut self.counting) {
            if wanted != self.asked {
                self.asked = wanted.clone();
                self.engine.send(Command::Pictures(wanted));
            }
        } else if wanted.iter().any(|w| !self.asked.contains(w)) && wanted != self.passing {
            self.passing = wanted;
            self.asking = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PASSING).await;
                this.update(cx, |this, cx| {
                    this.files.borrow_mut().wanted.clear();
                    this.passing.clear();
                    this.counting = true;
                    cx.notify();
                }).ok();
            }));
        }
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
                if self.here().is_editing(Place::Chat) {
                    self.stop_editing(window, cx);
                }
                self.here_mut().quoting = self.store.message(&id).ok().flatten();
                self.focus_chat(window, cx);
                cx.notify();
            }
            Act::Menu { id, place, at } => self.message_menu(&id, place, at, window, cx),
            Act::Edit(id, place) => self.edit(&id, place, window, cx),
            Act::Delete(id) => {
                self.deleting = self.store.message(&id).ok().flatten();
                self.focus.focus(window, cx);
                cx.notify();
            }
            Act::Pick(id) => self.pick(id.into(), window, cx),
            Act::Forward(id) => self.forward(&id, window, cx),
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
            Act::UnreadFrom(id) => if let Some(rid) = self.here().open.clone() { self.mark_unread(rid, Some(id.into()), cx) },
        }
    }

    fn mark_unread(&mut self, rid: String, from: Option<String>, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(i) = self.pane_with(&rid) {
            self.panes[i].held = Some(rid.clone());
        }
        self.engine.send(Command::Unread { rid, from });
        cx.notify();
    }

    /// Takes away the chat's pop-up, on screen and in Windows' list.
    fn remove_pop_up(&mut self, rid: &str, cx: &mut Context<Self>) {
        if let Some((_, old)) = self.popped.remove(rid) {
            hide_pop_up(rid, old, cx);
        }
    }

    fn pop_up(&mut self, n: Notification, cx: &mut Context<Self>) {
        // During a trial the official client is there for these.
        if self.in_view(&n.rid) || self.trial.is_some() {
            return;
        }
        let n = match self.pop_up_limit.next(Instant::now()) {
            Show::This => n,
            Show::Many => Notification { rid: popups::MANY.into(), title: "More new messages".into(), text: "Several chats have new messages.".into(), from: None },
            Show::Nothing => return,
        };
        self.make_pop_up(n, cx);
        if std::env::var_os("RO_POPUPS").is_none() {
            let window = self.window;
            cx.defer(move |cx| { window.update(cx, |_, window, _| window.request_attention()).ok(); });
        }
    }

    fn make_pop_up(&mut self, n: Notification, cx: &mut Context<Self>) {
        // Tests read this file instead of filling the screen with pop-ups.
        let test = std::env::var_os("RO_POPUPS");
        if let Some(mut f) = test.as_ref().and_then(|file| std::fs::OpenOptions::new().create(true).append(true).open(file).ok()) {
            let _ = writeln!(f, "{} | {} | {}", n.rid, n.title, n.text);
        }
        self.pop_up_number += 1;
        let number = self.pop_up_number;
        if let Some((_, old)) = self.popped.insert(n.rid.clone(), (number, None)) {
            hide_pop_up(&n.rid, old, cx);
        }
        let (vault, icon, svg, design) = (avatars::vault(cx), looks::drawing(cx), cx.svg_renderer(), banners::next(n.rid == popups::TEST, cx));
        let (from, clicks) = (n.from.clone(), self.pop_up_clicks.clone());
        cx.spawn(async move |this, cx| {
            let made = cx.background_executor().spawn(async move { pop_up_picture(number, &from?, &vault?, &icon?, &svg) }).await;
            let (file, picture) = made.map_or((None, None), |(file, picture)| (file, Some(picture)));
            let wanted = |this: &Self| this.popped.get(&n.rid).is_some_and(|(at, _)| *at == number);
            // Read by now, or there is a newer one.
            if test.is_some() || !this.read_with(cx, |this, _| wanted(this)).unwrap_or(false) {
                return drop(PopUp::pretend(file));
            }
            let clicked = || { let (clicks, rid) = (clicks.clone(), n.rid.clone()); move || { clicks.send(rid.clone()).ok(); } };
            let ours = design != banners::DESIGNS[0].0;
            // One to try needs no place in the list.
            let quiet = this.read_with(cx, |this, _| this.silent(&n.rid)).unwrap_or(false);
            let shown = if ours && n.rid == popups::TEST { Ok(PopUp::pretend(file)) } else { PopUp::show(&n.rid, &n.title, &n.text, file, ours, quiet, clicked()) };
            if ours && popups::allowed() {
                if !quiet {
                    popups::sound();
                }
                let new = banners::New { tag: n.rid.clone(), design, title: n.title.clone().into(), text: n.text.clone().into(), picture, clicked: Box::new(clicked()) };
                cx.update(|cx| banners::show(new, cx));
            }
            let shown = shown.inspect_err(|e| eprintln!("a pop-up was not shown: {e}")).ok();
            this.update(cx, |this, cx| match this.popped.get_mut(&n.rid).filter(|(at, _)| *at == number) {
                Some((_, place)) => *place = shown,
                None => hide_pop_up(&n.rid, shown, cx),
            }).ok();
        }).detach();
    }

    /// Typing goes to the message box from here on, if there is one.
    fn focus_chat(&self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.here();
        if self.read_only || p.open.is_none() {
            self.focus.focus(window, cx);
        } else if p.has_panel() && !self.beside(window) {
            self.focus.focus(window, cx); // that covers the chat
        } else if p.thread.is_some() && !self.beside(window) {
            self.focus_thread(window, cx); // it covers the chat
        } else {
            p.composer.update(cx, |c, cx| c.focus(window, cx));
        }
    }

    /// Esc: one thing at a time, the innermost first.
    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            return;
        }
        if self.searching {
            return self.end_search(window, cx);
        }
        if self.forwarding.take().is_some() || self.close_settings(cx) || self.viewing.take().is_some() || self.about.take().is_some() || self.alerting.take().is_some() || self.leaving_role.take().is_some() {
            self.focus_chat(window, cx);
            return cx.notify();
        }
        if self.close_picker(window, cx) {
            return;
        }
        if self.here_mut().names.take().is_some() || self.close_gifs(cx) {
            return cx.notify();
        }
        if self.deleting.is_none() && self.stop_editing(window, cx) {
            return;
        }
        let _ = self.deleting.take().is_some() || self.here_mut().quoting.take().is_some() || self.close_within() || self.close_thread() || self.close_members() || self.close_kept();
        self.focus_chat(window, cx);
        cx.notify();
    }

    // ---- drawing

    fn dot(&self, r: &Room, cx: &App) -> AnyElement {
        let status = r.other_uid.as_ref().and_then(|u| self.statuses.get(u)).copied().unwrap_or_default();
        avatars::chat(r, status, cx)
    }

    fn draw_item(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        match &self.items[i] {
            Item::Title { name, folded, unread, mentions, new } => {
                let name = *name;
                h_flex().id(name).role(Role::Button).aria_label(name).h(unit(30.)).w_full().px_3().pt_1().gap_2().text_xs().font_semibold().text_color(t.muted_foreground)
                    .cursor_pointer().hover(|d| d.text_color(t.foreground)).on_click(cx.listener(move |this, _, _, cx| this.fold(name, cx)))
                    .child(Icon::new(if *folded { IconName::ChevronRight } else { IconName::ChevronDown }).small())
                    .child(div().flex_1().child(name))
                    // Its chats are out of sight, so this says for them that something is new.
                    .when(*folded, |d| d.children(news(*new, *unread, *mentions, cx).map(|n| div().px_2().child(n))))
                    .test_support().into_any_element()
            }
            Item::Chat(r) => self.chat_row(&self.rooms[*r], false, cx),
        }
    }

    /// A chat in the list, or on the page that shows while none is open.
    fn chat_row(&self, r: &Room, home: bool, cx: &mut Context<Self>) -> AnyElement {
        let (shown, unread) = (self.pane_with(&r.rid), r.stands_out());
        let selected = if home { self.home_at.as_ref() == Some(&r.rid) } else { shown == Some(self.at) };
        let rid = r.rid.clone();
        // A muted chat says it quietly.
        let news = news(r.is_new(), r.count(), r.mentions > 0, cx).map(|n| div().flex_none().when(r.alerts.muted && r.mentions == 0, |d| d.opacity(0.45)).child(n).into_any_element());
        let t = cx.theme();
        let row = h_flex().id(SharedString::from(format!("{}-{}", if home { "home" } else { "chat" }, r.name))).role(Role::Button).aria_label(r.display.clone())
            .h(unit(30.)).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
            .when(selected, |d| d.bg(t.list_active)).when(!selected, |d| d.when(shown.is_some(), |d| d.bg(t.list_active.opacity(0.5))).hover(|d| d.bg(t.list_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.click_chat(rid.clone(), e.modifiers(), window, cx)))
            .child(self.dot(r, cx))
            .child(div().flex_1().min_w_0().truncate().map(|d| if unread { d.font_semibold() } else { d.opacity(READ) }).child(r.display.clone()))
            .when(r.alerts.muted, |d| d.child(div().id("muted").aria_label("Muted").flex_none().child(icon("bell-off").size(unit(13.)).text_color(t.muted_foreground)).test_support()))
            .map(|d| if home { d.children(news) } else { d.group(list::LINE).child(self.line_end(r, news, cx)) });
        let rid = r.rid.clone();
        let row = self.draggable(row, r).on_drop(cx.listener({
            let rid = rid.clone();
            move |this, d: &drag::Dragged, window, cx| this.dropped_on_row(d, &rid, window, cx)
        }));
        let row = row.on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, window, cx| this.chat_menu(&rid, e.position, window, cx)));
        div().w_full().px_2().child(row.test_support()).into_any_element()
    }

    fn draw_side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (muted, border, side) = (t.muted_foreground, t.sidebar_border, t.sidebar);
        let list = uniform_list("chats", self.items.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.draw_item(i, cx)).collect::<Vec<_>>()))
            .track_scroll(&self.list_scroll);
        let (done, total) = self.progress;
        v_flex().id("chat-list").size_full().border_r_1().border_color(border).bg(side)
            .child(h_flex().p_2().gap_1().child(div().flex_1().min_w_0().child(self.search_button(cx))).child(self.list_options(cx)))
            .children(self.draw_connection(cx))
            .child(list.flex_1().min_h_0().pb_2())
            .child(div().flex_none().px_2().pt_1().border_t_1().border_color(border).child(h_flex().gap_1()
                .child(div().flex_1().min_w_0().child(self.draw_profile(cx)))
                .child(Button::new("settings").ghost().small().icon(icon("settings")).tooltip("Settings (Ctrl+,)").accessibility_label("Settings").on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx))))))
            .child(h_flex().flex_none().px_3().pb_1().gap_2().text_xs().text_color(muted)
                .child(div().flex_1().min_w_0().truncate().when(done < total && !self.leaving, |d| d.child(format!("Stored {done} of {total}"))))
                .child(themes::button(&self.themes))
                .children((!self.leaving).then(actions::button)) // the question needs the room
                .child(Button::new("log-out").ghost().xsmall().label(if self.leaving { "Delete stored messages and log out?" } else { "Log out" })
                    .on_click(cx.listener(|this, _, window, cx| this.log_out(window, cx)))))
    }

    /// The user's photo, name and status. A click on it sets another status.
    fn draw_profile(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let username = self.session.clone().unwrap_or_default();
        let name = self.store.name_of(&username).ok().flatten().unwrap_or_else(|| username.to_string());
        let status = self.statuses.get(&self.me).copied().unwrap_or_default();
        let word = STATUSES.iter().find(|(s, _)| *s == status).map_or("", |(_, word)| word);
        let row = h_flex().w_full().gap_2().text_sm()
            .child(avatars::person(&username, &name, 24., cx))
            .child(avatars::dot(status, cx))
            .child(div().min_w_0().truncate().child(name.clone()))
            .child(div().flex_none().text_xs().text_color(t.muted_foreground).child(word));
        let label = format!("{name}, {word}");
        if self.read_only {
            return div().id("profile").aria_label(label).px_1().py_1().child(row).test_support().into_any_element();
        }
        let this = cx.weak_entity();
        Button::new("profile").ghost().w_full().h(unit(32.)).px_1().accessibility_label(label).child(row)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                STATUSES.iter().fold(menu, |menu, &(choice, word)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::element(move |_, cx| h_flex().id(word).gap_2().child(avatars::dot(choice, cx)).child(word).test_support())
                        .checked(choice == status)
                        .on_click(move |_, _, cx| { this.update(cx, |this, _| this.engine.send(Command::SetStatus(choice))).ok(); }))
                })
            }).into_any_element()
    }

    fn draw_connection(&self, cx: &mut Context<Self>) -> Option<Div> {
        let t = cx.theme();
        let (text, stopped): (SharedString, bool) = match &self.connection {
            Connection::Online => return None,
            Connection::Connecting { since } if since.elapsed() < PATIENT => return None,
            Connection::Connecting { .. } => ("Connecting…".into(), false),
            Connection::Offline { until } => (match until.saturating_duration_since(Instant::now()).as_secs() {
                0 => "Offline. Connecting…".to_owned(),
                s => format!("Offline. Trying again in {s} s."),
            }.into(), false),
            Connection::Stopped(why) => (why.clone(), why.as_ref() != TRIAL_OVER),
        };
        Some(h_flex().mx_2().mb_1().px_2().py_1().gap_2().rounded_md().text_xs().bg(t.warning.opacity(0.18)).child(div().flex_1().min_w_0().child(text))
            .when(stopped, |d| d.child(Button::new("resume").xsmall().label("Try again").on_click(cx.listener(|this, _, _, cx| {
                this.engine.send(Command::Resume);
                cx.notify();
            })))))
    }

    fn tools(&self, i: usize, place: Place, cx: &mut Context<Self>) -> Tools {
        let this = cx.weak_entity();
        let act: OnAct = Rc::new(move |act, window, cx| {
            this.update(cx, |this, cx| {
                this.go_to_pane(i, window, cx);
                this.act(act, window, cx);
            }).ok();
        });
        let stars = self.panes[i].open.as_ref().is_some_and(|rid| self.stars(rid));
        let chat = self.panes[i].open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid)).map(Room::path).unwrap_or_default();
        Tools { act, me: self.session.clone().unwrap_or_default(), words: self.words.clone(), uid: self.me.clone().into(), stars, files: self.files.clone(), pictures: self.pictures.clone(), place, chat: chat.into(), forwards: !self.read_only, previews: options::previews(cx), own: self.own.clone(), animate: self.active }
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
            .child(h_flex().flex_none().h(unit(44.)).px_5().gap_3().child(div().font_semibold().truncate().child(file.name.clone()))
                .children(note.map(|n: SharedString| div().text_xs().child(n))).child(div().flex_1())
                .child(Button::new("save-picture").small().label("Save to Downloads").on_click(cx.listener(move |this, _, window, cx| { cx.stop_propagation(); this.act(Act::Download(saved.clone()), window, cx) })))
                .child(div().text_xs().child("Esc closes")))
            .child(div().flex_1().min_h_0().p_4().flex().items_center().justify_center()
                .children(shown.map(|p| img(ImageSource::Resource(p)).image_cache(&self.pictures).object_fit(ObjectFit::ScaleDown).size_full())))
    }

    fn draw_login(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let field = |name: &'static str, state: &Entity<InputState>| v_flex().gap_1().child(div().text_sm().child(name)).child(Input::new(state).id(name).aria_label(name));
        div().size_full().flex().items_center().justify_center().bg(t.background).text_color(t.foreground).child(
            v_flex().w(unit(340.)).gap_3()
                .child(div().text_xl().font_semibold().child("RocketOxide"))
                .child(field("Server", &self.login.server)).child(field("Username", &self.login.user)).child(field("Password", &self.login.password))
                .when(self.login.code_needed, |d| d.child(field("Code", &self.login.code)))
                .children(self.login.error.clone().map(|e| div().text_sm().text_color(t.danger).child(e)))
                .child(Button::new("log-in").primary().label(if self.login.busy { "Logging in…" } else { "Log in" }).disabled(self.login.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.log_in(window, cx))))
                .children(self.trial.as_ref().map(|server| div().text_xs().text_color(t.muted_foreground)
                    .child(format!("A trial with {server}. It only reads, and it leaves the server by itself after 5 minutes.")))),
        ).child(self.themes.clone()).into_any_element()
    }
}

impl Render for ChatWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.draw_page(window, cx);
        titlebar::framed(page, window, cx)
    }
}

impl ChatWindow {
    /// Everything under the title bar.
    fn draw_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let drawing = Instant::now();
        if self.session.is_none() {
            return self.draw_login(cx);
        }
        self.follow_keyboard(window, cx);
        self.leave_covered(window, cx);
        let older: Vec<usize> = (0..self.panes.len()).filter(|i| self.wants_older(*i, cx)).collect();
        for i in older {
            let this = cx.weak_entity();
            window.defer(cx, move |_, cx| { this.update(cx, |this, cx| this.load_older(i, cx)).ok(); });
        }
        self.notice_reading(cx);
        self.look_for_edited();
        let t = cx.theme();
        let root = h_flex().size_full().items_start().bg(t.background).text_color(t.foreground).key_context("Chats").track_focus(&self.focus);
        self.listed(root, cx)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| if this.searching { this.end_search(window, cx) } else { this.go_to_search(window, cx) }))
            .on_action(cx.listener(|this, _: &within::FindInChat, window, cx| this.find_in_chat(window, cx)))
            .on_action(cx.listener(|this, _: &ShowEmoji, window, cx| this.toggle_emoji(window, cx)))
            .on_action(cx.listener(|this, _: &members::ShowMembers, window, cx| this.show_members(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSearch, window, cx| this.close_search(window, cx)))
            .on_action(cx.listener(|this, _: &NextResult, _, cx| this.step_result(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousResult, _, cx| this.step_result(-1, cx)))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| this.step_chat(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChat, window, cx| this.step_chat(-1, window, cx)))
            .on_action(cx.listener(|this, _: &MarkUnread, _, cx| if let Some(rid) = this.here().open.clone() { this.mark_unread(rid, None, cx) }))
            .on_key_down(cx.listener(|this, e, window, cx| this.typed_nowhere(e, window, cx)))
            .children(self.list_shown().then(|| self.part(What::List, StyleRefinement::default().w(unit(list::WIDTH)).flex_none().h_full())).flatten())
            .child(v_flex().flex_1().h_full().min_w_0()
                // Without the list, this is the only place that says so.
                .children(self.draw_connection(cx).filter(|_| !self.list_shown()).map(|d| div().id("connection").flex_none().pt_2().child(d).test_support()))
                .child(h_flex().flex_1().w_full().min_h_0().items_start().children((0..self.panes.len()).filter(|i| self.on_screen(*i))
                    .map(|i| div().flex_1().h_full().min_w_0().child(self.draw_pane(i, window, cx))).collect::<Vec<_>>())))
            .children(self.viewing.as_ref().map(|f| self.draw_picture(f, cx)))
            .children(self.picker.as_ref().map(|p| self.draw_picker(p, window, cx)))
            .children(self.forwarding.as_ref().map(|f| self.draw_forward(f, cx)))
            .children(self.page.as_ref().map(|p| self.draw_settings(p, cx)))
            .children(self.deleting.as_ref().map(|m| self.draw_delete(m, cx)))
            .children(self.about.as_ref().and_then(|a| self.draw_about(a, cx)))
            .children(self.alerting.as_ref().and_then(|a| self.draw_alerts(a, cx)))
            .children(self.leaving_role.as_ref().map(|(rid, role)| self.draw_leave_role(rid, *role, cx)))
            .children(self.draw_menu())
            .children(self.searching.then(|| self.draw_search(window, cx)))
            .child(self.themes.clone())
            .child(self.actions.clone())
            .child(self.after_drawing(cx))
            // By now everything on screen has its place.
            .child({
                let this = cx.weak_entity();
                canvas(|_, _, _| (), move |_, _, _, cx| cx.defer(move |cx| { this.update(cx, |this, cx| this.show_edited(cx)).ok(); })).absolute().size_0()
            })
            // Painted last, so everything else is done by then.
            .children(self.timing.take().or_else(|| self.actions.update(cx, |a, _| a.timing.take())).map(|mut t| canvas(|_, _, _| (), move |_, _, _, _| {
                t.work += drawing.elapsed();
                t.write();
            }).absolute().size_0()))
            .into_any_element()
    }
}

/// Ctrl+M works wherever the keyboard is, the login page included.
pub fn minimize_on_key(window: &Window, cx: &mut App) {
    let window = window.window_handle();
    cx.on_action(move |_: &Minimize, cx: &mut App| cx.defer(move |cx| { window.update(cx, |_, window, _| window.minimize_window()).ok(); }));
}

pub fn clear_pop_ups(cx: &mut App) {
    banners::clear(cx);
    let _ = std::fs::remove_dir_all(popups::folder(&crate::data_folder())); // only their pictures
    if std::env::var_os("RO_POPUPS").or_else(|| std::env::var_os("RO_DATA")).is_some() {
        return; // a test, and Windows has one list for all copies of the app
    }
    // Outside of any update, like everything that asks Windows.
    cx.spawn(async move |_| if let Err(e) = popups::clear() {
        eprintln!("old pop-ups were not removed: {e}");
    }).detach();
}

fn hide_pop_up(rid: &str, old: Option<PopUp>, cx: &mut App) {
    banners::hide(rid, cx);
    // Outside of any update, like everything that asks Windows.
    cx.spawn(async move |_| if let Some(Err(e)) = old.map(PopUp::hide) {
        eprintln!("a pop-up was not removed: {e}");
    }).detach();
}

/// The picture for a message of `from`: for a window, and as a file of its own, because Windows may still show the one before.
fn pop_up_picture(number: u64, from: &(String, String), vault: &Vault, icon: &[u8], svg: &SvgRenderer) -> Option<(Option<PathBuf>, Arc<RenderImage>)> {
    let photo = avatars::stored(vault, &from.0, popups::SIDE);
    let (mut picture, folder) = (popups::picture(photo, &from.1, std::str::from_utf8(icon).ok()?, svg)?, popups::folder(vault.folder()));
    let file = folder.join(format!("{number}.png"));
    let saved = std::fs::create_dir_all(&folder).is_ok() && picture.save(&file).is_ok();
    picture.pixels_mut().for_each(|p| p.0.swap(0, 2)); // the toolkit draws BGRA
    Some((saved.then_some(file), Arc::new(RenderImage::new(vec![image::Frame::new(picture)]))))
}

/// Lets a test say whether the window is in front: it is while the file RO_ACTIVE names exists.
fn pretend_active() -> Option<bool> {
    if cfg!(feature = "driver") { std::env::var_os("RO_ACTIVE").map(|f| std::path::Path::new(&f).exists()) } else { None }
}

fn folded(cx: &App) -> impl Iterator<Item = &str> {
    Settings::get(FOLDED, cx).unwrap_or("").split(',').filter(|n| !n.is_empty())
}

/// A number of unread messages.
fn count(unread: i64, mentioned: bool, cx: &App) -> Div {
    let t = cx.theme();
    div().px_1p5().rounded_full().text_xs().text_color(t.primary_foreground).bg(if mentioned { t.danger } else { t.primary }).child(unread.to_string())
}

/// "/invite someone" and the like. Other clients act on these, and sending them as text could embarrass someone.
fn is_command(body: &str) -> bool {
    let Some(rest) = body.strip_prefix('/') else { return false };
    let word = rest.split_whitespace().next().unwrap_or("");
    !rest.starts_with(char::is_whitespace) && !word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
}

/// That a chat has something new: how much, or a dot where the server doesn't count, as in most channels.
fn news(new: bool, unread: i64, mentioned: bool, cx: &App) -> Option<AnyElement> {
    match unread {
        1.. => Some(count(unread, mentioned, cx).into_any_element()),
        _ => new.then(|| div().id("new-messages").aria_label("New messages").flex_none().mr_1().size(unit(8.)).rounded_full().bg(cx.theme().link).test_support().into_any_element()),
    }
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
