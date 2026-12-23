//! What the user wants to be told about. The server keeps this and decides by it, so it counts for their phone and for
//! the official client too.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Which messages somewhere are worth telling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum When {
    /// As set one level up: for all chats, or by the server.
    #[default]
    Default,
    All,
    Mentions,
    Nothing,
}

impl When {
    pub const EVERY: [Self; 4] = [Self::Default, Self::All, Self::Mentions, Self::Nothing];

    fn code(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::All => "all",
            Self::Mentions => "mentions",
            Self::Nothing => "nothing",
        }
    }

    fn read(v: &Value) -> Self {
        Self::EVERY.into_iter().find(|w| v == w.code()).unwrap_or_default()
    }
}

const SILENT: &str = "none";

/// The settings of one chat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    /// No pop-up, no push message and no mail, whatever the rest says.
    pub muted: bool,
    /// `@all` and `@here` don't count as mentions.
    pub ignore_all: bool,
    pub hide_unread: bool,
    /// Only matters while the unread mark is hidden.
    pub hide_mentions: bool,
    pub pc: When,
    pub phone: When,
    pub mail: When,
    /// The name of a sound, or `none`. Empty is the usual one.
    pub sound: String,
}

fn yes(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

impl Alerts {
    /// From a subscription.
    pub fn parse(v: &Value) -> Self {
        // A choice made for all chats is copied into each of them, which is told apart by where it came from.
        let own = |origin: &str, key: &str| if v[origin] == "subscription" { When::read(&v[key]) } else { When::Default };
        Self {
            muted: v["disableNotifications"] == true, ignore_all: v["muteGroupMentions"] == true,
            hide_unread: v["hideUnreadStatus"] == true, hide_mentions: v["hideMentionStatus"] == true,
            pc: own("desktopPrefOrigin", "desktopNotifications"), phone: own("mobilePrefOrigin", "mobilePushNotifications"), mail: own("emailPrefOrigin", "emailNotifications"),
            sound: v["audioNotificationValue"].as_str().filter(|s| *s != "default" && *s != "0").unwrap_or_default().to_owned(),
        }
    }

    /// What to send so that these become `new`. The server wants every value as a text.
    pub fn changes(&self, new: &Self) -> Map<String, Value> {
        let sound = |s: &str| if s.is_empty() { "default".to_owned() } else { s.to_owned() };
        [
            ("disableNotifications", yes(self.muted).to_owned(), yes(new.muted).to_owned()),
            ("muteGroupMentions", yes(self.ignore_all).into(), yes(new.ignore_all).into()),
            ("hideUnreadStatus", yes(self.hide_unread).into(), yes(new.hide_unread).into()),
            ("hideMentionStatus", yes(self.hide_mentions).into(), yes(new.hide_mentions).into()),
            ("desktopNotifications", self.pc.code().into(), new.pc.code().into()),
            ("mobilePushNotifications", self.phone.code().into(), new.phone.code().into()),
            ("emailNotifications", self.mail.code().into(), new.mail.code().into()),
            ("audioNotificationValue", sound(&self.sound), sound(&new.sound)),
        ].into_iter().filter(|(_, old, new)| old != new).map(|(key, _, new)| (key.to_owned(), json!(new))).collect()
    }

    pub fn silent(&self) -> bool {
        self.sound == SILENT
    }

    pub fn set_silent(&mut self, on: bool) {
        self.sound = if on { SILENT.into() } else { String::new() };
    }
}

/// The settings for all chats that have none of their own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub pc: When,
    pub phone: When,
    pub mail: When,
    pub sound: String,
    /// Words and phrases the user wants to be told about, and to see marked.
    pub words: Vec<String>,
}

impl Preferences {
    /// From the answer of `me`.
    pub fn parse(me: &Value) -> Self {
        let p = &me["settings"]["preferences"];
        Self {
            pc: When::read(&p["desktopNotifications"]), phone: When::read(&p["pushNotifications"]), mail: When::read(&p["emailNotificationMode"]),
            sound: p["newMessageNotification"].as_str().unwrap_or_default().to_owned(),
            words: p["highlights"].as_array().into_iter().flatten().filter_map(|w| Some(w.as_str()?.trim().to_owned())).filter(|w| !w.is_empty()).collect(),
        }
    }

    pub fn changes(&self, new: &Self) -> Map<String, Value> {
        [
            ("desktopNotifications", json!(self.pc.code()), json!(new.pc.code())),
            ("pushNotifications", json!(self.phone.code()), json!(new.phone.code())),
            ("emailNotificationMode", json!(self.mail.code()), json!(new.mail.code())),
            ("newMessageNotification", json!(self.sound), json!(new.sound)),
            ("highlights", json!(self.words), json!(new.words)),
        ].into_iter().filter(|(_, old, new)| old != new).map(|(key, _, new)| (key.to_owned(), new)).collect()
    }

    pub fn silent(&self) -> bool {
        self.sound == SILENT
    }

    pub fn set_silent(&mut self, on: bool) {
        self.sound = if on { SILENT } else { "chime" }.into(); // what the server starts everyone with
    }
}

/// Words as the user types them, with commas between.
pub fn words(typed: &str) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for w in typed.split([',', '\n']).map(|w| w.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|w| !w.is_empty()) {
        if !all.iter().any(|a| a.to_lowercase() == w.to_lowercase()) {
            all.push(w);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_keeps_its_own_settings_apart_from_those_for_all_chats() {
        let v = json!({"disableNotifications": true, "hideUnreadStatus": false, "desktopNotifications": "mentions", "desktopPrefOrigin": "user",
            "mobilePushNotifications": "nothing", "mobilePrefOrigin": "subscription", "audioNotificationValue": "none"});
        let a = Alerts::parse(&v);
        assert_eq!(a, Alerts { muted: true, phone: When::Nothing, sound: "none".into(), ..Alerts::default() });
        assert!(a.silent() && !Alerts::parse(&json!({"audioNotificationValue": "default"})).silent());
        assert_eq!(Alerts::parse(&json!({})), Alerts::default());
    }

    #[test]
    fn only_what_changed_is_sent() {
        let old = Alerts { muted: true, pc: When::All, ..Alerts::default() };
        let mut new = old.clone();
        assert!(old.changes(&new).is_empty());
        (new.muted, new.pc) = (false, When::Default);
        new.set_silent(true);
        assert_eq!(Value::Object(old.changes(&new)), json!({"disableNotifications": "0", "desktopNotifications": "default", "audioNotificationValue": "none"}));
        assert_eq!(new.changes(&old)["audioNotificationValue"], "default");
        let (old, new) = (Preferences::default(), Preferences { words: vec!["tea".into()], mail: When::Mentions, ..Preferences::default() });
        assert_eq!(Value::Object(old.changes(&new)), json!({"emailNotificationMode": "mentions", "highlights": ["tea"]}));
    }

    #[test]
    fn reads_the_settings_for_all_chats_and_typed_words() {
        let p = Preferences::parse(&json!({"settings": {"preferences": {"desktopNotifications": "mentions", "pushNotifications": "all", "newMessageNotification": "none", "highlights": ["green tea", " "]}}}));
        assert_eq!((p.pc, p.phone, p.mail, p.silent(), p.words), (When::Mentions, When::All, When::Default, true, vec!["green tea".to_owned()]));
        assert_eq!(words(" green  tea, Lunch,,lunch\nΩmega "), ["green tea", "Lunch", "Ωmega"]);
        assert!(words(" , ").is_empty());
    }
}
