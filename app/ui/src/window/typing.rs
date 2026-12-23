//! Who is writing in the chats on screen. The app only listens: it doesn't tell others when its user writes.

use super::*;

/// Someone who stopped without saying so is forgotten after this long. The official app counts the same way.
const FORGET: Duration = Duration::from_secs(15);

pub(super) struct Typing {
    rid: String,
    /// The thread they answer in.
    thread: Option<String>,
    who: String,
    name: String,
    until: Instant,
}

impl ChatWindow {
    pub(super) fn someone_types(&mut self, rid: String, thread: Option<String>, who: String, on: bool) {
        self.typing.retain(|t| (&t.rid, &t.thread, &t.who) != (&rid, &thread, &who));
        if on {
            let name = self.store.name_of(&who).ok().flatten().unwrap_or_else(|| who.clone());
            self.typing.push(Typing { rid, thread, who, name, until: Instant::now() + FORGET });
        }
    }

    /// True when a name went away.
    pub(super) fn forget_typing(&mut self) -> bool {
        let before = self.typing.len();
        self.typing.retain(|t| t.until > Instant::now());
        self.typing.len() != before
    }

    pub(super) fn typing_line(&self, rid: &str, thread: Option<&str>) -> Option<SharedString> {
        line(self.typing.iter().filter(|t| t.rid == rid && t.thread.as_deref() == thread).map(|t| t.name.as_str()).collect())
    }
}

fn line(names: Vec<&str>) -> Option<SharedString> {
    Some(match names[..] {
        [] => return None,
        [a] => format!("{a} is typing…"),
        [a, b] => format!("{a} and {b} are typing…"),
        _ => format!("{} people are typing…", names.len()),
    }.into())
}

#[cfg(test)]
mod tests {
    use super::line;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn says_who_types() {
        assert_eq!(line(vec![]), None);
        assert_eq!(line(vec!["Bo"]).unwrap(), "Bo is typing…");
        assert_eq!(line(vec!["Bo", "Al"]).unwrap(), "Bo and Al are typing…");
        assert_eq!(line(vec!["Bo", "Al", "Di"]).unwrap(), "3 people are typing…");
    }
}
