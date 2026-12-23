//! Dates, initials and search snippets.

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use rocketoxide_core::store::fold;
use std::ops::Range;

fn local(ms: i64) -> ZonedDateTime {
    Timestamp::from_millisecond(ms).unwrap_or_default().to_zoned_datetime(TimeZone::system())
}

pub fn clock(ms: i64) -> String {
    local(ms).strftime("%H:%M").to_string()
}

pub fn day(ms: i64) -> String {
    let (then, now) = (local(ms), ZonedDateTime::now());
    let days = (now.date() - then.date()).get_days();
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if then.year() == now.year() => then.strftime("%A, %-d %B").to_string(),
        _ => then.strftime("%-d %B %Y").to_string(),
    }
}

pub fn same_day(a: i64, b: i64) -> bool {
    local(a).date() == local(b).date()
}

/// For search results: the time today, otherwise the date.
pub fn short(ms: i64) -> String {
    let (then, now) = (local(ms), ZonedDateTime::now());
    if then.date() == now.date() { clock(ms) } else if then.year() == now.year() { then.strftime("%-d %b").to_string() } else { then.strftime("%-d %b %Y").to_string() }
}

/// Date and time, for a message listed away from its day.
pub fn when(ms: i64) -> String {
    let date = if local(ms).date() == ZonedDateTime::now().date() { "Today".into() } else { short(ms) };
    format!("{date}, {}", clock(ms))
}

/// A file's size: "23 B", "60 KB", "1.2 MB".
pub fn size(bytes: i64) -> String {
    match bytes {
        ..1024 => format!("{bytes} B"),
        ..1_048_576 => format!("{} KB", (bytes + 512) / 1024),
        ..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.),
    }
}

pub fn initials(name: &str) -> String {
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let first = words.next().and_then(|w| w.chars().next());
    let last = words.last().and_then(|w| w.chars().next());
    first.into_iter().chain(last).flat_map(char::to_uppercase).collect()
}

/// A stable colour for each person, as a hue between 0 and 1.
pub fn hue(name: &str) -> f32 {
    let h = name.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
    (h % 360) as f32 / 360.
}

const BEFORE: usize = 30;
const LENGTH: usize = 160;

/// One line around the first match, with the byte ranges of all matching words in it.
pub fn snippet(body: &str, typed: &str) -> (String, Vec<Range<usize>>) {
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let typed = fold(typed);
    let wanted: Vec<&str> = typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let word = fold(&line[s..i]);
                if wanted.iter().any(|w| word.starts_with(w)) {
                    found.push(s..i);
                }
                start = None;
            }
            _ => {}
        }
    }
    let first = found.first().map_or(0, |r| r.start);
    let from = line[..first].char_indices().rev().nth(BEFORE).map_or(0, |(i, _)| i);
    let to = line[from..].char_indices().nth(LENGTH).map_or(line.len(), |(i, _)| from + i);
    let lead = if from > 0 { "…" } else { "" };
    let ranges = found.into_iter().filter(|r| r.start >= from && r.end <= to).map(|r| r.start - from + lead.len()..r.end - from + lead.len()).collect();
    (format!("{lead}{}", &line[from..to]), ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(body: &str, typed: &str) -> Vec<String> {
        let (s, r) = snippet(body, typed);
        r.into_iter().map(|r| s[r].to_owned()).collect()
    }

    #[test]
    fn snippets_mark_the_words_that_matched() {
        assert_eq!(marked("The Printers in the\nscreen", "screen prin"), ["Printers", "screen"]);
        assert_eq!(marked("Καλημέρα σε όλους", "καλημερα"), ["Καλημέρα"]);
        assert_eq!(marked("nothing here", "zebra"), [""; 0]);
        let long = format!("{} needle {}", "ά ".repeat(300), "x ".repeat(300));
        let (s, r) = snippet(&long, "needle");
        assert!(s.starts_with('…') && s.chars().count() <= LENGTH + 1);
        assert_eq!(&s[r[0].clone()], "needle");
        assert_eq!(snippet("", "a"), (String::new(), vec![]));
    }

    #[test]
    fn initials_take_first_and_last() {
        assert_eq!(initials("Alex van Ashford"), "AA");
        assert_eq!(initials("bo"), "B");
        assert_eq!(initials("…"), "");
    }

    #[test]
    fn days_are_named() {
        let now = Timestamp::now().as_millisecond();
        assert_eq!(day(now), "Today");
        assert_eq!(day(now - 86_400_000), "Yesterday");
        assert_eq!(day(951_782_400_000), local(951_782_400_000).strftime("%-d %B %Y").to_string());
    }
}
