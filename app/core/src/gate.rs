//! The one door everything we ask of the server goes through. It exists to protect the server:
//! only listed calls, few per minute, two at a time, and a full stop when the server struggles.

use crate::model::Role;
use rand::Rng;
use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

/// Everything the app is able to ask. There is no way to send anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Call {
    Login,
    Logout,
    Subscriptions,
    Rooms,
    Presence,
    /// The user's own status.
    SetStatus,
    /// A chat's messages, asked for the way the official client does. The server counts these per login and
    /// for 10 seconds, and not per network address for a minute like its other calls.
    History,
    Thread,
    /// Who is in a public chat, or in a private one.
    ChannelMembers,
    GroupMembers,
    /// The same for who has a role there.
    ChannelRoles,
    GroupRoles,
    /// Gives a role in a chat, or takes it away.
    Role { role: Role, on: bool, private: bool },
    Topic { private: bool },
    Announcement { private: bool },
    /// The user's own account, for the roles they have on the whole server.
    Me,
    /// Which roles may do what.
    Permissions,
    Message,
    Settings,
    React,
    Delete,
    /// Puts a hidden chat back in the list.
    Show,
    Favourite,
    /// The notification settings of one chat.
    Alerts,
    /// The user's own settings for everything.
    Prefer,
    PinnedMessages,
    StarredMessages,
    Pin,
    Unpin,
    Star,
    Unstar,
    /// A picture or a file. It is not part of the API and has a lane of its own, see `files.rs`.
    File,
    /// The two steps of sending a file: its bytes, then the message that shows it. They share a third lane.
    Media,
    MediaConfirm,
    /// A profile photo. Not part of the API either, see `avatars.rs`.
    Avatar,
    /// The commands the server has for what starts with a slash.
    Commands,
    /// The GIFs a command offers, and sending the one chosen. Both have the same path.
    GifSearch,
    GifSend,
}

impl Call {
    pub fn path(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Logout => "logout",
            Self::Subscriptions => "subscriptions.get",
            Self::Rooms => "rooms.get",
            Self::Presence => "users.presence",
            Self::SetStatus => "users.setStatus",
            Self::History => "method.call/loadHistory",
            Self::Thread => "chat.getThreadMessages",
            Self::ChannelMembers => "channels.members",
            Self::GroupMembers => "groups.members",
            Self::ChannelRoles => "channels.roles",
            Self::GroupRoles => "groups.roles",
            Self::Role { role, on, private } => match (role, on, private) {
                (Role::Owner, true, false) => "channels.addOwner",
                (Role::Owner, false, false) => "channels.removeOwner",
                (Role::Owner, true, true) => "groups.addOwner",
                (Role::Owner, false, true) => "groups.removeOwner",
                (Role::Moderator, true, false) => "channels.addModerator",
                (Role::Moderator, false, false) => "channels.removeModerator",
                (Role::Moderator, true, true) => "groups.addModerator",
                (Role::Moderator, false, true) => "groups.removeModerator",
                (Role::Leader, true, false) => "channels.addLeader",
                (Role::Leader, false, false) => "channels.removeLeader",
                (Role::Leader, true, true) => "groups.addLeader",
                (Role::Leader, false, true) => "groups.removeLeader",
            },
            Self::Topic { private: false } => "channels.setTopic",
            Self::Topic { private: true } => "groups.setTopic",
            Self::Announcement { private: false } => "channels.setAnnouncement",
            Self::Announcement { private: true } => "groups.setAnnouncement",
            Self::Me => "me",
            Self::Permissions => "permissions.listAll",
            Self::Message => "chat.getMessage",
            Self::Settings => "settings.public",
            Self::React => "chat.react",
            Self::Delete => "chat.delete",
            Self::Show => "rooms.open",
            Self::Favourite => "rooms.favorite",
            Self::Alerts => "rooms.saveNotification",
            Self::Prefer => "users.setPreferences",
            Self::PinnedMessages => "chat.getPinnedMessages",
            Self::StarredMessages => "chat.getStarredMessages",
            Self::Pin => "chat.pinMessage",
            Self::Unpin => "chat.unPinMessage",
            Self::Star => "chat.starMessage",
            Self::Unstar => "chat.unStarMessage",
            Self::File => "file", // only the name in the log: the address is the file's own
            Self::Media => "rooms.media",
            Self::MediaConfirm => "rooms.mediaConfirm",
            Self::Avatar => "avatar", // only the name in the log, too
            Self::Commands => "commands.list",
            Self::GifSearch | Self::GifSend => "commands.preview",
        }
    }

    fn window(self) -> Duration {
        if self == Self::History { HISTORY_WINDOW } else { WINDOW }
    }

    pub fn is_post(self) -> bool {
        matches!(self, Self::Login | Self::Logout | Self::SetStatus | Self::History | Self::React | Self::Delete | Self::Show | Self::Favourite | Self::Alerts | Self::Prefer | Self::Pin | Self::Unpin | Self::Star | Self::Unstar | Self::Role { .. } | Self::Topic { .. } | Self::Announcement { .. } | Self::Media | Self::MediaConfirm | Self::GifSend)
    }
}

