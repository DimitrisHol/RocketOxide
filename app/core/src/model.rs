//! The few things version 1 knows about, read from the server's JSON.

use crate::alerts::Alerts;
use reqwest::Url;
use serde::{Deserialize, Serialize};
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

    pub fn name(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Away => "away",
            Self::Busy => "busy",
            Self::Offline => "offline",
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

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub username: String,
    pub name: String,
    /// Empty when we only know them from a message.
    pub uid: String,
}

impl Person {
    pub fn parse(v: &Value) -> Option<Self> {
        let username = text(v, "username").filter(|u| !u.is_empty())?;
        Some(Self { name: text(v, "name").filter(|n| !n.is_empty()).unwrap_or_else(|| username.clone()), uid: text(v, "_id").unwrap_or_default(), username })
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
    pub favourite: bool,
    /// The user's own roles in this chat.
    pub roles: Vec<String>,
    pub alerts: Alerts,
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
            favourite: v["f"].as_bool().unwrap_or(false),
            roles: words(&v["roles"]),
            alerts: Alerts::parse(v),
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
    /// Whether it is the main room of a team. `None` when we were not told.
    pub team: Option<bool>,
    /// Empty when there is none, and `None` when we were not told.
    pub topic: Option<String>,
    pub announcement: Option<String>,
}

impl RoomInfo {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self {
            rid: text(v, "_id")?,
            last_ts: time(&v["lm"]),
            uids: v["uids"].as_array().map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            last_message: Message::parse(&v["lastMessage"]),
            team: Some(v["teamMain"].as_bool().unwrap_or(false)),
            topic: Some(text(v, "topic").unwrap_or_default()),
            announcement: Some(text(v, "announcement").unwrap_or_default()),
        })
    }
}

/// The two texts about a chat that can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Topic,
    Announcement,
}

/// The roles in a chat that the app shows and can change, the highest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Owner,
    Moderator,
    Leader,
}

impl Role {
    pub const ALL: [Self; 3] = [Self::Owner, Self::Moderator, Self::Leader];

    fn from_code(code: &str) -> Option<Self> {
        match code {
            "owner" => Some(Self::Owner),
            "moderator" => Some(Self::Moderator),
            "leader" => Some(Self::Leader),
            _ => None,
        }
    }
}

/// Who is in a chat with several people.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roster {
    /// Up to a few hundred of them.
    pub people: Vec<(Person, Status)>,
    pub total: usize,
    /// The roles of those who have one, by user id.
    pub roles: Vec<(String, Vec<Role>)>,
}

impl Roster {
    /// From the answer of `channels.roles`.
    pub fn parse_roles(answer: &Value) -> Vec<(String, Vec<Role>)> {
        list(&answer["roles"]).filter_map(|v| {
            let roles: Vec<Role> = list(&v["roles"]).filter_map(|r| Role::from_code(r.as_str()?)).collect();
            Some((text(&v["u"], "_id")?, roles)).filter(|(_, r)| !r.is_empty())
        }).collect()
    }
}

/// What the app may want to know whether the user is allowed to do in a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    EditRoom,
    SetOwner,
    SetModerator,
    SetLeader,
    PinMessage,
}

impl Right {
    const ALL: [(Self, &str); 5] = [(Self::EditRoom, "edit-room"), (Self::SetOwner, "set-owner"), (Self::SetModerator, "set-moderator"), (Self::SetLeader, "set-leader"), (Self::PinMessage, "pin-message")];
}

/// The user's own roles on the whole server, and which roles may do the things in [`Right`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rights {
    mine: Vec<String>,
    by: [Vec<String>; 5],
}

impl Rights {
    pub fn new(me: &Value, grants: &Grants) -> Self {
        Self { mine: words(&me["roles"]), by: grants.by.clone() }
    }

    /// `in_chat` are the user's own roles in the chat in question.
    pub fn may(&self, right: Right, in_chat: &[String]) -> bool {
        self.by[right as usize].iter().any(|r| self.mine.contains(r) || in_chat.contains(r))
    }
}

/// Which roles may do the things in [`Right`]. The server's whole list has some thousand entries, so this is kept,
/// and from then on it is asked only for what changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grants {
    by: [Vec<String>; 5],
    /// The newest change in it, in milliseconds since 1970. 0 if nothing is known yet.
    pub newest: i64,
}

impl Grants {
    /// Takes over an answer of `permissions.listAll`: everything, or what changed.
    pub fn update(&mut self, answer: &Value) {
        let place = |p: &Value| Right::ALL.iter().position(|(_, name)| p["_id"] == *name);
        for p in list(&answer["update"]) {
            self.newest = self.newest.max(time(&p["_updatedAt"]).unwrap_or(0));
            if let Some(i) = place(p) {
                self.by[i] = words(&p["roles"]);
            }
        }
        for p in list(&answer["remove"]) {
            self.newest = self.newest.max(time(&p["_deletedAt"]).unwrap_or(0));
            if let Some(i) = place(p) {
                self.by[i].clear();
            }
        }
    }
}

/// A pop-up the server says this user should get. It follows the user's own notification settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    pub rid: String,
    pub title: String,
    pub text: String,
    /// Who wrote it: the username, and the name to show.
    pub from: Option<(String, String)>,
}

