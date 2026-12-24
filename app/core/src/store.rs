//! Everything the app remembers. SQLite in one file, with a full-text index over message text.
//!
//! A message's row number is made from its time, so "newest first" is simply the order of the
//! row numbers. That lets search stop after the first page instead of sorting every match.

use crate::alerts::{Alerts, Preferences};
use crate::model::{Detail, Extra, Message, Person, RoomInfo, RoomKind, Subscription};
use crate::vault::Vault;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub type Result<T> = rusqlite::Result<T>;

const SLOTS: i64 = 1024;

const PREFERENCES: &str = "preferences";

/// Raise this when the tables change. Older files are emptied, since everything in them can be fetched again.
const VERSION: i64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub rid: String,
    pub kind: RoomKind,
    pub name: String,
    pub display: String,
    pub other_uid: Option<String>,
    pub unread: i64,
    pub mentions: i64,
    pub alert: bool,
    pub last_ts: i64,
    pub coverage: Option<Coverage>,
    /// The user wants all of its history on this PC.
    pub whole: bool,
    /// The main room of a team.
    pub team: bool,
    pub favourite: bool,
    /// Empty when there is none, like the announcement.
    pub topic: String,
    pub announcement: String,
    /// The user's own roles in this chat.
    pub roles: Vec<String>,
    pub alerts: Alerts,
}

impl Room {
    /// The number of unread messages to show, which the user may have turned off for this chat.
    pub fn count(&self) -> i64 {
        match (self.alerts.hide_unread, self.alerts.hide_mentions) {
            (false, _) => self.unread,
            (true, false) => self.mentions,
            (true, true) => 0,
        }
    }

    /// Has something the user hasn't seen, and wants to be shown.
    pub fn is_new(&self) -> bool {
        self.count() > 0 || !self.alerts.hide_unread && self.alert
    }

    /// New, and not only in a chat the user has muted. There it takes a mention.
    pub fn stands_out(&self) -> bool {
        self.is_new() && (!self.alerts.muted || self.mentions > 0)
    }

    /// The part of the number that also counts outside of the chat list. Of a muted chat that is only the mentions.
    pub fn loud(&self) -> i64 {
        if self.alerts.muted { self.count().min(self.mentions) } else { self.count() }
    }

    pub fn detail(&self, what: Detail) -> &str {
        match what {
            Detail::Topic => &self.topic,
            Detail::Announcement => &self.announcement,
        }
    }

    /// How many people a direct chat has when there are more than two. The server names it after the others.
    pub fn several(&self) -> Option<usize> {
        (self.kind == RoomKind::Direct && self.name.contains(',')).then(|| self.name.split(',').count() + 1)
    }
}

/// The stretch of a chat's history that is stored without gaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coverage {
    pub from: i64,
    pub to: i64,
    /// Whether the server has messages older than `from`.
    pub has_older: bool,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub message: Message,
    pub room: String,
    pub kind: RoomKind,
}

/// A message of ours that the server has not confirmed. Without an error it is on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Outgoing {
    pub id: String,
    pub rid: String,
    pub body: String,
    /// When it was written, in milliseconds since 1970.
    pub made: i64,
    pub error: Option<String>,
    /// The message whose thread it answers in.
    pub thread: Option<String>,
    /// The message it quotes.
    pub quote: Option<String>,
}

/// How a chat is marked: unread messages, mentions, and whether anything at all is new.
pub type Marks = (i64, i64, bool);

pub struct Store {
    db: Connection,
}

// Beginnings of words have their own index, so that unfinished words are as quick to find as whole ones.
// Word positions are left out (detail=none): we never search for phrases, and the index is much smaller.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room(
  rid TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, display TEXT NOT NULL, other_uid TEXT,
  unread INTEGER NOT NULL, mentions INTEGER NOT NULL, alert INTEGER NOT NULL, open INTEGER NOT NULL,
  last_ts INTEGER NOT NULL DEFAULT 0, covered_from INTEGER, covered_to INTEGER, has_older INTEGER NOT NULL DEFAULT 1,
  team INTEGER NOT NULL DEFAULT 0, favourite INTEGER NOT NULL DEFAULT 0,
  topic TEXT NOT NULL DEFAULT '', announcement TEXT NOT NULL DEFAULT '', roles TEXT NOT NULL DEFAULT '', alerts TEXT NOT NULL DEFAULT '',
  whole INTEGER NOT NULL DEFAULT 0, apart_from INTEGER NOT NULL DEFAULT 0, apart_to INTEGER NOT NULL DEFAULT 0, apart_older INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS message(
  n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, rid TEXT NOT NULL, username TEXT NOT NULL, sender TEXT NOT NULL,
  body TEXT NOT NULL, system TEXT, edited INTEGER NOT NULL, thread TEXT, updated_at INTEGER NOT NULL,
  extra TEXT);