/// What the app changes over the live connection. The server counts there per connection (10 of each in
/// 10 seconds), so others behind the same address keep their share. Reactions and deleting can only be
/// asked for with a [`Call`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Write {
    Send,
    Edit,
    Read,
    Unread,
    Hide,
    /// Looks for people by name.
    People,
    /// Starts a direct chat, or finds the one there is.
    Direct,
}

impl Write {
    pub fn method(self) -> &'static str {
        match self {
            Self::Send => "sendMessage",
            Self::Edit => "updateMessage",
            Self::Read => "readMessages",
            Self::Unread => "unreadMessages",
            Self::Hide => "hideRoom",
            Self::People => "spotlight",
            Self::Direct => "createDirectMessage",
        }
    }
}

pub const WRITE_WINDOW: Duration = Duration::from_secs(10);
pub const PER_WRITE: usize = 5;

/// The user is waiting for it, or it is only filling in history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    User,
    Background,
}

pub const WINDOW: Duration = Duration::from_secs(60);
pub const PER_CALL: usize = 5;
/// Background work leaves the rest of each call's allowance to the user.
pub const BACKGROUND_PER_CALL: usize = 3;
/// The server allows 10 of these in 10 seconds. So a chat the user opens hardly ever waits, and never for long.
pub const HISTORY_WINDOW: Duration = Duration::from_secs(10);
pub const HISTORY_PER_WINDOW: usize = 8;
/// Filling in history goes on for minutes, so it stays well below that.
pub const BACKGROUND_HISTORY: usize = 3;
pub const AT_ONCE: usize = 2;
pub const ERRORS_BEFORE_STOP: u32 = 3;
/// Files are counted apart, so a long download never holds up opening a chat. The server has no limit of its own on them.
pub const FILES_PER_WINDOW: usize = 20;
pub const FILES_AT_ONCE: usize = 2;
/// One file is sent at a time. It may take minutes, so it must not hold one of the ordinary places.
const UPLOADS_AT_ONCE: usize = 1;
/// Profile photos matter least: one at a time, and never in anyone's way.
pub const AVATARS_PER_WINDOW: usize = 60;
/// Pictures leave this many for what the user clicks.
const FILES_KEPT_FOR_USER: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Fine,
    /// "Too many requests", with how long the server asked us to wait.
    TooMany(Option<Duration>),
    /// A server error, or no answer in time.
    ServerTrouble,
    /// The request never reached the server.
    Unreachable,
}

#[derive(Default)]
struct State {
    sent: HashMap<Call, VecDeque<Instant>>,
    written: HashMap<Write, VecDeque<Instant>>,
    waiting_users: HashMap<Call, usize>,
    paused_until: Option<Instant>,
    errors: u32,
    stopped: Option<String>,
    /// Stopped for good. Only ending the login is still possible.
    closed: bool,
}