impl Notification {
    pub fn parse(v: &Value) -> Option<Self> {
        let (sender, some) = (&v["payload"]["sender"], |v: &Value, key| text(v, key).filter(|t| !t.is_empty()));
        let from = some(sender, "username").map(|username| (username.clone(), some(sender, "name").unwrap_or(username)));
        Some(Self { rid: some(&v["payload"], "rid")?, title: text(v, "title").unwrap_or_default(), text: text(v, "text").unwrap_or_default(), from })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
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
    /// The message this one answers in a thread.
    pub thread: Option<String>,
    pub updated_at: i64,
    pub extra: Extra,
}

/// What a message carries besides its text. Most carry nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extra {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<Card>,
    /// Each emoji with the usernames of who used it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<(String, Vec<String>)>,
    /// How many answers its thread has, and when the last one came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replies: Option<(i64, i64)>,
    /// What the server found out about the links in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The ids of those who starred it. The server tells live messages about everybody's stars.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub starred: Vec<String>,
    /// For the notice that a message was pinned: when that one was written, and by whom. The server does not send
    /// the message itself again then.
    #[serde(skip)]
    pub pin_of: Option<(i64, String)>,
}

impl Extra {
    /// The quoted messages.
    pub fn quotes(&self) -> impl Iterator<Item = &Card> {
        self.cards.iter().filter(|c| c.quoted.is_some())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub name: String,
    /// Where the original is, as the server wrote it.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
}

/// The version of a picture that is shown in the chat, usually smaller than the original.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub path: String,
    /// Zero when the server doesn't say.
    pub width: u32,
    pub height: u32,
}

/// A link in a message, with what its preview shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub site: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// The address of its picture. Empty when it has none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// The link is a picture or a GIF, which shows by itself instead of a card.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub picture: bool,
    /// Of the picture, zero when the server doesn't say.
    pub width: u32,
    pub height: u32,
}

/// A message has no more previews than this.
const PREVIEWS: usize = 3;

/// Giphy offers every GIF at this height too, which is plenty here and a fraction of the size.
const SMALL_GIF: u32 = 200;

impl Link {
    fn parse(v: &Value) -> Option<Self> {
        let address = text(v, "url")?;
        let url = Url::parse(&address).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
        if v["ignoreParse"] == true {
            return None; // a link to a message, which is shown as a quote
        }
        let meta = &v["meta"];
        let first = |keys: &[&str]| keys.iter().find_map(|k| text(meta, k).filter(|s| !s.trim().is_empty()));
        let line = |keys: &[&str], most: usize| first(keys).map_or_else(String::new, |s| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect());
        let host = url.host_str()?.to_owned();
        let kind = v["headers"]["contentType"].as_str().unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        // The server's lookup of a picture finds no page, only what kind of file it is.
        let file = matches!(kind.as_str(), "image/gif" | "image/png" | "image/jpeg" | "image/webp");
        let image = if file {
            Some(url.clone())
        } else {
            first(&["ogImage", "twitterImage", "msapplicationTileImage", "oembedThumbnailUrl"]).and_then(|i| url.join(i.trim()).ok())
        };
        let gif_site = ["giphy.com", "tenor.com"].iter().any(|s| host == *s || host.ends_with(&format!(".{s}")));
        let side = |keys: &[&str]| first(keys).and_then(|n| n.parse::<u32>().ok()).filter(|_| !file).unwrap_or(0);
        let (mut width, mut height) = (side(&["ogImageWidth", "oembedThumbnailWidth"]), side(&["ogImageHeight", "oembedThumbnailHeight"]));
        let image = image.map(|i| {
            let small;
            (small, width, height) = lighter(i, width, height);
            small
        });
        let picture = image.is_some() && (file || gif_site);
        let mut title = line(&["ogTitle", "twitterTitle", "pageTitle", "oembedTitle", "title"], 200);
        if file {
            title = url.path_segments().and_then(|mut p| p.next_back()).unwrap_or("").to_owned();
        }
        if title.is_empty() && !picture {
            return None;
        }
        let site = Some(line(&["ogSiteName", "oembedProviderName"], 60)).filter(|s| !s.is_empty()).unwrap_or_else(|| host.strip_prefix("www.").unwrap_or(&host).to_owned());
        let about = if file { String::new() } else { line(&["ogDescription", "twitterDescription", "description"], 300) };
        Some(Self { url: address, site, title, about, image: image.unwrap_or_default(), picture, width, height })
    }
}

/// The links of a message that get a preview. Those to the server itself, at any of its addresses, get none.
pub fn previews<'a>(links: &'a [Link], own: &[String]) -> impl Iterator<Item = &'a Link> {
    links.iter().filter(|l| elsewhere(&l.url, own)).take(PREVIEWS)
}

/// Whether an address is one of another server than ours.
pub fn elsewhere(address: &str, own: &[String]) -> bool {
    let server = |address: &str| Url::parse(address).ok().and_then(|u| Some((u.host_str()?.to_owned(), u.port())));
    server(address).is_some_and(|s| !own.iter().any(|a| server(a).as_ref() == Some(&s)))
}

/// The picture to fetch for one at this address, with the size it then has.
fn lighter(image: Url, width: u32, height: u32) -> (String, u32, u32) {
    match smaller(&image) {
        Some(small) if height > SMALL_GIF => (small, (u64::from(width) * u64::from(SMALL_GIF) / u64::from(height)) as u32, SMALL_GIF),
        Some(small) => (small, width, height),
        None => (image.into(), width, height),
    }
}

/// The smaller GIF of one at Giphy.
fn smaller(image: &Url) -> Option<String> {
    let host = image.host_str()?;
    let giphy = host == "i.giphy.com" || host.starts_with("media") && host.ends_with(".giphy.com");
    let (path, name) = image.path().rsplit_once('/')?;
    (giphy && matches!(name, "giphy.gif" | "giphy.webp")).then(|| {
        let mut small = image.clone();
        small.set_path(&format!("{path}/{SMALL_GIF}.gif"));
        small.set_query(None);
        small.into()
    })
}