CREATE INDEX IF NOT EXISTS message_by_thread ON message(thread, n) WHERE thread IS NOT NULL;
CREATE INDEX IF NOT EXISTS message_by_room ON message(rid, n);
CREATE INDEX IF NOT EXISTS message_by_author ON message(username, rid, n) WHERE system IS NULL;
CREATE TABLE IF NOT EXISTS person(username TEXT PRIMARY KEY, name TEXT NOT NULL, uid TEXT NOT NULL DEFAULT '', seen INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS outbox(n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, rid TEXT NOT NULL, body TEXT NOT NULL, made INTEGER NOT NULL, error TEXT, thread TEXT, quote TEXT);
CREATE TABLE IF NOT EXISTS draft(rid TEXT PRIMARY KEY, body TEXT NOT NULL) WITHOUT ROWID;
CREATE VIRTUAL TABLE IF NOT EXISTS message_text USING fts5(
  body, content='', contentless_delete=1, detail=none, prefix='2 3 4 5 6 7', tokenize='unicode61');
";

const MESSAGE: &str = "m.n, m.id, m.rid, m.username, m.sender, m.body, m.system, m.edited, m.thread, m.updated_at, m.extra";

fn message(r: &Row) -> Result<Message> {
    Ok(Message {
        ts: r.get::<_, i64>(0)?.div_euclid(SLOTS), id: r.get(1)?, rid: r.get(2)?, username: r.get(3)?, sender: r.get(4)?,
        body: r.get(5)?, system: r.get(6)?, edited: r.get(7)?, thread: r.get(8)?, updated_at: r.get(9)?,
        extra: r.get_ref(10)?.as_str_or_null()?.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default(),
    })
}

impl Store {
    /// Encrypted, except while `protect` could not do its work.
    pub fn open(path: &Path, vault: &Vault) -> Result<Self> {
        Self::prepare(connect(path, (!is_readable(path)).then_some(vault))?)
    }

    /// Without encryption, as older versions stored it. For tests.
    pub fn open_readable(path: &Path) -> Result<Self> {
        Self::prepare(connect(path, None)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(db: Connection) -> Result<Self> {
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? != VERSION {
            db.execute_batch("DROP TABLE IF EXISTS message_text; DROP TABLE IF EXISTS message; DROP TABLE IF EXISTS room; DROP TABLE IF EXISTS meta; DROP TABLE IF EXISTS person;")?;
            db.pragma_update(None, "user_version", VERSION)?;
        }
        db.execute_batch(SCHEMA)?;
        // Unsent messages outlive a change of the tables, so theirs is changed in place.
        if !db.prepare("SELECT 1 FROM pragma_table_info('outbox') WHERE name = 'thread'")?.exists([])? {
            db.execute_batch("ALTER TABLE outbox ADD COLUMN thread TEXT; ALTER TABLE outbox ADD COLUMN quote TEXT")?;
        }
        for column in ["team", "favourite", "whole", "apart_from", "apart_to", "apart_older"] {
            if !db.prepare("SELECT 1 FROM pragma_table_info('room') WHERE name = ?")?.exists([column])? {
                db.execute_batch(&format!("ALTER TABLE room ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"))?;
            }
        }
        // The whole chat list is asked for at every start, which fills these for all chats.
        for column in ["topic", "announcement", "roles", "alerts"] {
            if !db.prepare("SELECT 1 FROM pragma_table_info('room') WHERE name = ?")?.exists([column])? {
                db.execute_batch(&format!("ALTER TABLE room ADD COLUMN {column} TEXT NOT NULL DEFAULT ''"))?;
            }
        }
        db.set_prepared_statement_cache_capacity(64);
        Ok(Self { db })
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.db.prepare_cached("SELECT value FROM meta WHERE key = ?")?.query_row([key], |r| r.get(0)).optional()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.db.prepare_cached("INSERT OR REPLACE INTO meta VALUES(?, ?)")?.execute([key, value])?;
        Ok(())
    }

    /// Forgets everything, for logging out or switching to another account.
    pub fn clear(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN; DELETE FROM message; DELETE FROM room; DELETE FROM meta; DELETE FROM outbox; DELETE FROM draft; DELETE FROM person;
            INSERT INTO message_text(message_text) VALUES('delete-all'); COMMIT; VACUUM;")
    }

    // ---- chats

    pub fn save_subscriptions(&mut self, subs: &[Subscription]) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut q = tx.prepare_cached("INSERT INTO room(rid, kind, name, display, unread, mentions, alert, open, favourite, roles, alerts) VALUES(?,?,?,?,?,?,?,?,?,?,?)
                ON CONFLICT(rid) DO UPDATE SET kind = excluded.kind, name = excluded.name, display = excluded.display,
                unread = excluded.unread, mentions = excluded.mentions, alert = excluded.alert, open = excluded.open,
                favourite = excluded.favourite, roles = excluded.roles, alerts = excluded.alerts")?;
            for s in subs {
                q.execute(params![s.rid, s.kind.code(), s.name, s.display, s.unread, s.mentions, s.alert, s.open, s.favourite, s.roles.join(","), written(&s.alerts)])?;
            }
        }
        tx.commit()
    }

    /// Adds what the room list knows. Chats without a subscription are ignored.
    pub fn save_rooms(&mut self, rooms: &[RoomInfo], me: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        for r in rooms {
            let other = r.uids.iter().find(|u| *u != me).or(r.uids.first());
            let known = tx.prepare_cached("UPDATE room SET last_ts = max(last_ts, ifnull(?2, 0)), other_uid = ifnull(?3, other_uid), team = ifnull(?4, team),
                    topic = ifnull(?5, topic), announcement = ifnull(?6, announcement) WHERE rid = ?1")?
                .execute(params![r.rid, r.last_ts, other, r.team, r.topic, r.announcement])?;
            if let (1, Some(m)) = (known, &r.last_message) {
                put(&tx, m)?;
            }
        }
        tx.commit()
    }

    /// Removes chats the user is no longer in, with their messages.
    pub fn remove_rooms(&mut self, rids: &[String]) -> Result<()> {
        let tx = self.db.transaction()?;
        for rid in rids {
            tx.execute("DELETE FROM message_text WHERE rowid IN (SELECT n FROM message WHERE rid = ?)", [rid])?;
            tx.execute("DELETE FROM message WHERE rid = ?", [rid])?;
            tx.execute("DELETE FROM outbox WHERE rid = ?", [rid])?;
            tx.execute("DELETE FROM draft WHERE rid = ?", [rid])?;
            tx.execute("DELETE FROM room WHERE rid = ?", [rid])?;
        }
        tx.commit()
    }

    /// After a complete list from the server, drops every chat that is not on it.
    pub fn keep_only(&mut self, rids: &[String]) -> Result<()> {
        let keep: std::collections::HashSet<_> = rids.iter().collect();
        let gone: Vec<String> = self.db.prepare("SELECT rid FROM room")?.query_map([], |r| r.get::<_, String>(0))?
            .filter(|r| r.as_ref().map_or(true, |r| !keep.contains(r))).collect::<Result<_>>()?;
        self.remove_rooms(&gone)
    }

    pub fn rooms(&self) -> Result<Vec<Room>> {
        self.listed(true)
    }

    /// The chats someone wrote in, and when they last did.
    pub fn wrote(&self, username: &str) -> Result<HashMap<String, i64>> {
        self.db.prepare_cached("SELECT rid, max(n) FROM message WHERE username = ? AND system IS NULL GROUP BY rid")?
            .query_map([username], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.div_euclid(SLOTS))))?.collect()
    }

    /// The chats the user has hidden.
    pub fn hidden(&self) -> Result<Vec<Room>> {
        self.listed(false)
    }

    fn listed(&self, open: bool) -> Result<Vec<Room>> {
        self.db.prepare_cached("SELECT rid, kind, name, display, other_uid, unread, mentions, alert, last_ts, covered_from, covered_to, has_older, team, favourite, topic, announcement, roles, alerts, whole
            FROM room WHERE open = ? ORDER BY last_ts DESC, rid")?.query_map([open], room)?.collect()
    }

    /// Hides a chat on this PC, or shows it again.
    pub fn show(&self, rid: &str, open: bool) -> Result<()> {
        self.db.execute("UPDATE room SET open = ?2 WHERE rid = ?1", params![rid, open]).map(|_| ())
    }

    pub fn favourite(&self, rid: &str, on: bool) -> Result<()> {
        self.db.execute("UPDATE room SET favourite = ?2 WHERE rid = ?1", params![rid, on]).map(|_| ())
    }

    pub fn set_whole(&self, rid: &str, on: bool) -> Result<()> {
        self.db.execute("UPDATE room SET whole = ?2 WHERE rid = ?1", params![rid, on]).map(|_| ())
    }

    pub fn set_alerts(&self, rid: &str, alerts: &Alerts) -> Result<()> {
        self.db.execute("UPDATE room SET alerts = ?2 WHERE rid = ?1", params![rid, written(alerts)]).map(|_| ())
    }

    /// What the user has set for all chats, as the server said last.
    pub fn preferences(&self) -> Result<Preferences> {
        Ok(self.meta(PREFERENCES)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn set_preferences(&self, p: &Preferences) -> Result<()> {
        self.set_meta(PREFERENCES, &serde_json::to_string(p).unwrap_or_default())
    }

    pub fn describe(&self, rid: &str, what: Detail, text: &str) -> Result<()> {
        let column = match what { Detail::Topic => "topic", Detail::Announcement => "announcement" };
        self.db.execute(&format!("UPDATE room SET {column} = ?2 WHERE rid = ?1"), params![rid, text]).map(|_| ())
    }

    pub fn room(&self, rid: &str) -> Result<Option<Room>> {
        self.db.prepare_cached("SELECT rid, kind, name, display, other_uid, unread, mentions, alert, last_ts, covered_from, covered_to, has_older, team, favourite, topic, announcement, roles, alerts, whole
            FROM room WHERE rid = ?")?.query_row([rid], room).optional()
    }

    /// Marks a chat on this PC, and returns how it was marked before.
    pub fn mark(&self, rid: &str, (unread, mentions, alert): Marks) -> Result<Option<Marks>> {
        let before = self.room(rid)?.map(|r| (r.unread, r.mentions, r.alert));
        self.db.execute("UPDATE room SET unread = ?2, mentions = ?3, alert = ?4 WHERE rid = ?1", params![rid, unread, mentions, alert])?;
        Ok(before)
    }

    // ---- people

    pub fn save_people(&mut self, people: &[Person]) -> Result<()> {
        let tx = self.db.transaction()?;
        for p in people {
            tx.prepare_cached("INSERT INTO person(username, name, uid) VALUES(?,?,?) ON CONFLICT(username) DO UPDATE SET name = excluded.name, uid = excluded.uid")?
                .execute(params![p.username, p.name, p.uid])?;
        }
        tx.commit()
    }

    /// The username and the name of who wrote a message.
    pub fn author_of(&self, id: &str) -> Result<Option<(String, String)>> {
        self.db.prepare_cached("SELECT username, sender FROM message WHERE id = ?")?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional()
    }

    pub fn name_of(&self, username: &str) -> Result<Option<String>> {
        self.db.prepare_cached("SELECT name FROM person WHERE username = ?")?.query_row([username], |r| r.get(0)).optional()
    }

    /// People whose username or name fits what was typed: the best match first, then who wrote last.
    pub fn people(&self, typed: &str, limit: usize) -> Result<Vec<Person>> {
        let typed = fold(typed.trim());
        let words: Vec<&str> = typed.split_whitespace().collect();
        let mut found: Vec<(u8, i64, Person)> = self.db.prepare_cached("SELECT username, name, uid, seen FROM person")?
            .query_map([], |r| Ok((Person { username: r.get(0)?, name: r.get(1)?, uid: r.get(2)? }, r.get(3)?)))?
            .filter_map(|r| r.ok()).filter_map(|(p, seen): (Person, i64)| {
                let (username, name) = (fold(&p.username), fold(&p.name));
                let begins = |w: &&str| name.split_whitespace().chain(username.split(['.', '-', '_'])).any(|part| part.starts_with(*w));
                let rank = if username == typed { 0 } else if username.starts_with(&typed) || name.starts_with(&typed) { 1 } else if words.iter().all(begins) { 2 } else { return None };
                Some((rank, -seen, p))
            }).collect();
        found.sort_by(|a, b| (a.0, a.1, &a.2.username).cmp(&(b.0, b.1, &b.2.username)));
        Ok(found.into_iter().take(limit).map(|(_, _, p)| p).collect())
    }

    // ---- our own messages until the server confirms them, and unfinished text

    pub fn queue(&self, m: &Outgoing) -> Result<()> {
        self.db.execute("INSERT INTO outbox(id, rid, body, made, error, thread, quote) VALUES(?,?,?,?,?,?,?)", params![m.id, m.rid, m.body, m.made, m.error, m.thread, m.quote])?;
        Ok(())
    }

    pub fn outbox(&self, rid: &str) -> Result<Vec<Outgoing>> {
        self.db.prepare_cached("SELECT id, rid, body, made, error, thread, quote FROM outbox WHERE rid = ? ORDER BY n")?.query_map([rid], outgoing)?.collect()
    }

    pub fn outgoing(&self, id: &str) -> Result<Option<Outgoing>> {
        self.db.prepare_cached("SELECT id, rid, body, made, error, thread, quote FROM outbox WHERE id = ?")?.query_row([id], outgoing).optional()
    }

    /// The oldest one that is not marked as failed.
    pub fn next_outgoing(&self) -> Result<Option<Outgoing>> {
        self.db.prepare_cached("SELECT id, rid, body, made, error, thread, quote FROM outbox WHERE error IS NULL ORDER BY n LIMIT 1")?.query_row([], outgoing).optional()
    }

    /// Marks it as failed, or with None as on its way again.
    pub fn set_outgoing(&self, id: &str, error: Option<&str>) -> Result<()> {
        self.db.execute("UPDATE outbox SET error = ?2 WHERE id = ?1", params![id, error])?;
        Ok(())
    }

    /// Nothing is ever sent again by itself, so whatever was on its way counts as failed.
    pub fn fail_outgoing(&self, error: &str) -> Result<()> {
        self.db.execute("UPDATE outbox SET error = ? WHERE error IS NULL", [error])?;
        Ok(())
    }

    pub fn discard_outgoing(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM outbox WHERE id = ?", [id])?;
        Ok(())
    }

    pub fn drafts(&self) -> Result<Vec<(String, String)>> {
        self.db.prepare("SELECT rid, body FROM draft")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    pub fn set_draft(&self, rid: &str, body: &str) -> Result<()> {
        if body.is_empty() {
            self.db.execute("DELETE FROM draft WHERE rid = ?", [rid])?;
        } else {
            self.db.execute("INSERT OR REPLACE INTO draft VALUES(?, ?)", [rid, body])?;
        }
        Ok(())
    }

    // ---- messages

    /// Stores one live message. `contiguous` says nothing was missed since the last stored one.
    pub fn save_live(&mut self, m: &Message, contiguous: bool) -> Result<()> {
        let tx = self.db.transaction()?;
        put(&tx, m)?;
        tx.execute("UPDATE room SET last_ts = max(last_ts, ?2) WHERE rid = ?1", params![m.rid, m.ts])?;
        if contiguous {
            tx.execute("UPDATE room SET covered_to = max(covered_to, ?2) WHERE rid = ?1 AND covered_to IS NOT NULL", params![m.rid, m.ts])?;
        }
        tx.commit()
    }

    /// Stores messages that say nothing about those around them.
    pub fn save_loose(&mut self, messages: &[Message]) -> Result<()> {
        let tx = self.db.transaction()?;
        for m in messages {
            put(&tx, m)?;
        }
        tx.commit()
    }

    /// Stores a page of history that ends at `before`, or at the present when `before` is None.
    /// Messages stored for that stretch but missing from the page were deleted on the server.
    pub fn save_page(&mut self, rid: &str, page: &[Message], before: Option<i64>, asked_for: usize) -> Result<()> {
        let old = self.room(rid)?.and_then(|r| r.coverage);
        let has_older = page.len() >= asked_for;
        let oldest = page.iter().map(|m| m.ts).min();
        let newest = page.iter().map(|m| m.ts).max();
        let tx = self.db.transaction()?;
        // With nothing older on the server, the page describes everything up to its end.
        let from = if has_older { oldest.unwrap_or(0) } else { 0 };
        // A live message can land while the page is on its way, so nothing newer than the page is judged.
        let to = before.or(newest).unwrap_or(0);
        let ids: std::collections::HashSet<&str> = page.iter().map(|m| m.id.as_str()).collect();
        // The very first and last millisecond may hold messages the page cut off.
        let judged = (if has_older { from + 1 } else { from }, if before.is_some() { to } else { to + 1 });
        let gone: Vec<i64> = tx.prepare_cached("SELECT n, id FROM message WHERE rid = ? AND n >= ? AND n < ?")?
            .query_map(params![rid, judged.0 * SLOTS, judged.1 * SLOTS], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok()).filter(|(_, id)| !ids.contains(id.as_str())).map(|(n, _)| n).collect();
        for n in gone {
            delete_row(&tx, n)?;
        }
        for m in page {
            put(&tx, m)?;
        }
        let last_ts: i64 = tx.query_row("SELECT last_ts FROM room WHERE rid = ?", [rid], |r| r.get(0)).optional()?.unwrap_or(0);
        let c = match (before, old) {
            // Older page joined onto what we had.
            (Some(_), Some(c)) => Coverage { from: from.min(c.from), to: c.to, has_older },
            // Newest page that reaches back into what we had.
            (None, Some(c)) if from <= c.to => Coverage { from: from.min(c.from), to: to.max(last_ts).max(c.to), has_older: has_older && c.has_older },
            // Nothing before it, or a gap in between: start again from this page.
            _ => Coverage { from, to: to.max(last_ts), has_older },
        };
        // What lies behind a gap is remembered, the longest stretch if there are several. Once older pages reach it, it
        // belongs to the rest again, and doesn't have to be asked for a second time.
        let behind = tx.query_row("SELECT apart_from, apart_to, apart_older FROM room WHERE rid = ? AND apart_to > 0", [rid],
            |r| Ok(Coverage { from: r.get(0)?, to: r.get(1)?, has_older: r.get(2)? })).optional()?;
        let lost = old.filter(|o| before.is_none() && o.to < c.from);
        let (c, behind) = match behind.into_iter().chain(lost).max_by_key(|b| b.to - b.from) {
            Some(b) if c.from <= b.from => (c, None),
            Some(b) if c.from <= b.to => (Coverage { from: b.from, to: c.to, has_older: b.has_older }, None),
            b => (c, b),
        };
        let b = behind.unwrap_or(Coverage { from: 0, to: 0, has_older: false });
        tx.execute("UPDATE room SET covered_from = ?2, covered_to = ?3, has_older = ?4, apart_from = ?5, apart_to = ?6, apart_older = ?7 WHERE rid = ?1",
            params![rid, c.from, c.to, c.has_older, b.from, b.to, b.has_older])?;
        tx.commit()
    }

    pub fn delete_message(&mut self, id: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        if let Some(n) = tx.query_row("SELECT n FROM message WHERE id = ?", [id], |r| r.get(0)).optional()? {
            delete_row(&tx, n)?;
        }
        tx.commit()
    }

    /// Stores a message as it is, even over a newer one: a change of the user's own before the server has
    /// confirmed it, or the message as it was before.
    pub fn overwrite(&mut self, m: &Message) -> Result<()> {
        let tx = self.db.transaction()?;
        if let Some(n) = tx.query_row("SELECT n FROM message WHERE id = ?", [&m.id], |r| r.get(0)).optional()? {
            delete_row(&tx, n)?;
        }
        put(&tx, m)?;
        tx.commit()
    }

    /// Stores the newest answers of a thread. With `all`, there are no others, so what is not among them was deleted.
    pub fn save_thread(&mut self, id: &str, answers: &[Message], all: bool) -> Result<()> {
        let from = if all { 0 } else { answers.iter().map(|m| m.ts + 1).min().unwrap_or(i64::MAX) };
        let to = answers.iter().map(|m| m.ts).max().unwrap_or(0);
        let gone: Vec<_> = self.thread(id)?.into_iter().filter(|m| (from..=to).contains(&m.ts) && !answers.iter().any(|a| a.id == m.id)).collect();
        let tx = self.db.transaction()?;
        for m in gone {
            if let Some(n) = tx.query_row("SELECT n FROM message WHERE id = ?", [&m.id], |r| r.get(0)).optional()? {
                delete_row(&tx, n)?;
            }
        }
        for m in answers {
            put(&tx, m)?;
        }
        tx.commit()
    }

    /// The last `limit` messages, oldest first. Stays inside the gapless stretch when there is one.
    pub fn latest(&self, rid: &str, limit: usize) -> Result<Vec<Message>> {
        self.before(rid, i64::MAX / SLOTS - 1, limit)
    }

    /// `limit` messages older than `ts`, oldest first.
    pub fn before(&self, rid: &str, ts: i64, limit: usize) -> Result<Vec<Message>> {
        let from = self.room(rid)?.and_then(|r| r.coverage).map_or(0, |c| c.from);
        let mut v: Vec<Message> = self.db.prepare_cached(&format!("SELECT {MESSAGE} FROM message m WHERE rid = ? AND n >= ? AND n < ? ORDER BY n DESC LIMIT ?"))?
            .query_map(params![rid, from * SLOTS, ts * SLOTS, limit as i64], message)?.collect::<Result<_>>()?;
        v.reverse();
        Ok(v)
    }

    /// Everything from `ts` on, oldest first, to show a search result in its place.
    pub fn since(&self, rid: &str, ts: i64, limit: usize) -> Result<Vec<Message>> {
        self.db.prepare_cached(&format!("SELECT {MESSAGE} FROM message m WHERE rid = ? AND n >= ? ORDER BY n LIMIT ?"))?
            .query_map(params![rid, ts * SLOTS, limit as i64], message)?.collect()
    }

    pub fn message(&self, id: &str) -> Result<Option<Message>> {
        self.db.prepare_cached(&format!("SELECT {MESSAGE} FROM message m WHERE id = ?"))?.query_row([id], message).optional()
    }

    /// The answers in a thread that are stored, oldest first.
    pub fn thread(&self, id: &str) -> Result<Vec<Message>> {
        self.db.prepare_cached(&format!("SELECT {MESSAGE} FROM message m WHERE thread = ? ORDER BY n"))?.query_map([id], message)?.collect()
    }

    pub fn message_count(&self) -> Result<i64> {
        self.db.query_row("SELECT count(*) FROM message", [], |r| r.get(0))
    }

    /// Newest matches first. Every word must appear; the last one may be unfinished. A single letter finds nothing.
    pub fn search(&self, typed: &str, limit: usize) -> Result<Vec<Hit>> {
        let Some(query) = fts_query(typed) else { return Ok(Vec::new()) };
        self.db.prepare_cached(&format!("SELECT {MESSAGE}, r.display, r.kind FROM message_text t JOIN message m ON m.n = t.rowid JOIN room r ON r.rid = m.rid
            WHERE t.message_text MATCH ? ORDER BY t.rowid DESC LIMIT ?"))?
            .query_map(params![query, limit as i64], |r| {
                Ok(Hit { message: message(r)?, room: r.get(11)?, kind: RoomKind::from_code(&r.get::<_, String>(12)?).unwrap_or(RoomKind::Channel) })
            })?.collect()
    }

    /// The same in one chat, the newest first.
    pub fn search_in(&self, rid: &str, typed: &str, limit: usize) -> Result<Vec<Message>> {
        let Some(query) = fts_query(typed) else { return Ok(Vec::new()) };
        // Most of what fits is in other chats, and the index tells that without reading those messages.
        self.db.prepare_cached(&format!("SELECT {MESSAGE} FROM (SELECT t.rowid n FROM message_text t WHERE t.message_text MATCH ?
                AND EXISTS (SELECT 1 FROM message x INDEXED BY message_by_room WHERE x.rid = ? AND x.n = t.rowid) ORDER BY t.rowid DESC LIMIT ?) f
            JOIN message m ON m.n = f.n ORDER BY m.n DESC"))?
            .query_map(params![query, rid, limit as i64], message)?.collect()
    }
}

fn written(alerts: &Alerts) -> String {
    if *alerts == Alerts::default() { String::new() } else { serde_json::to_string(alerts).unwrap_or_default() }
}

impl Room {
    /// As it stands in a link to one of its messages.
    pub fn path(&self) -> String {
        match self.kind {
            RoomKind::Channel => format!("channel/{}", self.name),
            RoomKind::Group => format!("group/{}", self.name),
            RoomKind::Direct => format!("direct/{}", self.rid),
        }
    }
}

fn room(r: &Row) -> Result<Room> {
    let coverage = match (r.get::<_, Option<i64>>(9)?, r.get::<_, Option<i64>>(10)?) {
        (Some(from), Some(to)) => Some(Coverage { from, to, has_older: r.get(11)? }),
        _ => None,
    };
    Ok(Room {
        rid: r.get(0)?, kind: RoomKind::from_code(&r.get::<_, String>(1)?).unwrap_or(RoomKind::Channel), name: r.get(2)?, display: r.get(3)?,
        other_uid: r.get(4)?, unread: r.get(5)?, mentions: r.get(6)?, alert: r.get(7)?, last_ts: r.get(8)?, coverage, team: r.get(12)?, favourite: r.get(13)?,
        topic: r.get(14)?, announcement: r.get(15)?, roles: r.get::<_, String>(16)?.split(',').filter(|r| !r.is_empty()).map(str::to_owned).collect(),
        alerts: serde_json::from_str(r.get_ref(17)?.as_str()?).unwrap_or_default(), whole: r.get(18)?,
    })
}

fn outgoing(r: &Row) -> Result<Outgoing> {
    Ok(Outgoing { id: r.get(0)?, rid: r.get(1)?, body: r.get(2)?, made: r.get(3)?, error: r.get(4)?, thread: r.get(5)?, quote: r.get(6)? })
}

fn put(db: &Connection, m: &Message) -> Result<()> {
    // Our own message came back, so it was sent. Its id is the one we gave it.
    db.prepare_cached("DELETE FROM outbox WHERE id = ?")?.execute([&m.id])?;
    let old: Option<(i64, i64, Option<String>)> = db.prepare_cached("SELECT n, updated_at, extra FROM message WHERE id = ?")?
        .query_row([&m.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    if let Some((n, updated_at, extra)) = old {
        // In direct chats the server first answers without the quote, and then sends the same version again with it.
        // The same for pins and stars of messages that an older version stored without them.
        let more_came = || {
            let old = extra.and_then(|e| serde_json::from_str::<Extra>(&e).ok()).unwrap_or_default();
            let pictured = |e: &Extra| e.cards.iter().any(|c| c.picture.is_some());
            !m.extra.cards.is_empty() && old.cards.is_empty() || pictured(&m.extra) && !pictured(&old) || !m.extra.links.is_empty() && old.links.is_empty() || m.extra.pinned && !old.pinned || !m.extra.starred.is_empty() && old.starred.is_empty()
        };
        if updated_at > m.updated_at || updated_at == m.updated_at && !more_came() {
            return Ok(()); // already have this version or a newer one
        }
        delete_row(db, n)?;
    }
    // Two messages can share a millisecond, so take the next free slot.
    let mut n = m.ts * SLOTS;
    while db.prepare_cached("SELECT 1 FROM message WHERE n = ?")?.exists([n])? {
        n += 1;
    }
    let extra = (m.extra != Extra::default()).then(|| serde_json::to_string(&m.extra).unwrap_or_default());
    db.prepare_cached("INSERT INTO message VALUES(?,?,?,?,?,?,?,?,?,?,?)")?
        .execute(params![n, m.id, m.rid, m.username, m.sender, m.body, m.system, m.edited, m.thread, m.updated_at, extra])?;
    if m.system.is_none() {
        db.prepare_cached("INSERT INTO person(username, name, seen) VALUES(?,?,?) ON CONFLICT(username) DO UPDATE SET name = excluded.name, seen = excluded.seen WHERE excluded.seen > seen")?
            .execute(params![m.username, m.sender, m.ts])?;
        db.prepare_cached("INSERT INTO message_text(rowid, body) VALUES(?, ?)")?.execute(params![n, fold(&m.all_text())])?;
    }
    Ok(())
}

fn delete_row(db: &Connection, n: i64) -> Result<()> {
    db.prepare_cached("DELETE FROM message_text WHERE rowid = ?")?.execute([n])?;
    db.prepare_cached("DELETE FROM message WHERE n = ?")?.execute([n])?;
    Ok(())
}

/// Lower case without accents, in any alphabet, so that "cafe" finds "Café".
pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).map(|c| if c == 'ς' { 'σ' } else { c }).collect()
}

fn fts_query(typed: &str) -> Option<String> {
    let folded = fold(typed);
    let mut words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut unfinished = typed.ends_with(|c: char| c.is_alphanumeric());
    // One letter could begin almost any word, so it waits for the next one.
    if unfinished && words.last().is_some_and(|w| w.chars().count() == 1) {
        words.pop();
        unfinished = false;
    }
    let (last, rest) = words.split_last()?;
    let mut q: String = rest.iter().map(|w| format!("\"{w}\" ")).collect();
    q.push_str(&format!("\"{last}\""));
    if unfinished {
        q.push('*');
    }
    Some(q)
}

// ---- encryption

fn connect(path: &Path, vault: Option<&Vault>) -> Result<Connection> {
    let db = Connection::open(path)?;
    if let Some(v) = vault {
        db.pragma_update(None, "key", v.database_key())?;
    }
    Ok(db)
}

/// An encrypted file, a new one and an empty one don't begin like this.
fn is_readable(path: &Path) -> bool {
    let mut start = [0; 16];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == *b"SQLite format 3\0"
}

/// Call it once at the start, before the database is opened. Encrypts one that an older version left readable, and
/// puts one aside that the key doesn't fit. Returns what the user should know.
pub(crate) fn protect(path: &Path, vault: &Vault) -> Option<String> {
    if is_readable(path) {
        return encrypt(path, vault).err().map(|e| format!("Your stored messages are not encrypted yet, because that failed: {e}. The next start tries again."));
    }
    let tried = connect(path, Some(vault)).and_then(|db| db.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(())));
    if tried.is_err_and(|e| e.sqlite_error_code() == Some(ErrorCode::NotADatabase)) {
        for end in ["-wal", "-shm", ""] {
            let _ = std::fs::rename(beside(path, end), beside(&path.with_file_name("chat-unreadable.sqlite"), end));
        }
        return Some("Windows has lost the key to the stored messages, so the app starts without them.".into());
    }
    None
}

/// SQLite's other files are named after the database.
fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// The original goes only once an encrypted copy has been compared with it.
fn encrypt(path: &Path, vault: &Vault) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let new = path.with_file_name("chat-new.sqlite");
    let clear = || for end in ["-journal", "-wal", "-shm", ""] { let _ = std::fs::remove_file(beside(&new, end)); };
    clear();
    let copied = copy_encrypted(path, &new, vault).and_then(|()| Ok(std::fs::rename(&new, path)?));
    if copied.is_err() {
        clear();
    }
    copied
}

fn copy_encrypted(path: &Path, new: &Path, vault: &Vault) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let old = connect(path, None)?;
    // Brings everything into the one file, and leaves no other that would be taken for part of the new one.
    let mode: String = old.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))?;
    if mode != "delete" || beside(path, "-wal").exists() {
        return Err("another program is using them".into());
    }
    let version: i64 = old.pragma_query_value(None, "user_version", |r| r.get(0))?;
    old.execute("ATTACH ? AS new KEY ?", params![new.to_str().ok_or("the folder has an unusual name")?, vault.database_key()])?;
    old.query_row("SELECT sqlcipher_export('new')", [], |_| Ok(()))?;
    old.pragma_update(Some("new"), "user_version", version)?;
    old.execute_batch("DETACH new")?;

    let copy = connect(new, Some(vault))?;
    let tables = |db: &Connection| db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND rootpage > 0 ORDER BY name")?.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>>>();
    let all = tables(&old)?;
    let mut same = tables(&copy)? == all && copy.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == version;
    for table in all {
        same = same && same_rows(&old, &copy, &table)?;
    }
    if same { Ok(()) } else { Err("the copy was not the same".into()) }
}

fn same_rows(a: &Connection, b: &Connection, table: &str) -> Result<bool> {
    let query = format!("SELECT * FROM \"{table}\"");
    let (mut a, mut b) = (a.prepare(&query)?, b.prepare(&query)?);
    let columns = a.column_count();
    let (mut a, mut b) = (a.query([])?, b.query([])?);
    loop {
        match (a.next()?, b.next()?) {
            (None, None) => return Ok(true),
            (Some(x), Some(y)) => for i in 0..columns {
                if x.get_ref(i)? != y.get_ref(i)? {
                    return Ok(false);
                }
            },
            _ => return Ok(false),
        }
    }
}

/// A readable copy, to look into what a test stored.
pub fn export(path: &Path, vault: &Vault, to: &Path) -> Result<()> {
    let db = connect(path, (!is_readable(path)).then_some(vault))?;
    db.execute("ATTACH ? AS readable KEY ''", [to.to_string_lossy()])?;
    db.query_row("SELECT sqlcipher_export('readable')", [], |_| Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, ts: i64, body: &str) -> Message {
        Message { id: id.into(), rid: "r".into(), ts, username: "bo".into(), sender: "Bo".into(), body: body.into(), updated_at: ts, ..Message::default() }
    }

    fn sub(rid: &str) -> Subscription {
        Subscription { rid: rid.into(), kind: RoomKind::Channel, name: rid.into(), display: rid.into(), unread: 0, mentions: 0, alert: false, open: true, favourite: false, roles: vec![], alerts: Alerts::default() }
    }

    fn store() -> Store {
        let mut s = Store::in_memory().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        s
    }

    fn ids(v: Vec<Message>) -> Vec<String> {
        v.into_iter().map(|m| m.id).collect()
    }

    fn found(s: &Store, q: &str) -> Vec<String> {
        s.search(q, 50).unwrap().into_iter().map(|h| h.message.id).collect()
    }

    #[test]
    fn search_finds_unfinished_words_accents_and_greek_newest_first() {
        let mut s = store();
        s.save_page("r", &[msg("a", 1, "the Printer in the café"), msg("b", 2, "printer screen"), msg("c", 3, "Καλημέρα σε όλους")], None, 100).unwrap();
        assert_eq!(found(&s, "prin"), ["b", "a"]);
        assert_eq!(found(&s, "screen print"), ["b"]);
        assert_eq!(found(&s, "CAFE"), ["a"]);
        assert_eq!(found(&s, "καλημερα"), ["c"]);
        assert_eq!(found(&s, "ΟΛΟΥΣ"), ["c"]);
        assert!(found(&s, "\" OR * (").is_empty());
        assert!(found(&s, "  ").is_empty());
        assert!(found(&s, "p").is_empty(), "one letter is not a search");
        assert_eq!(found(&s, "screen p"), ["b"]);
        assert!(found(&s, "rinter").is_empty(), "words match from their beginning");
    }

    #[test]
    fn files_reactions_and_threads_are_kept_and_file_names_are_found() {
        let mut s = store();
        let mut m = msg("a", 1, "");
        m.thread = Some("t".into());
        m.extra = Extra { files: vec![crate::model::File { name: "Price list.pdf".into(), path: "/file-upload/1/x".into(), ..Default::default() }], reactions: vec![(":tada:".into(), vec!["bo".into()])], replies: Some((2, 9)), ..Extra::default() };
        s.save_live(&m, true).unwrap();
        assert_eq!(s.latest("r", 1).unwrap(), [m.clone()]);
        assert_eq!((s.message("a").unwrap(), s.thread("t").unwrap()), (Some(m.clone()), vec![m]));
        assert!(s.message("t").unwrap().is_none() && s.thread("a").unwrap().is_empty());
        assert_eq!(found(&s, "price"), ["a"]);
    }

    #[test]
    fn edits_replace_and_old_versions_lose() {
        let mut s = store();
        s.save_page("r", &[msg("a", 1, "first")], None, 100).unwrap();
        let mut newer = msg("a", 1, "second");
        newer.updated_at = 9;
        s.save_live(&newer, true).unwrap();
        s.save_live(&msg("a", 1, "first"), true).unwrap();
        assert_eq!(s.latest("r", 10).unwrap()[0].body, "second");
        assert!(found(&s, "first").is_empty());
        assert_eq!(found(&s, "second"), ["a"]);
    }

    #[test]
    fn same_millisecond_messages_are_all_kept() {
        let mut s = store();
        s.save_page("r", &[msg("a", 5, "one"), msg("b", 5, "two"), msg("c", 5, "three")], None, 100).unwrap();
        assert_eq!(s.latest("r", 10).unwrap().len(), 3);
        assert!(s.latest("r", 10).unwrap().iter().all(|m| m.ts == 5));
    }

    #[test]
    fn a_new_page_removes_what_was_deleted_on_the_server() {
        let mut s = store();
        s.save_page("r", &[msg("a", 1, "a"), msg("b", 2, "b"), msg("c", 3, "c")], None, 100).unwrap();
        s.save_page("r", &[msg("a", 1, "a"), msg("c", 3, "c")], None, 100).unwrap();
        assert_eq!(ids(s.latest("r", 10).unwrap()), ["a", "c"]);
        assert!(found(&s, "b").is_empty());
    }

    #[test]
    fn a_live_message_during_a_fetch_is_not_mistaken_for_a_deleted_one() {
        let mut s = store();
        s.save_live(&msg("live", 9, "live"), false).unwrap();
        s.save_page("r", &[msg("a", 1, "a")], None, 100).unwrap();
        assert_eq!(ids(s.latest("r", 10).unwrap()), ["a", "live"]);
    }

    #[test]
    fn pages_join_and_gaps_hide_what_lies_behind_them() {
        let mut s = store();
        s.save_page("r", &[msg("c", 30, "c"), msg("d", 40, "d")], None, 2).unwrap();
        s.save_page("r", &[msg("a", 10, "old"), msg("b", 20, "b")], Some(30), 3).unwrap();
        let c = s.room("r").unwrap().unwrap().coverage.unwrap();
        assert_eq!((c.from, c.to, c.has_older), (0, 40, false));
        assert_eq!(ids(s.latest("r", 10).unwrap()), ["a", "b", "c", "d"]);
        // Offline for a long time: the newest page does not reach what we had.
        s.save_page("r", &[msg("x", 90, "x"), msg("y", 95, "y")], None, 2).unwrap();
        assert_eq!(ids(s.latest("r", 10).unwrap()), ["x", "y"]);
        assert_eq!(found(&s, "old"), ["a"], "older messages stay searchable");
        // Scrolling back closes the gap again.
        s.save_page("r", &[msg("a", 10, "old"), msg("b", 20, "b"), msg("c", 30, "c"), msg("d", 40, "d")], Some(90), 100).unwrap();
        assert_eq!(s.latest("r", 10).unwrap().len(), 6);
    }

    #[test]
    fn what_lies_behind_a_gap_is_not_fetched_twice() {
        let mut s = store();
        let covered = |s: &Store| { let c = s.room("r").unwrap().unwrap().coverage.unwrap(); (c.from, c.to, c.has_older) };
        s.save_page("r", &[msg("c", 30, "c"), msg("d", 40, "d")], None, 2).unwrap();
        s.save_page("r", &[msg("a", 10, "a")], Some(30), 2).unwrap();
        // Two gaps, one after the other. The longer stretch counts.
        s.save_page("r", &[msg("p", 60, "p"), msg("q", 65, "q")], None, 2).unwrap();
        s.save_page("r", &[msg("x", 90, "x"), msg("y", 95, "y")], None, 2).unwrap();
        assert_eq!(covered(&s), (90, 95, true));
        s.save_page("r", &[msg("q", 65, "q"), msg("u", 80, "u")], Some(90), 2).unwrap();
        assert_eq!(covered(&s), (65, 95, true));
        s.save_page("r", &[msg("d", 40, "d"), msg("p", 60, "p")], Some(65), 2).unwrap();
        assert_eq!(covered(&s), (0, 95, false), "the rest was there already");
        assert_eq!(ids(s.latest("r", 10).unwrap()), ["a", "c", "d", "p", "q", "u", "x", "y"]);
    }

    #[test]
    fn live_messages_only_extend_a_gapless_stretch() {
        let mut s = store();
        s.save_page("r", &[msg("a", 1, "a")], None, 100).unwrap();
        s.save_live(&msg("b", 5, "b"), false).unwrap();
        assert_eq!(s.room("r").unwrap().unwrap().coverage.unwrap().to, 1);
        s.save_live(&msg("c", 6, "c"), true).unwrap();
        assert_eq!(s.room("r").unwrap().unwrap().coverage.unwrap().to, 6);
    }

    #[test]
    fn leaving_a_chat_removes_its_messages() {
        let mut s = store();
        s.save_page("r", &[msg("a", 1, "secret")], None, 100).unwrap();
        s.keep_only(&[]).unwrap();
        assert!(s.rooms().unwrap().is_empty());
        assert_eq!(s.message_count().unwrap(), 0);
        assert!(found(&s, "secret").is_empty());
    }

    #[test]
    fn our_message_is_shown_once_and_only_until_it_is_confirmed() {
        let mut s = store();
        let mine = |id: &str| Outgoing { id: id.into(), rid: "r".into(), body: id.into(), made: 1, error: None, thread: None, quote: None };
        s.queue(&mine("x")).unwrap();
        s.queue(&mine("y")).unwrap();
        assert_eq!(s.next_outgoing().unwrap().unwrap().id, "x");
        s.save_live(&msg("x", 50, "x"), true).unwrap();
        assert_eq!(s.outbox("r").unwrap(), [mine("y")]);
        s.fail_outgoing("offline").unwrap();
        assert_eq!((s.next_outgoing().unwrap(), s.outbox("r").unwrap()[0].error.as_deref()), (None, Some("offline")));
        s.set_outgoing("y", None).unwrap();
        assert_eq!(s.next_outgoing().unwrap(), Some(mine("y")));
        // Sent after all: the history shows it, so it must not stay in the list as failed.
        s.set_outgoing("y", Some("no answer")).unwrap();
        s.save_page("r", &[msg("x", 50, "x"), msg("y", 60, "y")], None, 100).unwrap();
        assert_eq!(s.outbox("r").unwrap(), []);
    }

    #[test]
    fn searches_in_one_chat_only() {
        let mut s = store();
        s.save_subscriptions(&[sub("other")]).unwrap();
        s.save_live(&msg("a", 5, "the printer"), true).unwrap();
        s.save_live(&msg("b", 6, "a Printer again"), true).unwrap();
        s.save_live(&Message { rid: "other".into(), ..msg("c", 7, "printer elsewhere") }, true).unwrap();
        assert_eq!(ids(s.search_in("r", "print", 10).unwrap()), ["b", "a"]);
        assert_eq!(ids(s.search_in("r", "print", 1).unwrap()), ["b"]);
        assert!(s.search_in("r", " ", 10).unwrap().is_empty());
    }

    #[test]
    fn a_hidden_chat_keeps_its_messages() {
        let mut s = store();
        s.save_live(&msg("a", 5, "hello"), true).unwrap();
        s.show("r", false).unwrap();
        assert!(s.rooms().unwrap().is_empty());
        assert_eq!((s.hidden().unwrap()[0].rid.as_str(), found(&s, "hello")), ("r", vec!["a".to_owned()]));
        s.show("r", true).unwrap();
        assert_eq!((s.rooms().unwrap().len(), s.hidden().unwrap().len()), (1, 0));
    }

    #[test]
    fn a_card_stored_without_its_picture_gets_it_when_the_message_is_compared_again() {
        let mut s = Store::in_memory().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        let mut old = msg("a", 5, "");
        old.extra.cards = vec![crate::model::Card { title: "Cats".into(), ..Default::default() }];
        let mut new = old.clone();
        new.extra.cards[0].picture = Some(crate::model::Picture { path: "https://example.com/cats.gif".into(), width: 0, height: 0 });
        s.save_live(&old, true).unwrap();
        s.save_live(&new, true).unwrap();
        assert_eq!(s.message("a").unwrap().unwrap(), new);
    }

    #[test]
    fn a_quote_that_comes_after_the_message_is_kept() {
        let mut s = Store::in_memory().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        let bare = msg("a", 5, "[ ](http://x/direct/r?msg=q)\nI agree");
        let mut full = msg("a", 5, "I agree");
        full.extra.cards = vec![crate::model::Card { quoted: Some("q".into()), author: "bo".into(), text: "Shall we?".into(), ..Default::default() }];
        for order in [[&bare, &full], [&full, &bare]] {
            s.delete_message("a").unwrap();
            for m in order {
                s.save_live(m, true).unwrap();
            }
            assert_eq!(s.message("a").unwrap().unwrap(), full);
        }
    }

    #[test]
    fn unsent_messages_survive_a_newer_version_of_the_app() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE outbox(n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, rid TEXT NOT NULL, body TEXT NOT NULL, made INTEGER NOT NULL, error TEXT);
            CREATE TABLE message(n INTEGER PRIMARY KEY, id TEXT); INSERT INTO outbox VALUES(1, 'x', 'r', 'hello', 5, 'offline'); PRAGMA user_version = 1;").unwrap();
        let s = Store::prepare(db).unwrap();
        assert_eq!(s.outbox("r").unwrap(), [Outgoing { id: "x".into(), rid: "r".into(), body: "hello".into(), made: 5, error: Some("offline".into()), thread: None, quote: None }]);
        assert_eq!(s.message_count().unwrap(), 0);
    }

    #[test]
    fn a_team_is_known_by_its_room_and_an_older_file_learns_about_it() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&SCHEMA.replace(",\n  team INTEGER NOT NULL DEFAULT 0, favourite INTEGER NOT NULL DEFAULT 0", "")).unwrap();
        db.pragma_update(None, "user_version", VERSION).unwrap();
        db.execute_batch("INSERT INTO room(rid, kind, name, display, unread, mentions, alert, open) VALUES('r', 'p', 'r', 'r', 0, 0, 0, 1)").unwrap();
        let mut s = Store::prepare(db).unwrap();
        let info = |team| RoomInfo { rid: "r".into(), last_ts: None, uids: vec![], last_message: None, team, topic: None, announcement: None };
        let mut told = |team| { s.save_rooms(&[info(team)], "").unwrap(); s.rooms().unwrap()[0].team };
        assert_eq!([None, Some(true), None, Some(false)].map(&mut told), [false, true, true, false]);
        assert!(!s.rooms().unwrap()[0].favourite);
        s.save_subscriptions(&[Subscription { favourite: true, ..sub("r") }]).unwrap();
        assert!(s.room("r").unwrap().unwrap().favourite);
        s.favourite("r", false).unwrap();
        assert!(!s.rooms().unwrap()[0].favourite);
    }

    #[test]
    fn an_older_file_keeps_everything_and_learns_what_is_said_about_its_chats() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&SCHEMA.replace(",\n  topic TEXT NOT NULL DEFAULT '', announcement TEXT NOT NULL DEFAULT '', roles TEXT NOT NULL DEFAULT '', alerts TEXT NOT NULL DEFAULT ''", "")).unwrap();
        db.pragma_update(None, "user_version", VERSION).unwrap();
        assert!(!db.prepare("SELECT 1 FROM pragma_table_info('room') WHERE name = 'topic'").unwrap().exists([]).unwrap());
        db.execute_batch("INSERT INTO room(rid, kind, name, display, unread, mentions, alert, open, favourite) VALUES('r', 'p', 'r', 'Room', 3, 1, 1, 1, 1);
            INSERT INTO draft VALUES('r', 'half a thought'); INSERT INTO meta VALUES('uid', 'me')").unwrap();
        let mut s = Store::prepare(db).unwrap();
        let r = s.room("r").unwrap().unwrap();
        assert_eq!((r.display.as_str(), r.unread, r.favourite, r.topic.as_str(), r.announcement.as_str(), r.roles.len()), ("Room", 3, true, "", "", 0));
        assert_eq!((s.drafts().unwrap().len(), s.meta("uid").unwrap().as_deref()), (1, Some("me")));
        s.save_subscriptions(&[Subscription { roles: vec!["owner".into(), "leader".into()], ..sub("r") }]).unwrap();
        let info = |topic: Option<&str>| RoomInfo { rid: "r".into(), last_ts: None, uids: vec![], last_message: None, team: None, topic: topic.map(str::to_owned), announcement: topic.map(str::to_owned) };
        s.save_rooms(&[info(Some("Plans"))], "").unwrap();
        s.save_rooms(&[info(None)], "").unwrap();
        let r = s.room("r").unwrap().unwrap();
        assert_eq!((r.topic.as_str(), r.announcement.as_str(), r.roles), ("Plans", "Plans", vec!["owner".to_owned(), "leader".to_owned()]));
        s.describe("r", Detail::Announcement, "").unwrap();
        assert_eq!((s.rooms().unwrap()[0].topic.as_str(), s.rooms().unwrap()[0].announcement.as_str()), ("Plans", ""));
    }

    #[test]
    fn it_knows_where_someone_wrote_last() {
        let mut s = store();
        s.save_subscriptions(&[sub("q")]).unwrap();
        let by = |id: &str, rid: &str, ts, who: &str| Message { rid: rid.into(), username: who.into(), ..msg(id, ts, id) };
        for m in [by("1", "r", 10, "bo"), by("2", "r", 20, "bo"), by("3", "r", 30, "al"), by("4", "q", 5, "bo"), Message { system: Some("uj".into()), ..by("5", "q", 40, "bo") }] {
            s.save_live(&m, true).unwrap();
        }
        assert_eq!(s.wrote("bo").unwrap(), HashMap::from([("r".into(), 20), ("q".into(), 5)]));
        assert!(s.wrote("nobody").unwrap().is_empty());
    }

    #[test]
    fn a_thread_is_kept_as_the_server_has_it() {
        let mut s = Store::in_memory().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        let answer = |id: &str, ts: i64| Message { thread: Some("a".into()), ..msg(id, ts, id) };
        let ids = |s: &Store| s.thread("a").unwrap().into_iter().map(|m| m.id).collect::<Vec<_>>();
        s.save_thread("a", &[answer("1", 10), answer("2", 20), answer("3", 30)], true).unwrap();
        // One live message is newer than the answer from the server, which is no reason to drop it.
        s.save_live(&answer("4", 40), true).unwrap();
        s.save_thread("a", &[answer("1", 10), answer("3", 30)], true).unwrap();
        assert_eq!(ids(&s), ["1", "3", "4"]);
        s.save_thread("a", &[answer("3", 30), answer("4", 40)], false).unwrap();
        assert_eq!(ids(&s), ["1", "3", "4"], "older answers are not judged by the newest ones alone");
    }

    #[test]
    fn a_change_shows_at_once_and_can_be_taken_back() {
        let mut s = Store::in_memory().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        let before = msg("m", 10, "hello");
        s.save_live(&before, true).unwrap();
        let mut changed = before.clone();
        changed.react(":tada:", "me", true);
        changed.react(":tada:", "me", true);
        s.overwrite(&changed).unwrap();
        assert_eq!(s.message("m").unwrap().unwrap().extra.reactions, [(":tada:".to_owned(), vec!["me".to_owned()])]);
        s.overwrite(&before).unwrap();
        assert_eq!(s.message("m").unwrap(), Some(before));
        changed.react(":tada:", "me", false);
        assert!(changed.extra.reactions.is_empty());
    }

    #[test]
    fn people_are_found_by_any_part_of_their_name() {
        let mut s = Store::in_memory().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        let person = |username: &str, name: &str| Person { username: username.into(), name: name.into(), uid: "u".into() };
        s.save_people(&[person("maria.k", "Μαρία Καλή"), person("mark", "Mark Twain"), person("bo", "Bo Markson"), person("zoe", "Zoë Example")]).unwrap();
        s.save_live(&Message { username: "bo".into(), sender: "Bo Markson".into(), ..msg("1", 10, "hi") }, true).unwrap();
        let found = |typed: &str| s.people(typed, 8).unwrap().into_iter().map(|p| p.username).collect::<Vec<_>>();
        assert_eq!(found("mar"), ["maria.k", "mark", "bo"]);
        assert_eq!((found("μαρια"), found("zoe ex"), found("twain m"), found("ark")), (vec!["maria.k".into()], vec!["zoe".into()], vec!["mark".into()], vec![]));
        assert_eq!(found("").first().map(String::as_str), Some("bo"), "who wrote last");
        assert_eq!(s.people("bo", 1).unwrap()[0].uid, "u", "a message does not make us forget the id");
    }

    #[test]
    fn marks_and_drafts_are_kept() {
        let s = store();
        assert_eq!(s.mark("r", (0, 0, true)).unwrap(), Some((0, 0, false)));
        assert_eq!(s.mark("r", (0, 0, false)).unwrap(), Some((0, 0, true)));
        s.set_draft("r", "half a").unwrap();
        s.set_draft("r", "half a line").unwrap();
        assert_eq!(s.drafts().unwrap(), [("r".to_owned(), "half a line".to_owned())]);
        s.set_draft("r", "").unwrap();
        assert!(s.drafts().unwrap().is_empty());
    }

    #[test]
    fn what_the_user_wants_to_be_told_is_kept_and_decides_what_is_shown() {
        let mut s = store();
        let of = |alerts: &Alerts| Subscription { unread: 5, mentions: 2, alert: true, alerts: alerts.clone(), ..sub("r") };
        let muted = Alerts { muted: true, ..Alerts::default() };
        s.save_subscriptions(&[of(&muted)]).unwrap();
        let r = s.room("r").unwrap().unwrap();
        assert_eq!((r.alerts.muted, r.count(), r.loud(), r.is_new(), r.stands_out()), (true, 5, 2, true, true));
        assert!(!Room { mentions: 0, ..r }.stands_out());
        let show = |hide_mentions| {
            s.set_alerts("r", &Alerts { hide_unread: true, hide_mentions, ..Alerts::default() }).unwrap();
            let r = &s.rooms().unwrap()[0];
            (r.count(), r.loud(), r.is_new(), r.unread)
        };
        assert_eq!((show(false), show(true)), ((2, 2, true, 5), (0, 0, false, 5)));
        assert_eq!(s.preferences().unwrap(), Preferences::default());
        let p = Preferences { words: vec!["tea".into()], ..Preferences::default() };
        s.set_preferences(&p).unwrap();
        assert_eq!(s.preferences().unwrap(), p);
    }

    #[test]
    fn logging_out_forgets_everything() {
        let mut s = store();
        s.set_meta("uid", "me").unwrap();
        s.save_page("r", &[msg("a", 1, "secret")], None, 100).unwrap();
        s.clear().unwrap();
        s.save_subscriptions(&[sub("r")]).unwrap();
        assert!(found(&s, "secret").is_empty());
        assert_eq!(s.meta("uid").unwrap(), None);
    }

    #[test]
    fn a_readable_database_is_encrypted_with_everything_in_it() {
        let d = crate::vault::test_folder("encrypt");
        let (path, vault) = (d.join("chat.sqlite"), Vault::open(&d).unwrap());
        assert_eq!(protect(&path, &vault), None, "nothing stored yet");
        let _ = std::fs::remove_file(&path);
        let m = msg("a", 5, "the word is xylophone");
        {
            let mut old = Store::open_readable(&path).unwrap();
            old.save_subscriptions(&[sub("r")]).unwrap();
            old.save_page("r", std::slice::from_ref(&m), None, 50).unwrap();
            old.set_draft("r", "half a thought").unwrap();
            old.db.execute("INSERT INTO outbox(id, rid, body, made) VALUES('x', 'r', 'unsent', 7)", []).unwrap();
            // As after a crash: the last changes are still in the other file.
            std::fs::create_dir(d.join("crash")).unwrap();
            for end in ["", "-wal"] { std::fs::copy(beside(&path, end), beside(&d.join("crash/chat.sqlite"), end)).unwrap(); }
        }
        for path in [path, d.join("crash/chat.sqlite")] {
            assert!(is_readable(&path));
            assert_eq!(protect(&path, &vault), None);
            // As an older version left it: encrypted, and without what is said about a chat.
            Store::open(&path, &vault).unwrap().db.execute_batch("ALTER TABLE room DROP COLUMN topic; ALTER TABLE room DROP COLUMN announcement; ALTER TABLE room DROP COLUMN roles; ALTER TABLE room DROP COLUMN alerts").unwrap();
            let s = Store::open(&path, &vault).unwrap();
            assert_eq!((s.rooms().unwrap().len(), s.room("r").unwrap().unwrap().topic.as_str()), (1, ""));
            assert_eq!((s.latest("r", 9).unwrap(), s.search("xylo", 9).unwrap().len()), (vec![m.clone()], 1));
            assert_eq!((s.drafts().unwrap().len(), s.outbox("r").unwrap()[0].body.as_str()), (1, "unsent"));
            assert_eq!(s.db.query_row("PRAGMA cipher_provider", [], |r| r.get::<_, String>(0)).unwrap(), "cng", "Windows does the work");
            drop(s);
            let folder = path.parent().unwrap();
            for f in std::fs::read_dir(folder).unwrap().flatten().filter(|f| f.path().is_file()) {
                let bytes = std::fs::read(f.path()).unwrap();
                assert!(!bytes.starts_with(b"SQLite") && !["xylophone", "thought", "unsent"].iter().any(|w| bytes.windows(w.len()).any(|b| b == w.as_bytes())), "{:?}", f.path());
            }
            assert_eq!(protect(&path, &vault), None, "nothing left to do");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_original_stays_while_it_can_not_be_encrypted() {
        let d = crate::vault::test_folder("busy");
        let (path, vault) = (d.join("chat.sqlite"), Vault::open(&d).unwrap());
        let mut busy = Store::open_readable(&path).unwrap();
        busy.save_page("r", &[msg("a", 5, "hello")], None, 50).unwrap();
        assert!(protect(&path, &vault).unwrap().contains("another program") || is_readable(&path));
        assert!(is_readable(&path) && !d.join("chat-new.sqlite").exists());
        assert_eq!(Store::open(&path, &vault).unwrap().message_count().unwrap(), 1);
        drop(busy);
        assert_eq!((protect(&path, &vault), is_readable(&path)), (None, false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn without_its_key_a_database_is_put_aside() {
        let d = crate::vault::test_folder("aside");
        let path = d.join("chat.sqlite");
        Store::open(&path, &Vault::open(&d).unwrap()).unwrap().set_meta("a", "b").unwrap();
        std::fs::remove_file(d.join("key")).unwrap();
        let vault = Vault::open(&d).unwrap();
        assert!(protect(&path, &vault).is_some() && d.join("chat-unreadable.sqlite").exists());
        assert_eq!(Store::open(&path, &vault).unwrap().meta("a").unwrap(), None);
        assert_eq!(protect(&path, &vault), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