pub struct Gate {
    state: Mutex<State>,
    slots: Arc<Semaphore>,
    file_slots: Arc<Semaphore>,
    upload_slots: Arc<Semaphore>,
    avatar_slot: Arc<Semaphore>,
    changed: Notify,
    log: Mutex<Option<File>>,
}

/// Permission for one request. Dropping it frees the place for the next one.
#[derive(Debug)]
pub struct Pass(#[allow(dead_code)] OwnedSemaphorePermit);

fn prune(q: &mut VecDeque<Instant>, window: Duration, now: Instant) {
    while q.front().is_some_and(|t| now.duration_since(*t) >= window) {
        q.pop_front();
    }
}

/// How long until fewer than `limit` of these are inside the window.
fn room_in(q: &VecDeque<Instant>, limit: usize, window: Duration, now: Instant) -> Duration {
    if q.len() < limit { Duration::ZERO } else { (q[q.len() - limit] + window).saturating_duration_since(now) }
}

impl State {
    fn wait(&mut self, call: Call, who: Who, now: Instant) -> Duration {
        let mut wait = self.paused_until.map_or(Duration::ZERO, |t| t.saturating_duration_since(now));
        let q = self.sent.entry(call).or_default();
        prune(q, call.window(), now);
        let file = call == Call::File;
        let avatar = call == Call::Avatar;
        let limit = match who {
            _ if avatar => AVATARS_PER_WINDOW,
            Who::User if file => FILES_PER_WINDOW,
            Who::Background if file => FILES_PER_WINDOW - FILES_KEPT_FOR_USER,
            Who::User if call == Call::History => HISTORY_PER_WINDOW,
            Who::Background if call == Call::History => BACKGROUND_HISTORY,
            Who::User => PER_CALL,
            Who::Background => BACKGROUND_PER_CALL,
        };
        wait = wait.max(room_in(q, limit, call.window(), now));
        if who == Who::Background {
            // A photo waits for whatever the user waits for, the other calls only for their own kind.
            if self.waiting_users.iter().any(|(c, n)| *n > 0 && (avatar || *c == call)) {
                wait = wait.max(Duration::from_secs(1));
            }
        }
        wait
    }
}

struct Waiting<'a>(&'a Gate, Call);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        *self.0.state.lock().unwrap().waiting_users.entry(self.1).or_insert(1) -= 1;
        self.0.changed.notify_waiters();
    }
}

impl Gate {
    pub fn new(log: Option<PathBuf>) -> Self {
        let log = log.and_then(|p| {
            if std::fs::metadata(&p).is_ok_and(|m| m.len() > 2_000_000) {
                let _ = std::fs::rename(&p, p.with_extension("old.log"));
            }
            OpenOptions::new().create(true).append(true).open(p).ok()
        });
        Self { state: Mutex::default(), slots: Arc::new(Semaphore::new(AT_ONCE)), file_slots: Arc::new(Semaphore::new(FILES_AT_ONCE)), upload_slots: Arc::new(Semaphore::new(UPLOADS_AT_ONCE)), avatar_slot: Arc::new(Semaphore::new(1)), changed: Notify::new(), log: Mutex::new(log) }
    }

    /// Waits for permission. Fails only when the app has stopped itself.
    pub async fn enter(&self, call: Call, who: Who) -> Result<Pass, String> {
        let _waiting = (who == Who::User).then(|| {
            *self.state.lock().unwrap().waiting_users.entry(call).or_default() += 1;
            Waiting(self, call)
        });
        loop {
            let changed = self.changed.notified();
            let lane = match call {
                Call::File => &self.file_slots,
                Call::Media | Call::MediaConfirm => &self.upload_slots,
                Call::Avatar => &self.avatar_slot,
                _ => &self.slots,
            };
            let slot = lane.clone().acquire_owned().await.expect("never closed");
            let wait = {
                let mut s = self.state.lock().unwrap();
                if let Some(why) = s.stopped.as_ref().filter(|_| !(s.closed && call == Call::Logout)) {
                    return Err(why.clone());
                }
                let now = Instant::now();
                let wait = s.wait(call, who, now);
                if wait.is_zero() {
                    s.sent.entry(call).or_default().push_back(now);
                    return Ok(Pass(slot));
                }
                wait
            };
            drop(slot);
            tokio::select! { _ = tokio::time::sleep(wait) => {}, _ = changed => {} }
        }
    }

