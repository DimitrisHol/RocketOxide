//! The few things version 1 knows about, read from the server's JSON.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoomKind {
    Channel,
    Group,
    Direct,
}

impl RoomKind {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "c" => Some(Self::Channel),
            "p" => Some(Self::Group),
            "d" => Some(Self::Direct),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Channel => "c",
            Self::Group => "p",
            Self::Direct => "d",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Offline,
    Online,
    Away,
    Busy,
}

impl Status {
    pub fn from_name(name: &str) -> Self {
        match name {
            "online" => Self::Online,
            "away" => Self::Away,
            "busy" => Self::Busy,
            _ => Self::Offline,
        }
    }

    /// The live connection sends statuses as numbers.
    pub fn from_number(n: i64) -> Self {
        match n {
            1 => Self::Online,
            2 => Self::Away,
            3 => Self::Busy,
            _ => Self::Offline,
        }
    }
}

/// One line of the chat list, from the user's own subscription.
#[derive(Clone, Debug, PartialEq)]
pub struct Subscription {
    pub rid: String,
    pub kind: RoomKind,
    pub name: String,
    pub display: String,
    pub unread: i64,
    pub mentions: i64,
    pub alert: bool,
    /// False when the user has hidden the chat from their list.
    pub open: bool,
}

impl Subscription {
    pub fn parse(v: &Value) -> Option<Self> {
        let name = text(v, "name").unwrap_or_default();
        let display = text(v, "fname").filter(|s| !s.is_empty()).unwrap_or_else(|| name.clone());
        Some(Self {
            rid: text(v, "rid")?,
            kind: RoomKind::from_code(v["t"].as_str()?)?,
            name,
            display,
            unread: v["unread"].as_i64().unwrap_or(0),
            mentions: v["userMentions"].as_i64().unwrap_or(0),
            alert: v["alert"].as_bool().unwrap_or(false),
            open: v["open"].as_bool().unwrap_or(true),
        })
    }
}

/// What the room itself adds: when it last had a message and who is in a direct chat.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomInfo {
    pub rid: String,
    pub last_ts: Option<i64>,
    pub uids: Vec<String>,
    pub last_message: Option<Message>,
}

impl RoomInfo {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self {
            rid: text(v, "_id")?,
            last_ts: time(&v["lm"]),
            uids: v["uids"].as_array().map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            last_message: Message::parse(&v["lastMessage"]),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: String,
    pub rid: String,
    /// Milliseconds since 1970.
    pub ts: i64,
    pub username: String,
    pub sender: String,
    pub body: String,
    /// Set for notices such as "joined the channel".
    pub system: Option<String>,
    pub edited: bool,
    pub in_thread: bool,
    pub updated_at: i64,
}

impl Message {
    pub fn parse(v: &Value) -> Option<Self> {
        let ts = time(&v["ts"])?;
        let username = text(&v["u"], "username")?;
        let mut body = text(v, "msg").unwrap_or_default();
        for name in attachment_names(v) {
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str(&format!("[file: {name}]"));
        }
        Some(Self {
            id: text(v, "_id")?,
            rid: text(v, "rid")?,
            ts,
            sender: text(&v["u"], "name").filter(|s| !s.is_empty()).unwrap_or_else(|| username.clone()),
            username,
            body,
            system: text(v, "t").filter(|t| t != "e2e" && t != "discussion-created"),
            edited: !v["editedAt"].is_null(),
            in_thread: v["tmid"].is_string(),
            updated_at: time(&v["_updatedAt"]).unwrap_or(ts),
        })
    }

    /// What to show for notices, which carry a name or nothing in their text.
    pub fn notice(&self) -> Option<String> {
        let who = &self.sender;
        Some(match self.system.as_deref()? {
            "uj" | "ujt" => format!("{who} joined"),
            "ul" | "ult" => format!("{who} left"),
            "au" | "added-user-to-team" => format!("{who} added {}", self.body),
            "ru" | "removed-user-from-team" => format!("{who} removed {}", self.body),
            "rm" => "Message removed".to_owned(),
            "r" => format!("{who} renamed the chat to {}", self.body),
            "room_changed_topic" => format!("{who} changed the topic to {}", self.body),
            "message_pinned" => format!("{who} pinned a message"),
            other => format!("{who}: {}", other.replace(['_', '-'], " ")),
        })
    }
}

fn attachment_names(v: &Value) -> Vec<String> {
    let files: Vec<String> = v["files"].as_array().into_iter().flatten()
        .filter(|f| !f["name"].as_str().unwrap_or("").starts_with("thumb-"))
        .filter_map(|f| text(f, "name")).collect();
    if !files.is_empty() {
        return files;
    }
    text(&v["file"], "name").into_iter().collect()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(str::to_owned)
}

/// REST sends "2026-12-22T20:41:50.098Z"; the live connection sends {"$date": 1798...}.
pub fn time(v: &Value) -> Option<i64> {
    if let Some(ms) = v["$date"].as_i64() {
        return Some(ms);
    }
    parse_iso(v.as_str()?)
}

fn parse_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || !s.is_ascii() || !s.ends_with('Z') {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let ms = if b[19] == b'.' { format!("{:0<3}", &s[20..s.len() - 1]).get(..3)?.parse::<i64>().ok()? } else { 0 };
    // Days since 1970 for a civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((((days * 24 + h) * 60 + mi) * 60 + sec) * 1000 + ms)
}

pub fn to_iso(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
}

/// Year, month and day for a number of days since 1970.
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dates_survive_both_directions() {
        assert_eq!(time(&json!("1970-01-01T00:00:00.000Z")), Some(0));
        assert_eq!(time(&json!("2024-02-29T12:30:45.678Z")), Some(1_709_209_845_678));
        assert_eq!(time(&json!({"$date": 42})), Some(42));
        assert_eq!(time(&json!("rubbish")), None);
        for ms in [0, 951_782_400_000, 1_709_209_845_678, 1_798_000_000_001] {
            assert_eq!(time(&json!(to_iso(ms))), Some(ms));
        }
    }

    #[test]
    fn reads_a_message_and_its_file() {
        let m = Message::parse(&json!({"_id":"a","rid":"r","ts":{"$date":5},"msg":"hi","u":{"username":"bo","name":"Bo B"},
            "files":[{"name":"menu.pdf"},{"name":"thumb-menu.pdf"}],"editedAt":{"$date":6}})).unwrap();
        assert_eq!((m.body.as_str(), m.sender.as_str(), m.edited), ("hi\n[file: menu.pdf]", "Bo B", true));
        assert!(Message::parse(&json!({"_id":"a"})).is_none());
    }

    #[test]
    fn skips_chat_types_we_do_not_show() {
        assert!(Subscription::parse(&json!({"rid":"r","t":"l","name":"livechat"})).is_none());
        let s = Subscription::parse(&json!({"rid":"r","t":"d","name":"bo","fname":"Bo B","unread":2})).unwrap();
        assert_eq!((s.display.as_str(), s.unread, s.open), ("Bo B", 2, true));
    }
}