/// A quoted message, or what a bot attached to its message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    /// The quoted message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quoted: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Where a quoted message is from, as its link says: "channel/name", "group/name" or "direct/id".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    /// What a quoted message had attached.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    /// A picture from elsewhere, such as the GIF of the Giphy app. Its path is a whole address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
}

impl Card {
    /// Its picture from elsewhere, to be shown like the preview of a link. An older version stored no address for it,
    /// which leaves a link that is a picture file itself.
    pub fn pictured(&self) -> Option<Link> {
        let (image, width, height) = match &self.picture {
            Some(p) => (p.path.clone(), p.width, p.height),
            None => {
                let url = web_address(&self.link).filter(|u| {
                    let path = u.path().to_ascii_lowercase();
                    !path.contains("/file-upload/") && [".gif", ".png", ".jpg", ".jpeg", ".webp"].iter().any(|end| path.ends_with(end))
                })?;
                lighter(url, 0, 0)
            }
        };
        let url = if self.link.is_empty() { image.clone() } else { self.link.clone() };
        Some(Link { url, image, picture: true, width, height, ..Link::default() })
    }
}

fn web_address(address: &str) -> Option<Url> {
    Url::parse(address).ok().filter(|u| matches!(u.scheme(), "http" | "https"))
}

/// A GIF the server offers for /giphy.
#[derive(Clone, Debug, PartialEq)]
pub struct Gif {
    pub id: String,
    /// The address of its small version, which the server wants back to know what to send.
    pub url: String,
}

impl Gif {
    /// From the answer of `commands.preview`, which has no preview at all when there is nothing.
    pub fn parse_list(answer: &Value) -> Vec<Self> {
        list(&answer["preview"]["items"]).filter(|i| i["type"] == "image").filter_map(|i| {
            Some(Self { id: text(i, "id").filter(|id| !id.is_empty())?, url: text(i, "value").filter(|v| web_address(v).is_some())? })
        }).collect()
    }

    /// Whether the answer of `commands.list` has a /giphy that offers GIFs.
    pub fn offered(answer: &Value) -> bool {
        list(&answer["commands"]).any(|c| c["command"] == "giphy" && c["providesPreview"] == true)
    }
}

/// Stands for the text of a message that the app can't decrypt.
const ENCRYPTED: &str = "[encrypted message]";

impl Message {
    pub fn parse(v: &Value) -> Option<Self> {
        let ts = time(&v["ts"])?;
        let username = text(&v["u"], "username")?;
        let kind = text(v, "t");
        // We can't decrypt these yet, and what they hold instead is unreadable.
        let secret = kind.as_deref() == Some("e2e");
        let mut body = if secret { ENCRYPTED.to_owned() } else { text(v, "msg").unwrap_or_default() };
        let mut extra = Extra { replies: v["tcount"].as_i64().filter(|n| *n > 0).map(|n| (n, time(&v["tlm"]).unwrap_or(ts))), ..Extra::default() };
        for a in list(&v["attachments"]).filter(|_| !secret) {
            match File::parse(a) {
                Some(f) => {
                    // Older servers keep what was written with a file here.
                    if let Some(d) = text(a, "description").filter(|d| !d.is_empty() && *d != body) {
                        add_line(&mut body, &d);
                    }
                    extra.files.push(f);
                }
                None => extra.cards.extend(Card::parse(a)),
            }
        }
        // A quote starts with a link to the message, which is shown as a card instead.
        while extra.cards.iter().any(|c| c.quoted.is_some()) && body.starts_with("[ ](") {
            let Some(end) = body.find(')') else { break };
            body = body[end + 1..].trim_start().to_owned();
        }
        extra.links = list(&v["urls"]).filter(|_| !secret).filter_map(Link::parse).collect();
        extra.pinned = v["pinned"] == true;
        extra.starred = list(&v["starred"]).filter_map(|s| text(s, "_id")).collect();
        if kind.as_deref() == Some("message_pinned") {
            extra.pin_of = time(&v["attachments"][0]["ts"]).zip(text(&v["attachments"][0], "author_name"));
        }
        for (emoji, who) in v["reactions"].as_object().into_iter().flatten() {
            extra.reactions.push((emoji.clone(), list(&who["usernames"]).filter_map(|u| u.as_str().map(str::to_owned)).collect()));
        }
        Some(Self {
            id: text(v, "_id")?,
            rid: text(v, "rid")?,
            ts,
            sender: text(&v["u"], "name").filter(|s| !s.is_empty()).unwrap_or_else(|| username.clone()),
            username,
            body,
            system: kind.filter(|t| t != "e2e"),
            edited: !v["editedAt"].is_null(),
            thread: text(v, "tmid"),
            updated_at: time(&v["_updatedAt"]).unwrap_or(ts),
            extra,
        })
    }

    /// Notices have nothing to pass on, and an encrypted one can't be read here.
    pub fn can_forward(&self) -> bool {
        self.system.is_none() && self.body != ENCRYPTED
    }

    /// Whether it is pinned, or with `star`, whether this user has starred it.
    pub fn is_kept(&self, star: bool, uid: &str) -> bool {
        if star { self.extra.starred.iter().any(|s| s == uid) } else { self.extra.pinned }
    }

    /// Pins or unpins it, or with `star` adds or takes back this user's star.
    pub fn keep(&mut self, star: bool, uid: &str, on: bool) {
        if !star {
            self.extra.pinned = on;
            return;
        }
        self.extra.starred.retain(|s| s != uid);
        if on {
            self.extra.starred.push(uid.to_owned());
        }
    }