    /// Whether this change may be sent now. If so, it is counted.
    pub fn may_write(&self, what: Write) -> bool {
        let mut s = self.state.lock().unwrap();
        let now = Instant::now();
        if s.stopped.is_some() || s.paused_until.is_some_and(|t| t > now) {
            return false;
        }
        let q = s.written.entry(what).or_default();
        prune(q, WRITE_WINDOW, now);
        let free = q.len() < PER_WRITE;
        if free {
            q.push_back(now);
        }
        free
    }

    /// How long this call would have to wait right now.
    pub fn delay(&self, call: Call, who: Who) -> Duration {
        self.state.lock().unwrap().wait(call, who, Instant::now())
    }

    pub fn report(&self, outcome: Outcome) {
        let mut s = self.state.lock().unwrap();
        let pause = match outcome {
            Outcome::Fine => {
                s.errors = 0;
                return;
            }
            Outcome::Unreachable => return,
            Outcome::TooMany(asked) => asked.unwrap_or_default().clamp(WINDOW, Duration::from_secs(3600)),
            Outcome::ServerTrouble => {
                s.errors += 1;
                if s.errors >= ERRORS_BEFORE_STOP {
                    s.stopped = Some(format!("The server failed {ERRORS_BEFORE_STOP} times in a row, so the app stopped asking."));
                }
                backoff(s.errors + 1)
            }
        };
        let until = Instant::now() + pause;
        s.paused_until = Some(s.paused_until.map_or(until, |t| t.max(until)));
        drop(s);
        self.changed.notify_waiters();
    }

    pub fn stopped(&self) -> Option<String> {
        self.state.lock().unwrap().stopped.clone()
    }

    /// Lets nothing through any more, whatever the user presses.
    pub fn close(&self, why: &str) {
        let mut s = self.state.lock().unwrap();
        (s.stopped, s.closed) = (Some(why.to_owned()), true);
        drop(s);
        self.changed.notify_waiters();
    }

    /// Only for the user's own "try again". The per-minute counts are kept.
    pub fn resume(&self) {
        let mut s = self.state.lock().unwrap();
        if s.closed {
            return;
        }
        s.stopped = None;
        s.errors = 0;
    }

    /// One line per request: when, what, result, time taken and size. Never message text or tokens.
    pub fn note(&self, what: &str, result: &str, took: Duration, bytes: usize) {
        if let Some(f) = self.log.lock().unwrap().as_mut() {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
            let _ = writeln!(f, "{} {what} {result} {}ms {bytes}B", crate::model::to_iso(now), took.as_millis());
        }
    }
}

