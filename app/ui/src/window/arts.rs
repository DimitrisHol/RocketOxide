//! Commands that only change the text, such as /shrug. The official client has the same ones.

pub(super) struct Art {
    pub(super) command: &'static str,
    pub(super) shown: &'static str,
    /// What is sent, where that differs: the text of a message is marked up, and one backslash would be lost.
    sent: Option<&'static str>,
    /// In front of what was written, and not after it.
    first: bool,
}

const fn art(command: &'static str, shown: &'static str) -> Art {
    Art { command, shown, sent: None, first: false }
}

pub(super) const ARTS: [Art; 5] = [
    Art { sent: Some(r"¯\\_(ツ)_/¯"), ..art("shrug", r"¯\_(ツ)_/¯") },
    art("tableflip", "(╯°□°）╯︵ ┻━┻"),
    art("unflip", "┬─┬ ノ( ゜-゜ノ)"),
    Art { first: true, ..art("gimme", "༼ つ ◕_◕ ༽つ") },
    art("lennyface", "( ͡° ͜ʖ ͡°)"),
];

/// Offered among them where the server has it. What it does is in `gifs.rs`.
const GIPHY: Art = art("giphy", "search for a GIF");

/// The text to send, if it begins with one of them.
pub(super) fn drawn(text: &str) -> Option<String> {
    let (command, rest) = text.strip_prefix('/').map(|t| t.split_once(char::is_whitespace).unwrap_or((t, "")))?;
    let a = ARTS.iter().find(|a| a.command == command)?;
    let art = a.sent.unwrap_or(a.shown);
    Some(match (rest.trim(), a.first) { ("", _) => art.to_owned(), (rest, true) => format!("{art} {rest}"), (rest, false) => format!("{rest} {art}") })
}

/// The ones a command could become, while it is being typed. None once it is complete, so that Enter sends it.
pub(super) fn suggested(text: &str, cursor: usize, giphy: bool) -> Vec<&'static Art> {
    let Some(typed) = text.strip_prefix('/').filter(|t| cursor == text.len() && !t.contains(char::is_whitespace)) else { return vec![] };
    let all = || ARTS.iter().chain(giphy.then_some(&GIPHY));
    if all().any(|a| a.command == typed) { vec![] } else { all().filter(|a| a.command.starts_with(typed)).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rocketoxide_core::markup::{Block, parse};

    #[test]
    fn they_are_sent_as_the_official_client_does() {
        let said = |t: &str| drawn(t).unwrap();
        assert_eq!(said("/shrug"), r"¯\\_(ツ)_/¯");
        assert_eq!(said("/shrug well then "), r"well then ¯\\_(ツ)_/¯");
        assert_eq!(said("/tableflip\nno"), "no (╯°□°）╯︵ ┻━┻");
        assert_eq!(said("/gimme cake"), "༼ つ ◕_◕ ༽つ cake");
        assert!(["/shrugs", "shrug", " /shrug", "/", "/invite bo", "//shrug"].iter().all(|t| drawn(t).is_none()));
    }

    #[test]
    fn they_look_as_they_should() {
        for a in &ARTS {
            let all = parse(&drawn(&format!("/{}", a.command)).unwrap());
            assert!(matches!(all.as_slice(), [Block::Text(r)] if r.text == a.shown && r.spans.iter().all(|s| s.style == Default::default())), "{}: {all:?}", a.command);
        }
    }

    #[test]
    fn typing_offers_them_until_one_is_complete() {
        let offered = |t: &str| suggested(t, t.len(), false).iter().map(|a| a.command).collect::<Vec<_>>();
        assert_eq!(offered("/").len(), ARTS.len());
        assert_eq!(offered("/s"), ["shrug"]);
        assert!(["/shrug", "/shrug ", "/x", "", "a/s", "a /s"].iter().all(|t| offered(t).is_empty()));
        assert!(suggested("/shr", 2, false).is_empty());
        assert_eq!(suggested("/g", 2, true).iter().map(|a| a.command).collect::<Vec<_>>(), ["gimme", "giphy"]);
        assert!(suggested("/giphy", 6, true).is_empty() && suggested("/gip", 4, false).is_empty());
    }
}