    /// Adds or takes back a reaction.
    pub fn react(&mut self, emoji: &str, who: &str, on: bool) {
        let all = &mut self.extra.reactions;
        match all.iter_mut().find(|(e, _)| e == emoji) {
            Some((_, names)) => {
                names.retain(|n| n != who);
                if on {
                    names.push(who.to_owned());
                }
            }
            None if on => all.push((emoji.to_owned(), vec![who.to_owned()])),
            None => {}
        }
        all.retain(|(_, names)| !names.is_empty());
    }

    /// Everything in it that can be read, for searching and for one-line previews.
    pub fn all_text(&self) -> String {
        let mut all = self.body.clone();
        for f in &self.extra.files {
            add_line(&mut all, &format!("[file: {}]", f.name));
        }
        // A quote is the text of another message, which is found by itself.
        for c in self.extra.cards.iter().filter(|c| c.quoted.is_none()) {
            for t in [&c.author, &c.title, &c.text] {
                add_line(&mut all, t);
            }
        }
        all
    }

    /// What to show for notices, which carry a name or nothing in their text.
    pub fn notice(&self) -> Option<String> {
        let who = &self.sender;
        let empty = self.body.is_empty();
        // The text, which is usually a username or a room name, or a stand-in when there is none.
        let or = |fallback: &'static str| if empty { fallback } else { self.body.as_str() };
        Some(match self.system.as_deref()? {
            "uj" | "ujt" | "ut" => format!("{who} joined"),
            "ul" | "ult" => format!("{who} left"),
            "au" | "added-user-to-team" => format!("{who} added {}", or("someone")),
            "ru" | "removed-user-from-team" => format!("{who} removed {}", or("someone")),
            "ui" => format!("{who} invited {}", or("someone")),
            "uir" => format!("{who} declined the invitation"),
            "abac-removed-user-from-room" => format!("{who} was removed by the access rules"),
            "wm" => format!("{who} was welcomed"),
            "rm" => "Message removed".to_owned(),
            // The role's name is in a field of its own, which is not kept.
            "subscription-role-added" => format!("{who} gave {} a role", or("someone")),
            "subscription-role-removed" => format!("{who} removed a role from {}", or("someone")),
            "new-owner" => format!("{who} made {} an owner", or("someone")),
            "owner-removed" => format!("{who} removed {} as owner", or("someone")),
            "new-moderator" => format!("{who} made {} a moderator", or("someone")),
            "moderator-removed" => format!("{who} removed {} as moderator", or("someone")),
            "new-leader" => format!("{who} made {} a leader", or("someone")),
            "leader-removed" => format!("{who} removed {} as leader", or("someone")),
            "user-muted" => format!("{who} muted {}", or("someone")),
            "user-unmuted" => format!("{who} unmuted {}", or("someone")),
            "user-banned" => format!("{who} banned {}", or("someone")),
            "user-unbanned" => format!("{who} unbanned {}", or("someone")),
            "r" if empty => format!("{who} renamed the chat"),
            "r" => format!("{who} renamed the chat to {}", self.body),
            "room_changed_topic" if empty => format!("{who} removed the topic"),
            "room_changed_topic" => format!("{who} changed the topic to {}", self.body),
            "room_changed_description" if empty => format!("{who} removed the description"),
            "room_changed_description" => format!("{who} changed the description to {}", self.body),
            "room_changed_announcement" if empty => format!("{who} removed the announcement"),
            "room_changed_announcement" => format!("{who} changed the announcement to {}", self.body),
            "room_changed_avatar" => format!("{who} changed the picture"),
            // The server sends "public" or "private", in the language of whoever changed it.
            "room_changed_privacy" if empty => format!("{who} changed who can join"),
            "room_changed_privacy" => format!("{who} made the chat {}", self.body.to_lowercase()),
            "room-set-read-only" => format!("{who} made the chat read-only"),
            "room-removed-read-only" => format!("{who} turned off read-only"),
            "room-allowed-reacting" => format!("{who} allowed reactions"),
            "room-disallowed-reacting" => format!("{who} turned off reactions"),
            "room-archived" => format!("{who} archived the chat"),
            "room-unarchived" => format!("{who} unarchived the chat"),
            "room_e2e_enabled" => format!("{who} turned on encryption"),
            "room_e2e_disabled" => format!("{who} turned off encryption"),
            "message_pinned" | "message_pinned_e2e" => format!("{who} pinned a message"),
            "videoconf" => format!("{who} started a call"),
            "discussion-created" if empty => format!("{who} started a discussion"),
            "discussion-created" => format!("{who} started a discussion: {}", self.body),
            "user-converted-to-team" => format!("{who} converted {} to a team", or("the channel")),
            "user-converted-to-channel" => format!("{who} converted {} to a channel", or("the team")),
            "user-added-room-to-team" => format!("{who} added {} to the team", or("a room")),
            "user-removed-room-from-team" => format!("{who} removed {} from the team", or("a room")),
            "user-deleted-room-from-team" => format!("{who} deleted {} from the team", or("a room")),
            other => format!("{who}: {}", other.replace(['_', '-'], " ")),
        })
    }
}

/// What the administrators allow, as far as the app needs to know.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// The server's own address. A link to a message has to begin with it to become a quote.
    pub site: String,
    /// For how many minutes own messages can be changed. Zero is for ever, None is not at all.
    pub edit: Option<i64>,
    pub delete: Option<i64>,
    /// The longest message and the largest file.
    pub letters: Option<i64>,
    pub bytes: Option<i64>,
}