/// 2, 4, 8 ... up to 60 seconds, shortened by a random part so that clients don't all return together.
pub fn backoff(attempt: u32) -> Duration {
    let full = 2f64.powi(attempt.min(6) as i32).min(60.0);
    Duration::from_secs_f64(full * rand::rng().random_range(0.5..1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn changes_have_a_limit_and_wait_when_the_server_struggles() {
        let gate = Gate::new(None);
        assert_eq!((0..20).filter(|_| gate.may_write(Write::Send)).count(), PER_WRITE);
        assert!(gate.may_write(Write::Read), "each kind has its own allowance");
        tokio::time::sleep(WRITE_WINDOW).await;
        assert!(gate.may_write(Write::Send));
        gate.report(Outcome::TooMany(None));
        assert!(!gate.may_write(Write::Send));
        tokio::time::sleep(WINDOW).await;
        assert!(gate.may_write(Write::Send));
    }

    async fn count_within(gate: &Gate, call: Call, who: Who, time: Duration) -> usize {
        let end = Instant::now() + time;
        let mut n = 0;
        while let Ok(pass) = tokio::time::timeout_at(end, gate.enter(call, who)).await {
            drop(pass.unwrap());
            n += 1;
        }
        n
    }

    #[tokio::test(start_paused = true)]
    async fn never_more_than_five_a_minute_per_call() {
        let gate = Gate::new(None);
        assert_eq!(count_within(&gate, Call::Thread, Who::User, Duration::from_secs(59)).await, 5);
        assert!(gate.delay(Call::Thread, Who::User) > Duration::ZERO);
        assert_eq!(gate.delay(Call::Rooms, Who::User), Duration::ZERO, "other calls have their own allowance");
    }

    #[tokio::test(start_paused = true)]
    async fn background_leaves_room_for_the_user() {
        let gate = Gate::new(None);
        assert_eq!(count_within(&gate, Call::History, Who::Background, Duration::from_millis(9500)).await, BACKGROUND_HISTORY);
        assert_eq!(gate.delay(Call::History, Who::User), Duration::ZERO);
        assert_eq!(count_within(&gate, Call::History, Who::User, Duration::from_millis(400)).await, HISTORY_PER_WINDOW - BACKGROUND_HISTORY);
    }

    #[tokio::test(start_paused = true)]
    async fn a_chat_never_waits_longer_than_ten_seconds() {
        let gate = Gate::new(None);
        assert_eq!(count_within(&gate, Call::History, Who::User, Duration::from_millis(9900)).await, HISTORY_PER_WINDOW);
        assert!(gate.delay(Call::History, Who::User) <= HISTORY_WINDOW);
        assert_eq!(count_within(&gate, Call::History, Who::User, Duration::from_secs(50)).await, HISTORY_PER_WINDOW * 5);
        assert_eq!(gate.delay(Call::Thread, Who::User), Duration::ZERO, "the other calls keep their own allowance");
    }

    #[tokio::test(start_paused = true)]
    async fn once_closed_only_logging_out_is_possible() {
        let gate = Gate::new(None);
        gate.close("over");
        gate.resume();
        assert_eq!(gate.enter(Call::Rooms, Who::User).await.unwrap_err(), "over");
        assert_eq!(gate.enter(Call::Login, Who::User).await.unwrap_err(), "over");
        assert!(!gate.may_write(Write::Read));
        assert!(gate.enter(Call::Logout, Who::User).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn two_at_a_time() {
        let gate = Gate::new(None);
        let a = gate.enter(Call::Rooms, Who::User).await.unwrap();
        let _b = gate.enter(Call::Subscriptions, Who::User).await.unwrap();
        let third = tokio::time::timeout(Duration::from_secs(5), gate.enter(Call::Presence, Who::User));
        assert!(third.await.is_err());
        drop(a);
        assert!(gate.enter(Call::Presence, Who::User).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn too_many_requests_pauses_every_call() {
        let gate = Gate::new(None);
        gate.report(Outcome::TooMany(Some(Duration::from_secs(90))));
        assert_eq!(count_within(&gate, Call::Rooms, Who::User, Duration::from_secs(89)).await, 0);
        assert_eq!(count_within(&gate, Call::Rooms, Who::User, Duration::from_secs(2)).await, 5);
    }

    #[tokio::test(start_paused = true)]
    async fn three_errors_in_a_row_stop_everything_until_resumed() {
        let gate = Gate::new(None);
        gate.report(Outcome::ServerTrouble);
        gate.report(Outcome::ServerTrouble);
        gate.report(Outcome::Fine);
        gate.report(Outcome::ServerTrouble);
        gate.report(Outcome::ServerTrouble);
        assert!(gate.stopped().is_none(), "a success in between starts the count again");
        gate.report(Outcome::ServerTrouble);
        assert!(gate.enter(Call::Rooms, Who::User).await.is_err());
        tokio::time::advance(Duration::from_secs(86_400)).await;
        assert!(gate.enter(Call::Rooms, Who::User).await.is_err(), "never restarts by itself");
        gate.resume();
        assert!(gate.enter(Call::Rooms, Who::User).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn files_have_a_lane_of_their_own() {
        let gate = Gate::new(None);
        let a = gate.enter(Call::File, Who::User).await.unwrap();
        let _b = gate.enter(Call::File, Who::Background).await.unwrap();
        let third = tokio::time::timeout(Duration::from_secs(5), gate.enter(Call::File, Who::User));
        assert!(third.await.is_err(), "two files at once");
        let _c = gate.enter(Call::Rooms, Who::User).await.unwrap();
        let _d = gate.enter(Call::Presence, Who::User).await.unwrap();
        drop(a);
        assert!(gate.enter(Call::File, Who::User).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn sending_a_file_takes_no_place_from_anything_else() {
        let gate = Gate::new(None);
        let sending = gate.enter(Call::Media, Who::User).await.unwrap();
        let second = tokio::time::timeout(Duration::from_secs(5), gate.enter(Call::MediaConfirm, Who::User));
        assert!(second.await.is_err(), "one upload at a time");
        let _a = gate.enter(Call::Rooms, Who::User).await.unwrap();
        let _b = gate.enter(Call::Presence, Who::User).await.unwrap();
        let _c = gate.enter(Call::File, Who::User).await.unwrap();
        drop(sending);
        for call in [Call::Media, Call::MediaConfirm] {
            let so_far = if call == Call::Media { 1 } else { 0 };
            assert_eq!(count_within(&gate, call, Who::User, Duration::from_secs(1)).await, PER_CALL - so_far, "{call:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn twenty_files_a_minute_and_pictures_leave_two_for_the_user() {
        let gate = Gate::new(None);
        assert_eq!(count_within(&gate, Call::File, Who::Background, Duration::from_secs(59)).await, 18);
        assert_eq!(count_within(&gate, Call::File, Who::User, Duration::from_millis(500)).await, 2);
        assert_eq!(count_within(&gate, Call::History, Who::Background, Duration::from_millis(100)).await, 3, "pictures take nothing from the history");
    }

    #[tokio::test(start_paused = true)]
    async fn photos_go_one_at_a_time_twenty_a_minute_and_behind_the_user() {
        let gate = Gate::new(None);
        let first = gate.enter(Call::Avatar, Who::Background).await.unwrap();
        let second = tokio::time::timeout(Duration::from_secs(5), gate.enter(Call::Avatar, Who::Background));
        assert!(second.await.is_err(), "one at a time");
        let _a = gate.enter(Call::Rooms, Who::User).await.unwrap();
        let _b = gate.enter(Call::File, Who::User).await.unwrap();
        drop(first);
        assert_eq!(count_within(&gate, Call::Avatar, Who::Background, Duration::from_secs(50)).await, AVATARS_PER_WINDOW - 1);
        assert_eq!(count_within(&gate, Call::History, Who::Background, Duration::from_millis(100)).await, 3, "photos take nothing from the history");

        let gate = Gate::new(None);
        gate.state.lock().unwrap().waiting_users.insert(Call::History, 1);
        assert_eq!(count_within(&gate, Call::Avatar, Who::Background, Duration::from_secs(5)).await, 0, "the user waits for something");
        gate.state.lock().unwrap().waiting_users.clear();
        gate.report(Outcome::TooMany(None));
        assert_eq!(count_within(&gate, Call::Avatar, Who::Background, Duration::from_secs(59)).await, 0);
        for _ in 0..ERRORS_BEFORE_STOP {
            gate.report(Outcome::ServerTrouble);
        }
        assert!(gate.enter(Call::Avatar, Who::Background).await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn server_trouble_stops_files_too() {
        let gate = Gate::new(None);
        gate.report(Outcome::TooMany(None));
        assert_eq!(count_within(&gate, Call::File, Who::User, Duration::from_secs(59)).await, 0);
        for _ in 0..ERRORS_BEFORE_STOP {
            gate.report(Outcome::ServerTrouble);
        }
        assert!(gate.enter(Call::File, Who::User).await.is_err());
    }

    #[test]
    fn backoff_grows_and_stays_under_a_minute() {
        for attempt in 1..50 {
            let s = backoff(attempt).as_secs_f64();
            assert!((1.0..=60.0).contains(&s));
        }
        assert!(backoff(20) >= Duration::from_secs(30));
    }
}
