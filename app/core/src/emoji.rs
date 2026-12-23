//! Emoji by name. `emoji.txt` is the server's own list, made by `testserver/emoji-list.js`, so every name in it is
//! one the server accepts. The names come from emoji-toolkit (MIT licence); its pictures are not used.

use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, PartialEq)]
pub struct Emoji {
    pub shown: &'static str,
    /// Without the colons. The first one is the usual one.
    pub name: &'static str,
    names: &'static str,
    /// Other words to find it by.
    words: &'static str,
    toned: bool,
    /// Not in the emoji font of Windows 10.
    pub new: bool,
}

static ALL: LazyLock<Vec<Emoji>> = LazyLock::new(|| {
    include_str!("emoji.txt").lines().filter_map(|line| {
        let mut part = line.split('\t');
        let (shown, names, words) = (part.next()?, part.next()?, part.next()?);
        let base = shown.strip_prefix('+');
        Some(Emoji { shown: base.unwrap_or(shown), name: names.split(' ').next()?, names, words, toned: base.is_some(), new: part.next().is_some() })
    }).collect()
});

static NAMED: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut named = HashMap::new();
    for e in ALL.iter() {
        for name in e.names.split(' ') {
            named.insert(name.to_owned(), e.shown.to_owned());
            for (i, tone) in TONES.iter().enumerate().filter(|_| e.toned) {
                named.insert(format!("{name}_tone{}", i + 1), with_tone(e.shown, i));
                named.insert(format!("{name}_{tone}_skin_tone"), with_tone(e.shown, i));
            }
        }
    }
    named
});

const TONES: [&str; 5] = ["light", "medium_light", "medium", "medium_dark", "dark"];

/// The tone comes right after the person or the hand, in place of the mark that asks for a coloured picture.
fn with_tone(shown: &str, tone: usize) -> String {
    let mut rest = shown.chars();
    let mut out: String = rest.next().into_iter().collect();
    out.extend(char::from_u32(0x1F3FB + tone as u32));
    out.push_str(rest.as_str().strip_prefix('\u{FE0F}').unwrap_or(rest.as_str()));
    out
}

/// In the order people know: faces first, flags last.
pub fn all() -> &'static [Emoji] {
    &ALL
}

/// The character for a name without colons.
pub fn named(name: &str) -> Option<&'static str> {
    NAMED.get(name).map(String::as_str)
}

/// What matches best first: the beginning of a name, then of a word in it, then of any other word.
pub fn search(typed: &str) -> Vec<&'static Emoji> {
    let typed = typed.trim().trim_matches(':').to_lowercase().replace(' ', "_");
    let rank = |e: &Emoji| {
        // Flags are also named after their country's two letters. Someone typing "jo" more likely wants "joy".
        let names = if e.name.starts_with("flag_") { e.name } else { e.names };
        if names.split(' ').any(|n| n == typed) { 0 }
        else if names.split(' ').any(|n| n.starts_with(&typed)) { 1 }
        else if e.names.split([' ', '_']).any(|w| w.starts_with(&typed)) || e.names.contains(&typed) && typed.contains('_') { 2 }
        else if e.words.split(' ').any(|w| w.starts_with(&typed)) { 3 }
        else { 4 }
    };
    let mut found: Vec<_> = ALL.iter().map(|e| (rank(e), e)).filter(|(r, _)| *r < 4).collect();
    found.sort_by_key(|(r, _)| *r);
    found.into_iter().map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_aliases_tones_and_flags() {
        for (name, shown) in [("tada", "🎉"), ("thumbsup", "👍"), ("+1", "👍"), ("thumbsup_tone3", "👍🏽"), ("v_tone1", "✌🏻"), ("heart", "❤️"), ("flag_gr", "🇬🇷"),
            ("man_technologist_medium_light_skin_tone", "👨🏼\u{200d}💻")] {
            assert_eq!(named(name), Some(shown), "{name}");
        }
        assert_eq!((named("party_parrot"), named("tada_tone1"), named("")), (None, None, None));
    }

    #[test]
    fn the_best_match_comes_first() {
        let first = |s: &str| search(s).first().map(|e| e.name);
        assert_eq!((first("tada"), first(":rocket"), first("thumbs up")), (Some("tada"), Some("rocket"), Some("thumbsup")));
        assert_eq!((first("jo"), first(":thinkin"), first("flag_jo")), (Some("joy"), Some("thinking"), Some("flag_jo")));
        assert!(search("jo").iter().any(|e| e.name == "flag_jo"), "further down");
        assert!(search("celebration").iter().any(|e| e.name == "tada"), "found by another word");
        assert!(search("no such thing").is_empty());
        assert_eq!(search("").len(), all().len());
    }
}