impl Rules {
    pub const NAMES: [&str; 8] = ["Site_Url", "Message_AllowEditing", "Message_AllowEditing_BlockEditInMinutes", "Message_AllowDeleting",
        "Message_AllowDeleting_BlockDeleteInMinutes", "Message_MaxAllowedSize", "FileUpload_Enabled", "FileUpload_MaxFileSize"];

    pub fn parse(settings: &Value) -> Self {
        let get = |name: &str| list(settings).find(|s| s["_id"] == name).map_or(&Value::Null, |s| &s["value"]);
        let within = |allowed: &str, minutes: &str| (get(allowed) != &Value::Bool(false)).then(|| get(minutes).as_i64().unwrap_or(0).max(0));
        Self {
            site: get(Self::NAMES[0]).as_str().unwrap_or("").trim_end_matches('/').to_owned(),
            edit: within(Self::NAMES[1], Self::NAMES[2]),
            delete: within(Self::NAMES[3], Self::NAMES[4]),
            letters: get(Self::NAMES[5]).as_i64().filter(|n| *n > 0),
            // Without a limit the server says -1.
            bytes: if get(Self::NAMES[6]) == &Value::Bool(false) { Some(0) } else { get(Self::NAMES[7]).as_i64().filter(|n| *n > 0) },
        }
    }
}

impl File {
    fn parse(a: &Value) -> Option<Self> {
        // Bots may show pictures from elsewhere. Those are not ours to fetch, and become a card with a link.
        let ours = |key: &str| text(a, key).filter(|p| p.contains("/file-upload/"));
        let picture = ours("image_url").map(|path| {
            let side = |k: &str| a["image_dimensions"][k].as_f64().unwrap_or(0.) as u32;
            Picture { path, width: side("width"), height: side("height") }
        });
        let path = ours("title_link").or_else(|| picture.as_ref().map(|p| p.path.clone())).or_else(|| ours("video_url")).or_else(|| ours("audio_url"))?;
        let name = text(a, "title").filter(|t| !t.is_empty()).unwrap_or_else(|| "file".to_owned());
        let size = ["size", "image_size", "video_size", "audio_size"].iter().find_map(|k| a[*k].as_i64());
        Some(Self { name, path, size, picture })
    }
}

impl Card {
    fn parse(a: &Value) -> Option<Self> {
        let link = text(a, "message_link").unwrap_or_default();
        let quoted = link.split_once("?msg=").map(|(_, id)| id.split('&').next().unwrap_or(id).to_owned());
        let mut body = String::new();
        for key in ["pretext", "text", "description"] {
            add_line(&mut body, a[key].as_str().unwrap_or(""));
        }
        for f in list(&a["fields"]) {
            let (title, value) = (f["title"].as_str().unwrap_or(""), f["value"].as_str().map_or_else(|| f["value"].to_string(), str::to_owned));
            add_line(&mut body, &if title.is_empty() { value } else { format!("*{title}* {value}") });
        }
        let files: Vec<File> = list(&a["attachments"]).filter_map(File::parse).collect();
        let from = if quoted.is_some() { place(&link) } else { String::new() };
        let first = |keys: &[&str]| keys.iter().find_map(|k| text(a, k).filter(|s| !s.is_empty())).unwrap_or_default();
        let link = if quoted.is_some() { String::new() } else { first(&["title_link", "author_link", "image_url", "video_url", "audio_url"]) };
        // What was quoted keeps its own attachments inside.
        let picture = Self::picture_of(a).or_else(|| quoted.as_ref().and_then(|_| list(&a["attachments"]).find_map(Self::picture_of)));
        let c = Self { quoted, author: first(&["author_name"]), title: first(&["title"]), link, text: body, from, files, picture };
        (c != Self::default()).then_some(c)
    }

    /// The server's own files are not found here: those are `File`s.
    fn picture_of(a: &Value) -> Option<Picture> {
        let url = text(a, "image_url").filter(|u| !u.contains("/file-upload/")).and_then(|u| web_address(&u))?;
        let side = |k: &str| a["image_dimensions"][k].as_f64().unwrap_or(0.) as u32;
        let (path, width, height) = lighter(url, side("width"), side("height"));
        Some(Picture { path, width, height })
    }
}

/// The last two parts of the path of a link to a message.
fn place(link: &str) -> String {
    let path = link.split_once('?').map_or(link, |(path, _)| path);
    let mut parts = path.rsplit('/');
    match (parts.next(), parts.next()) {
        (Some(name), Some(kind @ ("channel" | "group" | "direct"))) => format!("{kind}/{name}"),
        _ => String::new(),
    }
}

fn add_line(all: &mut String, line: &str) {
    if !all.is_empty() && !line.is_empty() {
        all.push('\n');
    }
    all.push_str(line);
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn words(v: &Value) -> Vec<String> {
    list(v).filter_map(|w| w.as_str().map(str::to_owned)).collect()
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

    #[test]
    fn a_picture_attached_from_elsewhere_is_kept_with_its_size() {
        // As the server stores what the Giphy app attaches.
        let a = json!({ "author_name": "/giphy cats", "author_link": "https://giphy.com/search/cats", "author_icon": "https://example.com/giphy.png", "title": "Happy Cats GIF",
            "image_url": "https://media1.giphy.com/media/abc/giphy.gif?cid=1&ct=g" });
        let card = Card::parse(&a).unwrap();
        assert_eq!((card.author.as_str(), card.title.as_str(), card.link.as_str()), ("/giphy cats", "Happy Cats GIF", "https://giphy.com/search/cats"));
        let shown = card.pictured().unwrap();
        assert_eq!((shown.url.as_str(), shown.image.as_str(), shown.picture, shown.width), ("https://giphy.com/search/cats", "https://media1.giphy.com/media/abc/200.gif", true, 0));
        let sized = Card::parse(&json!({ "image_url": "https://example.com/a.png", "image_dimensions": { "width": 900, "height": 420 } })).unwrap();
        assert_eq!(sized.pictured().map(|l| (l.url, l.width, l.height)), Some(("https://example.com/a.png".into(), 900, 420)));
        let kept = serde_json::to_string(&sized).unwrap();
        assert_eq!(serde_json::from_str::<Card>(&kept).unwrap(), sized);
        for none in [json!({ "title": "t", "title_link": "https://example.com/page" }), json!({ "title": "t", "image_url": "data:image/png;base64,AAAA" }), json!({ "title": "t", "image_url": "/avatar/bo" })] {
            assert_eq!(Card::parse(&none).unwrap().pictured(), None, "{none}");
        }
        // The server's own files are not for this.
        assert!(File::parse(&json!({ "title": "a.png", "image_url": "/file-upload/1/a.png" })).is_some());
    }

    #[test]
    fn a_quoted_message_brings_the_picture_it_had_attached() {
        let quote = json!({ "message_link": "http://localhost:3000/channel/general?msg=abc", "author_name": "bo", "text": "",
            "attachments": [{ "title": "Happy Cats GIF", "image_url": "https://example.com/cats.gif" }] });
        let card = Card::parse(&quote).unwrap();
        assert_eq!(card.pictured().map(|l| (l.url, l.image)), Some(("https://example.com/cats.gif".into(), "https://example.com/cats.gif".into())));
    }

    #[test]
    fn a_card_stored_without_its_picture_shows_a_link_that_is_one() {
        let stored = |link: &str| serde_json::from_value::<Card>(json!({ "title": "t", "link": link })).unwrap().pictured().map(|l| l.image);
        assert_eq!(stored("https://media2.giphy.com/media/abc/giphy.gif?rid=giphy.gif").as_deref(), Some("https://media2.giphy.com/media/abc/200.gif"));
        assert_eq!(stored("https://example.com/Photo.JPG").as_deref(), Some("https://example.com/Photo.JPG"));
        for none in ["https://giphy.com/search/cats", "https://example.com/a.png.html", "http://localhost:3000/file-upload/1/a.png", "ftp://example.com/a.gif", ""] {
            assert_eq!(stored(none), None, "{none}");
        }
    }

    #[test]
    fn what_the_server_says_about_giphy() {
        let item = |id: &str, kind: &str, value: &str| json!({ "id": id, "type": kind, "value": value });
        let answer = json!({ "preview": { "i18nTitle": "Results for", "items": [item("a", "image", "https://example.com/a.gif"), item("b", "text", "words"), item("", "image", "https://example.com/c.gif"), item("d", "image", "javascript:x")] }, "success": true });
        assert_eq!(Gif::parse_list(&answer), [Gif { id: "a".into(), url: "https://example.com/a.gif".into() }]);
        assert!(Gif::parse_list(&json!({ "preview": null, "success": true })).is_empty());
        let commands = |list: Value| Gif::offered(&json!({ "commands": list }));
        assert!(commands(json!([{ "command": "gimme" }, { "command": "giphy", "providesPreview": true }])));
        assert!(!commands(json!([{ "command": "giphy", "providesPreview": false }])) && !commands(json!([])));
    }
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
    fn reads_what_is_said_about_a_chat_and_the_users_roles_there() {
        let s = Subscription::parse(&json!({"rid":"r","t":"p","name":"x","roles":["owner","leader"]})).unwrap();
        assert_eq!(s.roles, ["owner", "leader"]);
        assert!(Subscription::parse(&json!({"rid":"r","t":"c","name":"x"})).unwrap().roles.is_empty());
        let room = RoomInfo::parse(&json!({"_id":"r","topic":"Plans","announcement":"Friday"})).unwrap();
        assert_eq!((room.topic.as_deref(), room.announcement.as_deref()), (Some("Plans"), Some("Friday")));
        let bare = RoomInfo::parse(&json!({"_id":"r"})).unwrap();
        assert_eq!((bare.topic.as_deref(), bare.announcement.as_deref()), (Some(""), Some("")), "a removed one is left out");
    }

    #[test]
    fn reads_the_roles_of_the_people_in_a_chat() {
        let answer = json!({"roles":[{"u":{"_id":"a"},"roles":["owner","leader"]},{"u":{"_id":"b"},"roles":["special"]},{"u":{"_id":"c"},"roles":["moderator"]}]});
        assert_eq!(Roster::parse_roles(&answer), [("a".to_owned(), vec![Role::Owner, Role::Leader]), ("c".to_owned(), vec![Role::Moderator])]);
        assert_eq!([Role::Leader, Role::Owner, Role::Moderator].iter().min(), Some(&Role::Owner), "the highest comes first");
    }

    #[test]
    fn rights_come_from_the_users_roles_on_the_server_and_in_the_chat() {
        let permissions = json!({"update":[{"_id":"edit-room","roles":["admin","owner","moderator"]},{"_id":"set-owner","roles":["admin","owner"]},{"_id":"other","roles":["user"]}]});
        let (owner, moderator, none) = (["owner".to_owned()], ["moderator".to_owned()], []);
        let mut grants = Grants::default();
        grants.update(&permissions);
        let user = Rights::new(&json!({"roles":["user"]}), &grants);
        assert!(user.may(Right::EditRoom, &owner) && user.may(Right::EditRoom, &moderator) && user.may(Right::SetOwner, &owner));
        assert!(!user.may(Right::SetOwner, &moderator) && !user.may(Right::EditRoom, &none) && !user.may(Right::PinMessage, &owner));
        let admin = Rights::new(&json!({"roles":["user","admin"]}), &grants);
        assert!(admin.may(Right::SetOwner, &none));
        assert!(!Rights::default().may(Right::EditRoom, &owner), "nothing is allowed while nothing is known");
    }

    #[test]
    fn grants_take_over_only_what_changed() {
        let (owner, moderator) = (["owner".to_owned()], ["moderator".to_owned()]);
        let mut g = Grants::default();
        g.update(&json!({"update":[{"_id":"edit-room","_updatedAt":"2026-12-22T20:41:41.682Z","roles":["owner"]},{"_id":"pin-message","_updatedAt":"2026-12-22T20:41:40.000Z","roles":["owner"]},{"_id":"other","_updatedAt":"2026-12-22T20:41:51.795Z","roles":[]}],"remove":[]}));
        assert_eq!(to_iso(g.newest), "2026-12-22T20:41:51.795Z", "also of one the app has no use for");
        let kept: Grants = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
        assert_eq!(kept, g);
        g.update(&json!({"update":[],"remove":[]}));
        assert_eq!(kept, g, "nothing new changes nothing");
        g.update(&json!({"update":[{"_id":"edit-room","_updatedAt":"2026-12-23T08:00:00.000Z","roles":["moderator"]}],"remove":[{"_id":"pin-message","_deletedAt":"2026-12-23T09:00:00.000Z"}]}));
        let user = Rights::new(&json!({"roles":["user"]}), &g);
        assert!(user.may(Right::EditRoom, &moderator) && !user.may(Right::EditRoom, &owner) && !user.may(Right::PinMessage, &owner));
        assert_eq!(to_iso(g.newest), "2026-12-23T09:00:00.000Z");
    }

    fn message(more: Value) -> Message {
        let mut v = json!({"_id":"a","rid":"r","ts":{"$date":5},"msg":"hi","u":{"username":"bo","name":"Bo B"}});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Message::parse(&v).unwrap()
    }

    #[test]
    fn reads_a_message_and_its_files() {
        let m = message(json!({"editedAt":{"$date":6},"attachments":[
            {"title":"menu.pdf","title_link":"/file-upload/1/menu.pdf","type":"file","size":23},
            {"title":"a.png","title_link":"/file-upload/2/a.png","image_url":"/file-upload/3/a.png","image_dimensions":{"width":480,"height":200.0},"image_size":9,"type":"file","description":"from an older server"}]}));
        assert_eq!((m.body.as_str(), m.sender.as_str(), m.edited), ("hi\nfrom an older server", "Bo B", true));
        assert_eq!(m.extra.files, [
            File { name: "menu.pdf".into(), path: "/file-upload/1/menu.pdf".into(), size: Some(23), picture: None },
            File { name: "a.png".into(), path: "/file-upload/2/a.png".into(), size: Some(9), picture: Some(Picture { path: "/file-upload/3/a.png".into(), width: 480, height: 200 }) }]);
        assert_eq!(m.all_text(), "hi\nfrom an older server\n[file: menu.pdf]\n[file: a.png]");
        assert!(Message::parse(&json!({"_id":"a"})).is_none());
    }

    #[test]
    fn reads_quotes_threads_reactions_and_what_bots_attach() {
        let m = message(json!({"tmid":"t","tcount":2,"tlm":{"$date":9},"reactions":{":tada:":{"usernames":["bo","al"]}},"attachments":[
            {"text":"Shall we?","author_name":"al","message_link":"http://x/channel/y?msg=abc","attachments":[{"title":"b.png","image_url":"/file-upload/4/b.png"}]},
            {"title":"Build 7","title_link":"https://ci/7","text":"failed","fields":[{"title":"Branch","value":"main"}],"image_url":"https://elsewhere/x.png"},
            {}]}));
        assert_eq!((m.thread.as_deref(), m.extra.replies), (Some("t"), Some((2, 9))));
        assert_eq!(m.extra.reactions, [(":tada:".to_owned(), vec!["bo".to_owned(), "al".to_owned()])]);
        assert_eq!(m.extra.cards, [
            Card { quoted: Some("abc".into()), author: "al".into(), text: "Shall we?".into(), from: "channel/y".into(), files: vec![File { name: "b.png".into(), path: "/file-upload/4/b.png".into(), size: None, picture: Some(Picture { path: "/file-upload/4/b.png".into(), width: 0, height: 0 }) }], ..Card::default() },
            Card { title: "Build 7".into(), link: "https://ci/7".into(), text: "failed\n*Branch* main".into(), picture: Some(Picture { path: "https://elsewhere/x.png".into(), width: 0, height: 0 }), ..Card::default() }]);
        assert!(m.extra.files.is_empty(), "a picture from elsewhere is not a file of this server");
        assert_eq!(m.all_text(), "hi\nBuild 7\nfailed\n*Branch* main");
    }

    #[test]
    fn a_quote_says_which_chat_it_is_from() {
        assert_eq!(place("https://chat.example.com/sub/group/plans?msg=abc"), "group/plans");
        assert_eq!(place("https://chat.example.com/direct/r1?msg=abc&x=1"), "direct/r1");
        assert_eq!(place("https://ci.example.com/build/7?msg=abc"), "");
    }

    #[test]
    fn notices_and_encrypted_messages_are_not_passed_on() {
        assert!(message(json!({})).can_forward());
        assert!(!message(json!({"t":"uj"})).can_forward() && !message(json!({"t":"e2e"})).can_forward());
    }

    #[test]
    fn reads_what_the_server_found_about_links() {
        let m = message(json!({"urls":[
            {"url":"https://www.example.com/a","meta":{"pageTitle":"Page","ogTitle":" The\n title ","twitterDescription":"About it","ogImage":"/i.png"},"headers":{"contentType":"text/html; charset=utf-8"}},
            {"url":"https://media.giphy.com/media/x/giphy.gif","meta":{},"headers":{"contentType":"image/gif"}},
            {"url":"https://giphy.com/gifs/cat-x","meta":{"ogTitle":"Cat","ogSiteName":"GIPHY","ogImage":"https://media2.giphy.com/media/v1.abc/x/giphy.webp","ogImageWidth":"480","ogImageHeight":"360"}},
            {"url":"https://tenor.com/view/x","meta":{"ogTitle":"Wave","ogImage":"https://media1.tenor.com/m/y/wave.gif"}},
            {"url":"https://example.com/nothing","meta":{"ogImage":"https://example.com/i.png"}},
            {"url":"https://example.com/logo.svg","meta":{},"headers":{"contentType":"image/svg+xml"}},
            {"url":"http://localhost:3000/channel/x?msg=1","meta":{"ogTitle":"A quote"},"ignoreParse":true},
            {"url":"//example.com/no-scheme","meta":{"ogTitle":"x"}}]}));
        let l = &m.extra.links;
        assert_eq!(l.len(), 4);
        assert_eq!(l[0], Link { url: "https://www.example.com/a".into(), site: "example.com".into(), title: "The title".into(), about: "About it".into(), image: "https://www.example.com/i.png".into(), ..Link::default() });
        assert!(l[1].picture && l[1].image == "https://media.giphy.com/media/x/200.gif" && l[1].title == "giphy.gif" && l[1].width == 0);
        assert_eq!((l[2].picture, l[2].image.as_str(), l[2].width, l[2].height, l[2].site.as_str()), (true, "https://media2.giphy.com/media/v1.abc/x/200.gif", 266, 200, "GIPHY"));
        assert!(l[3].picture && l[3].image == "https://media1.tenor.com/m/y/wave.gif");
        assert!(message(json!({"t":"e2e","urls":[{"url":"https://a.example","meta":{"ogTitle":"x"}}]})).extra.links.is_empty());
    }

    #[test]
    fn three_links_to_other_places_get_a_preview() {
        let link = |url: &str| Link { url: url.into(), ..Link::default() };
        let all = [link("https://chat.example.com/channel/x"), link("http://localhost:3000/a"), link("https://a.example"), link("http://127.0.0.1:8000/b"), link("https://b.example"), link("https://c.example")];
        let shown = |own: &[&str]| previews(&all, &own.iter().map(|s| s.to_string()).collect::<Vec<_>>()).map(|l| l.url.clone()).collect::<Vec<_>>();
        assert_eq!(shown(&["https://chat.example.com", "http://localhost:3000"]), ["https://a.example", "http://127.0.0.1:8000/b", "https://b.example"]);
    }

    #[test]
    fn reads_pins_and_stars() {
        let mut m = message(json!({"pinned":true,"starred":[{"_id":"u1"},{"_id":"u2"}]}));
        assert!(m.is_kept(false, "me") && m.is_kept(true, "u2") && !m.is_kept(true, "me"), "somebody else's star is not ours");
        m.keep(true, "me", true);
        m.keep(true, "me", true);
        assert_eq!(m.extra.starred, ["u1", "u2", "me"]);
        m.keep(true, "me", false);
        m.keep(false, "me", false);
        assert_eq!((m.extra.starred.len(), m.extra.pinned), (2, false));
        assert!(!message(json!({"pinned":false,"starred":[]})).extra.pinned);
        let notice = message(json!({"t":"message_pinned","msg":"","attachments":[{"text":"hi","author_name":"al","ts":{"$date":3}}]}));
        assert_eq!(notice.extra.pin_of, Some((3, "al".to_owned())));
    }

    #[test]
    fn skips_chat_types_we_do_not_show() {
        assert!(Subscription::parse(&json!({"rid":"r","t":"l","name":"livechat"})).is_none());
        let s = Subscription::parse(&json!({"rid":"r","t":"d","name":"bo","fname":"Bo B","unread":2})).unwrap();
        assert_eq!((s.display.as_str(), s.unread, s.open), ("Bo B", 2, true));
    }

    fn notice(kind: &str, msg: &str) -> String {
        Message::parse(&json!({"_id":"a","rid":"r","ts":{"$date":5},"t":kind,"msg":msg,"u":{"username":"bo","name":"Bo B"}}))
            .and_then(|m| m.notice()).unwrap()
    }

    #[test]
    fn words_system_messages() {
        assert_eq!(notice("au", "alex"), "Bo B added alex");
        assert_eq!(notice("room_changed_privacy", "Private"), "Bo B made the chat private");
        assert_eq!(notice("room_changed_topic", ""), "Bo B removed the topic");
        assert_eq!(notice("user-added-room-to-team", ""), "Bo B added a room to the team");
        assert_eq!(notice("discussion-created", "Plans"), "Bo B started a discussion: Plans");
        assert_eq!(notice("brand_new-type", ""), "Bo B: brand new type");
        let secret = Message::parse(&json!({"_id":"a","rid":"r","ts":{"$date":5},"t":"e2e","msg":"x9f/2k","u":{"username":"bo"}})).unwrap();
        assert_eq!((secret.body.as_str(), secret.notice()), ("[encrypted message]", None));
        for kind in ["au", "ru", "ui", "r", "subscription-role-added", "user-muted", "room_changed_announcement", "user-converted-to-team"] {
            let line = notice(kind, "");
            assert!(!line.ends_with(' ') && !line.ends_with(" to"), "{line}");
        }
    }
}
