//! Message text, turned into blocks the window can draw.
//!
//! This follows the grammar of Rocket.Chat's own parser, which is not Markdown. That grammar backtracks, and messages
//! come from other people, so two things keep it linear: what lies ahead of every position is worked out once, and the
//! end of every stretch of formatted text is remembered.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// May contain line breaks.
    Text(Rich),
    /// Level 1 to 4.
    Heading(u8, Rich),
    Code { language: Option<String>, text: String },
    Quote(Vec<Block>),
    List(Vec<Item>),
    /// The whole message is 1 to 3 emoji and nothing else. They are separated by one space.
    BigEmoji(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub marker: Marker,
    pub text: Rich,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Number(u32),
    Task(bool),
}

/// Text as shown, without the formatting characters. Plain stretches have no span.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Rich {
    pub text: String,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub target: Option<Target>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Only ever http, https or mailto: the window hands these to Windows to open.
    Link(String),
    User(String),
    Channel(String),
}

impl Rich {
    fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if *style == Style::default() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.range.end == start && last.style == *style => last.range.end = self.text.len(),
            _ => self.spans.push(Span { range: start..self.text.len(), style: style.clone() }),
        }
    }
}

pub fn parse(message: &str) -> Vec<Block> {
    let normal = message.replace("\r\n", "\n").replace('\r', "\n");
    let text = without_quote_links(&normal);
    // Positions are kept in 32 bits. The server's limit is a few thousand characters.
    if text.len() >= u32::MAX as usize / 2 {
        return vec![Block::Text(Rich { text: text.to_owned(), spans: Vec::new() })];
    }
    if let Some(emoji) = big_emoji(text) {
        return vec![Block::BigEmoji(emoji)];
    }
    Parser::new(text).blocks()
}

/// Rocket.Chat marks a quoted message with an invisible link in front of the answer.
fn without_quote_links(mut text: &str) -> &str {
    while let Some(rest) = text.strip_prefix('[').and_then(|r| r.trim_start_matches(' ').strip_prefix("](")) {
        let Some(end) = rest.find([')', ' ', '\n']).filter(|&i| rest.as_bytes()[i] == b')') else { break };
        let url = &rest[..end];
        if !url.contains("?msg=") && !url.contains("&msg=") {
            break;
        }
        let after = rest[end + 1..].trim_start_matches(' ');
        text = after.strip_prefix('\n').unwrap_or(after);
    }
    text
}

fn big_emoji(text: &str) -> Option<String> {
    let mut found = Vec::new();
    let mut p = 0;
    loop {
        p = text.len() - text[p..].trim_start_matches([' ', '\t', '\n']).len();
        if p == text.len() {
            return (!found.is_empty()).then(|| found.join(" "));
        }
        let (end, shown) = if let Some((end, known)) = shortcode_at(text, p) {
            // A custom emoji is only a name to us, so it stays ordinary text.
            (end, known?)
        } else if let Some(end) = unicode_emoji(text, p) {
            (end, &text[p..end])
        } else {
            let (end, shown) = emoticon_at(text, p)?;
            (end, shown)
        };
        if found.len() == 3 {
            return None;
        }
        found.push(shown);
        p = end;
    }
}

/// `:name:` at `p`: where it ends, and the character if we know the name.
fn shortcode_at(text: &str, p: usize) -> Option<(usize, Option<&'static str>)> {
    let rest = text[p..].strip_prefix(':')?;
    let len = rest.bytes().position(|c| !(c.is_ascii_alphanumeric() || b"-_+.".contains(&c)))?;
    (len > 0 && rest.as_bytes()[len] == b':').then(|| (p + len + 2, shortcode(&rest[..len])))
}

/// Rocket.Chat uses JoyPixels' names. These are the ones people use that the `emojis` crate lacks or reads differently.
const NAMES: &[(&str, &str)] = &[
    ("slight_smile", "🙂"), ("slight_frown", "🙁"), ("frowning2", "☹️"), ("upside_down", "🙃"), ("rolling_eyes", "🙄"), ("thinking_face", "🤔"),
    ("hugging", "🤗"), ("hugging_face", "🤗"), ("nerd", "🤓"), ("money_mouth", "🤑"), ("zipper_mouth", "🤐"), ("thermometer_face", "🤒"),
    ("head_bandage", "🤕"), ("sick", "🤢"), ("sneeze", "🤧"), ("drool", "🤤"), ("liar", "🤥"), ("cowboy", "🤠"), ("clown", "🤡"), ("face_vomiting", "🤮"),
    ("face_with_raised_eyebrow", "🤨"), ("face_with_monocle", "🧐"), ("face_with_hand_over_mouth", "🤭"), ("face_with_symbols_over_mouth", "🤬"),
    ("face_with_rolling_eyes", "🙄"), ("rolling_on_the_floor_laughing", "🤣"), ("grinning_face", "😀"), ("smiling_face", "☺️"), ("winking_face", "😉"),
    ("crying_face", "😢"), ("worried_face", "😟"), ("weary_face", "😩"), ("sleeping_face", "😴"), ("confused_face", "😕"), ("relieved_face", "😌"),
    ("robot_face", "🤖"), ("poo", "💩"), ("thumbup", "👍"), ("thumbdown", "👎"), ("thumbs_up", "👍"), ("thumbs_down", "👎"), ("waving_hand", "👋"),
    ("folded_hands", "🙏"), ("flexed_biceps", "💪"), ("raising_hands", "🙌"), ("victory_hand", "✌️"), ("fingers_crossed", "🤞"), ("call_me", "🤙"),
    ("left_facing_fist", "🤛"), ("right_facing_fist", "🤜"), ("shaking_hands", "🤝"), ("vulcan", "🖖"), ("hand_splayed", "🖐️"), ("face_palm", "🤦"),
    ("red_heart", "❤️"), ("beating_heart", "💓"), ("growing_heart", "💗"), ("heart_exclamation", "❣️"), ("panda", "🐼"), ("lion_face", "🦁"),
    ("unicorn_face", "🦄"), ("fox", "🦊"), ("rhino", "🦏"), ("dog_face", "🐶"), ("cat_face", "🐱"), ("beetle", "🐞"), ("champagne_glass", "🥂"),
    ("beer_mug", "🍺"), ("hot_beverage", "☕"), ("milk", "🥛"), ("kiwi", "🥝"), ("salad", "🥗"), ("french_bread", "🥖"), ("cheese_wedge", "🧀"),
    ("hot_dog", "🌭"), ("whisky", "🥃"), ("birthday_cake", "🎂"), ("first_place", "🥇"), ("second_place", "🥈"), ("third_place", "🥉"),
    ("party_popper", "🎉"), ("wrapped_gift", "🎁"), ("sports_medal", "🏅"), ("direct_hit", "🎯"), ("check_mark", "✔️"), ("cross_mark", "❌"),
    ("question_mark", "❓"), ("prohibited", "🚫"), ("right_arrow", "➡️"), ("left_arrow", "⬅️"), ("up_arrow", "⬆️"), ("down_arrow", "⬇️"),
    ("high_voltage", "⚡"), ("flame", "🔥"), ("sun", "☀️"), ("glowing_star", "🌟"), ("light_bulb", "💡"), ("gem_stone", "💎"), ("money_bag", "💰"),
    ("locked", "🔒"), ("unlocked", "🔓"), ("mobile_phone", "📱"), ("e_mail", "📧"), ("tools", "🛠️"), ("desktop", "🖥️"), ("map", "🗺️"),
    ("calendar_spiral", "🗓️"), ("notepad_spiral", "🗒️"), ("beach", "🏖️"), ("island", "🏝️"), ("motorbike", "🛵"), ("race_car", "🏎️"),
    ("pouting_face", "😡"), ("city_sunset", "🌇"), ("beach_umbrella", "⛱️"),
];

fn shortcode(name: &str) -> Option<&'static str> {
    if let Some(&(_, shown)) = NAMES.iter().find(|(n, _)| *n == name) {
        return Some(shown);
    }
    // Skin tones are written `:thumbsup_tone3:`.
    if let Some((base, tone @ ("1" | "2" | "3" | "4" | "5"))) = name.rsplit_once("_tone") {
        use emojis::SkinTone::*;
        let tone = [Light, MediumLight, Medium, MediumDark, Dark][tone.parse::<usize>().ok()? - 1];
        let base = shortcode(base)?;
        return emojis::get(base)?.with_skin_tone(tone).map(|e| e.as_str());
    }
    // And flags `:flag_gr:`.
    if let Some(&[a @ b'a'..=b'z', b @ b'a'..=b'z']) = name.strip_prefix("flag_").map(str::as_bytes) {
        let half = |c: u8| char::from_u32(0x1F1E6 + u32::from(c - b'a'));
        return emojis::get(&String::from_iter([half(a)?, half(b)?])).map(|e| e.as_str());
    }
    emojis::get_by_shortcode(name).map(|e| e.as_str())
}

const EMOTICONS: &[(&str, &str)] = &[
    ("</3", "💔"), ("<3", "❤️"),
    (":-D", "😃"), (":D", "😃"), (":')", "😂"), (":'-)", "😂"), (":-)", "🙂"), (":)", "🙂"), (":]", "🙂"),
    (":-*", "😘"), (":*", "😘"), (":^*", "😘"), (":-P", "😛"), (":P", "😛"), (":-Þ", "😛"), (":Þ", "😛"), (":-b", "😛"), (":b", "😛"),
    (":-(", "😞"), (":(", "😞"), (":-[", "😞"), (":[", "😞"), (":-/", "😕"), (":-.", "😕"), (":/", "😕"), (":\\", "😕"), (":L", "😕"),
    (":'(", "😢"), ("':-(", "😢"), (":@", "😠"), (":$", "😳"), (":-X", "😶"), (":X", "😶"), (":-#", "😶"), (":#", "😶"), (":-O", "😮"), (":O", "😮"),
    ("=D", "😃"), ("=]", "🙂"), ("=)", "🙂"), ("=*", "😘"), ("=P", "😛"), ("=(", "😞"), ("=/", "😕"), ("=\\", "😕"), ("=L", "😕"), ("=$", "😳"), ("=X", "😶"), ("=#", "😶"),
    (">:)", "😆"), (">;)", "😆"), (">:-)", "😆"), (">=)", "😆"), (">.<", "😣"), (">:P", "😜"), (">:\\", "😕"), (">;/", "😕"), (">:(", "😠"), (">:-(", "😠"), (">:[", "😞"), (">:O", "😮"),
    ("':)", "😅"), ("':-)", "😅"), ("'=)", "😅"), ("':D", "😅"), ("':-D", "😅"), ("'=D", "😅"), ("':(", "😓"), ("'=(", "😓"),
    ("O:-)", "😇"), ("O:)", "😇"), ("O;-)", "😇"), ("O=)", "😇"), ("O:-3", "😇"), ("O:3", "😇"), ("O_O", "😮"),
    ("0:-3", "😇"), ("0:3", "😇"), ("0:-)", "😇"), ("0:)", "😇"), ("0;^)", "😇"), ("0;-)", "😇"),
    (";)", "😉"), (";-)", "😉"), (";-]", "😉"), (";]", "😉"), (";D", "😉"), (";^)", "😉"), (";(", "😢"), (";-(", "😢"),
    ("*-)", "😉"), ("*)", "😉"), ("*\\0/*", "🙆"), ("*\\O/*", "🙆"), ("B-)", "😎"), ("B)", "😎"), ("B-D", "😎"), ("8)", "😎"), ("8-)", "😎"), ("8-D", "😎"),
    ("D:", "😨"), ("X-P", "😜"), ("X)", "😵"), ("X-)", "😵"), ("#-)", "😵"), ("#)", "😵"), ("%-)", "😵"), ("%)", "😵"), ("(y)", "👍"),
    ("-___-", "😑"), ("-__-", "😑"), ("-_-", "😑"), ("\\0/", "🙆"), ("\\O/", "🙆"),
];

fn emoticon_at(text: &str, p: usize) -> Option<(usize, &'static str)> {
    let rest = &text.as_bytes()[p..];
    if !b":;<>=DB8'O0*X#%(-\\".contains(rest.first()?) {
        return None;
    }
    EMOTICONS.iter().find(|(e, _)| e.as_bytes()[0] == rest[0] && rest.starts_with(e.as_bytes())).map(|&(e, shown)| (p + e.len(), shown))
}

fn pictograph(c: char) -> bool {
    matches!(c as u32, 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F900..=0x1F9FF | 0x1FA70..=0x1FAFF
        | 0x2300..=0x23FF | 0x2600..=0x27BF | 0x2B05..=0x2B07 | 0x2B1B | 0x2B1C | 0x2B50 | 0x2B55)
}

/// One emoji as it is shown, with its skin tone and whatever is joined to it.
fn unicode_emoji(text: &str, p: usize) -> Option<usize> {
    let mut chars = text[p..].chars().peekable();
    let first = chars.next()?;
    let mut end = p + first.len_utf8();
    let flag_half = |c: &char| matches!(*c as u32, 0x1F100..=0x1F1FF);
    if flag_half(&first) {
        return chars.next().filter(flag_half).map(|c| end + c.len_utf8());
    }
    if !pictograph(first) {
        return None;
    }
    while let Some(c) = chars.next() {
        if matches!(c as u32, 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F) {
            end += c.len_utf8();
        } else if let Some(&next) = chars.peek().filter(|&&n| c == '\u{200D}' && pictograph(n)) {
            end += c.len_utf8() + next.len_utf8();
            chars.next();
        } else {
            break;
        }
    }
    Some(end)
}

/// Where the runs that start at one position end.
#[derive(Clone, Copy, Default)]
struct Ahead {
    /// The same byte repeated.
    run: u32,
    space: u32,
    /// Punctuation that cannot end a link.
    extra: u32,
    md_extra: u32,
    alnum: u32,
    alpha: u32,
    name: u32,
    label: u32,
    domain: u32,
    local: u32,
    /// The rest of a bare link, of a `<url|…>` link, of a `[…](url)` link and of brackets inside one.
    url: u32,
    pointed: u32,
    paren: u32,
    titled: u32,
    /// The next of these: `]`; space, `:`, `.`, `/` or `@`; what ends the words of `<url|words>`.
    close: u32,
    stop: u32,
    shut: u32,
    /// Ordinary words, which end at different characters in each [`Kind`] of stretch.
    words: [u32; 5],
}

/// What ends a run of words in a line, a list item, bold, italic, struck text and a link's title.
const WORD_ENDS: [&str; 5] = ["*_~`:<[]! \t()\\|", "_ *~\u{a0}", "_ *~", "~ *_:`@#[]\\<!|", "]()*_~ \t"];
const LINE_WORDS: usize = 0;
const BOLD_WORDS: usize = 1;
const ITALIC_WORDS: usize = 2;
const STRIKE_WORDS: usize = 3;
const TITLE_WORDS: usize = 4;

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// Where the one "character" of a domain name at `i` ends, or `i` if there is none. As the official parser has it, a
/// hyphen or underscore takes the character after it along, whatever punctuation that is.
fn domain_char(text: &str, i: usize, c: char) -> usize {
    let barred = |c: char| c.is_whitespace() || c.is_control() || "\\/|><%`[]".contains(c);
    let next = i + c.len_utf8();
    match c {
        '-' | '_' => text[next..].chars().next().filter(|&d| !barred(d)).map_or(i, |d| next + d.len_utf8()),
        _ if barred(c) || ".,!~*\"':;()=$@&+#?".contains(c) => i,
        _ => next,
    }
}

fn link_char(c: char) -> bool {
    !(c.is_ascii_control() || matches!(c, ' ' | ')' | '|' | '\\'))
}

fn look_ahead(text: &str) -> Vec<Ahead> {
    let b = text.as_bytes();
    let n = b.len();
    let end = n as u32;
    let mut at = vec![Ahead::default(); n + 1];
    at[n] = Ahead { run: end, space: end, extra: end, md_extra: end, alnum: end, alpha: end, name: end, label: end, domain: end, local: end, url: end, pointed: end, paren: end, titled: end, close: end, stop: end, shut: end, words: [end; 5] };
    for (i, c) in text.char_indices().rev() {
        let here = i as u32;
        let next = i + c.len_utf8();
        let after = at[next];
        let ascii = if c.is_ascii() { c as u8 } else { 0 };
        let keep = |yes: bool, then: u32| if yes { then } else { here };
        let mut a = Ahead {
            run: if b.get(next) == Some(&b[i]) { after.run } else { next as u32 },
            space: keep(is_space(ascii), after.space),
            extra: keep(b".,!%~*\"':;()=".contains(&ascii), after.extra),
            md_extra: keep(b".,!%*\"':;=".contains(&ascii), after.md_extra),
            alnum: keep(ascii.is_ascii_alphanumeric(), after.alnum),
            alpha: keep(ascii.is_ascii_alphabetic(), after.alpha),
            name: keep(name_char(c), after.name),
            close: if c == ']' { here } else { after.close },
            stop: if b" \t\n:./@".contains(&ascii) { here } else { after.stop },
            shut: if c.is_ascii_control() || matches!(c, '<' | '>' | '|') { here } else { after.shut },
            ..Ahead::default()
        };
        a.label = match domain_char(text, i, c) {
            j if j == i => here,
            j => at[j].label,
        };
        a.domain = match a.label {
            l if l == here => here,
            l if b.get(l as usize) == Some(&b'.') && at.get(l as usize + 1).is_some_and(|d| d.label > l + 1) => at[l as usize + 1].domain,
            l => l,
        };
        let word = c.is_alphanumeric() || matches!(c as u32, 0x300..=0x36F | 0x200D | 0x2600..=0x27BF | 0xFE00..=0xFE0F | 0x10000..);
        let joined = ascii == b'.' && text[next..].chars().next().is_some_and(char::is_alphanumeric);
        a.local = keep(word || b"!#$%&'*+/=?^_`{|}~-".contains(&ascii) || joined, after.local);
        for (kind, ends) in WORD_ENDS.iter().enumerate() {
            a.words[kind] = keep(!(c == '\n' || ends.contains(c) || kind == STRIKE_WORDS && pictograph(c)), after.words[kind]);
        }
        // Punctuation is part of a link unless only punctuation stands between it and a space or the end.
        let trailing = |run: u32, or_end: bool| run > here && (matches!(b.get(run as usize), Some(b' ' | b'\t' | b'\n')) || or_end && run == end);
        let space = matches!(ascii, b' ' | b'\t' | b'\n');
        // Control characters end a link too, unlike in the official parser: a NUL would cut the address short for Windows.
        a.url = keep(!space && !c.is_control() && !trailing(a.extra, true), after.url);
        a.pointed = keep(link_char(c) && !trailing(a.extra, true), after.pointed);
        a.paren = keep(link_char(c), after.paren);
        a.titled = if !link_char(c) || trailing(a.md_extra, false) {
            here
        } else if c == '(' {
            let j = after.paren as usize;
            if b.get(j) == Some(&b')') { at[j + 1].titled } else { here }
        } else {
            after.titled
        };
        at[i] = a;
    }
    at
}

/// What the text is inside of, which decides what can come next.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Line,
    /// A list item that starts with `*`.
    Star,
    Bold,
    Italic,
    Strike,
    Title,
}

// The official parser never opens one of these inside itself, which also bounds the nesting.
const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const LINK: u8 = 8;
const STATES: usize = 6 * 16;

/// One thing found at a position.
enum Tok {
    Text,
    Space,
    /// A backslash and the character it protects.
    Escaped,
    /// `shown` is what replaces a name or an emoticon; nothing for an emoji typed as itself or a name we don't know.
    Emoji { shown: Option<&'static str>, typed: bool },
    Code,
    Format { bit: u8, inner: Range<usize>, flags: u8 },
    /// Underscores that turned out to be part of a word; what is between them is still formatted.
    Literal { inner: Range<usize>, flags: u8 },
    Link { url: String, label: Range<usize>, flags: Option<u8> },
    User(Range<usize>),
    Channel(Range<usize>),
}

type Step = Option<(usize, Tok)>;

struct Parser<'a> {
    s: &'a str,
    b: &'a [u8],
    at: Vec<Ahead>,
    /// For each kind of stretch, where the one starting at each position ends, plus one. Zero is not yet known.
    ends: Vec<Vec<u32>>,
    /// Positions of the stretches being measured.
    passed: Vec<u32>,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self { s, b: s.as_bytes(), at: look_ahead(s), ends: vec![Vec::new(); STATES], passed: Vec::new() }
    }

    fn byte(&self, p: usize) -> u8 {
        self.b.get(p).copied().unwrap_or(0)
    }

    fn char(&self, p: usize) -> Option<char> {
        self.s.get(p..)?.chars().next()
    }

    fn starts(&self, p: usize, with: &str) -> bool {
        self.b.get(p..).is_some_and(|r| r.starts_with(with.as_bytes()))
    }

    fn blocks(mut self) -> Vec<Block> {
        let n = self.s.len();
        let mut out = Vec::new();
        let mut lines: Option<Rich> = None;
        let mut p = 0;
        while p < n {
            if let Some((end, block)) = self.block(p) {
                flush(&mut out, &mut lines);
                let code = matches!(block, Block::Code { .. });
                out.push(block);
                // The end of the closing fence's line is not an empty line.
                p = if code && self.byte(end) == b'\n' { end + 1 } else { end };
                continue;
            }
            let blank = self.at[p].space as usize;
            let line = match &mut lines {
                Some(rich) => {
                    rich.text.push('\n');
                    rich
                }
                none => none.insert(Rich::default()),
            };
            if self.byte(blank) == b'\n' {
                p = blank + 1;
            } else {
                p = self.line(p, Kind::Line, line);
            }
        }
        flush(&mut out, &mut lines);
        out
    }

    fn block(&mut self, p: usize) -> Option<(usize, Block)> {
        match self.byte(p) {
            b'>' => self.quote(p),
            b'`' => self.fence(p),
            b'#' => self.heading(p),
            b'-' | b'*' | b'0'..=b'9' => self.list(p),
            _ => None,
        }
    }

    /// Formats one line into `out` and returns where the next one starts.
    fn line(&mut self, p: usize, kind: Kind, out: &mut Rich) -> usize {
        let end = self.stretch(p, kind, 0);
        self.build(kind, 0, p..end, &Style::default(), out);
        if self.byte(end) == b'\n' { end + 1 } else { end }
    }

    fn quote(&mut self, mut p: usize) -> Option<(usize, Block)> {
        let mut text: Option<Rich> = None;
        while self.byte(p) == b'>' {
            let from = self.at[p + 1].space as usize;
            if from == self.s.len() {
                break;
            }
            let line = match &mut text {
                Some(rich) => {
                    rich.text.push('\n');
                    rich
                }
                none => none.insert(Rich::default()),
            };
            p = if self.byte(from) == b'\n' { from + 1 } else { self.line(from, Kind::Line, line) };
        }
        let text = text?;
        Some((p, Block::Quote(if text.text.is_empty() { Vec::new() } else { vec![Block::Text(text)] })))
    }

    fn fence(&mut self, p: usize) -> Option<(usize, Block)> {
        if !self.starts(p, "```") {
            return None;
        }
        let mut q = p + 3;
        while self.byte(q).is_ascii_alphanumeric() || b" _-.".contains(&self.byte(q)) {
            q += 1;
        }
        if self.byte(q) != b'\n' {
            return None;
        }
        let language = Some(self.s[p + 3..q].trim()).filter(|l| !l.is_empty()).map(str::to_owned);
        let from = q + 1;
        let mut i = from;
        loop {
            match self.byte(i) {
                b'\n' if i > from && self.starts(i + 1, "```") => break,
                0 if i >= self.s.len() => return None,
                // Backticks must be followed by something else on the same line, so three of them never are text.
                b'`' => {
                    let ticks = self.at[i].run as usize - i;
                    if ticks > 2 || matches!(self.byte(i + ticks), b'\n' | 0) {
                        return None;
                    }
                    i += ticks + 1;
                }
                _ => i += 1,
            }
        }
        let text = &self.s[from..i];
        let text = text.strip_prefix('\n').unwrap_or(text).to_owned();
        Some((i + 4, Block::Code { language, text }))
    }

    fn heading(&mut self, p: usize) -> Option<(usize, Block)> {
        let level = self.at[p].run as usize - p;
        let from = self.at.get(p + level)?.space as usize;
        if level > 4 || from == p + level || matches!(self.byte(from), b'\n' | 0) {
            return None;
        }
        let mut text = Rich::default();
        let end = self.line(from, Kind::Line, &mut text);
        Some((end, Block::Heading(level as u8, text)))
    }

    /// The marker of a list item at `p`, and where its text starts.
    fn marker(&self, p: usize) -> Option<(Marker, usize)> {
        let (marker, after) = match self.byte(p) {
            b'-' if (self.starts(p, "- [x]") || self.starts(p, "- [ ]")) && is_space(self.byte(p + 5)) => (Marker::Task(self.byte(p + 3) == b'x'), p + 5),
            b'-' | b'*' => (Marker::Bullet, p + 1),
            b'0'..=b'9' => {
                let digits = self.b[p..].iter().take_while(|c| c.is_ascii_digit()).count();
                if self.byte(p + digits) != b'.' {
                    return None;
                }
                (Marker::Number(self.s[p..p + digits].parse().unwrap_or(u32::MAX)), p + digits + 1)
            }
            _ => return None,
        };
        let from = self.at.get(after)?.space as usize;
        (from > after && !matches!(self.byte(from), b'\n' | 0)).then_some((marker, from))
    }

    fn list(&mut self, mut p: usize) -> Option<(usize, Block)> {
        let first = self.byte(p);
        let mut items: Vec<Item> = Vec::new();
        while let Some((marker, from)) = self.marker(p) {
            let alike = |other: &Marker| std::mem::discriminant(other) == std::mem::discriminant(&marker);
            if items.first().is_some_and(|i| !alike(&i.marker) || marker == Marker::Bullet && self.byte(p) != first) {
                break;
            }
            let kind = if marker == Marker::Bullet && first == b'*' { Kind::Star } else { Kind::Line };
            // An item that starts with `*` cannot have a lone one inside: that line is bold text or ordinary text.
            let stopped = if kind == Kind::Star { self.stretch(from, kind, 0) } else { from };
            if kind == Kind::Star && self.byte(stopped) == b'*' {
                break;
            }
            let mut text = Rich::default();
            p = self.line(from, kind, &mut text);
            items.push(Item { marker, text });
        }
        (!items.is_empty()).then_some((p, Block::List(items)))
    }

    /// Where the stretch of items starting at `p` ends.
    fn stretch(&mut self, p: usize, kind: Kind, flags: u8) -> usize {
        let state = kind as usize * 16 + flags as usize;
        if self.ends[state].is_empty() {
            self.ends[state] = vec![0; self.s.len() + 1];
        }
        let mine = self.passed.len();
        let mut q = p;
        let end = loop {
            if self.ends[state][q] != 0 {
                break self.ends[state][q] as usize - 1;
            }
            self.passed.push(q as u32);
            match self.step(q, kind, flags) {
                Some((next, _)) => q = next,
                None => break q,
            }
        };
        for &q in &self.passed[mine..] {
            self.ends[state][q as usize] = end as u32 + 1;
        }
        self.passed.truncate(mine);
        end
    }

    fn step(&mut self, p: usize, kind: Kind, flags: u8) -> Step {
        let c = self.char(p)?;
        if kind == Kind::Title {
            return self.title_step(p, c, flags);
        }
        if c == '\n' {
            return None;
        }
        let one = Some((p + c.len_utf8(), Tok::Text));
        match kind {
            Kind::Line => self.pattern(p, flags).or(one),
            Kind::Star => self.pattern(p, flags).or(one.filter(|_| c != '*')),
            Kind::Bold => self.within(p, flags, ITALIC, STRIKE).or_else(|| self.words(p, BOLD_WORDS)).or(one.filter(|_| c != '*')),
            Kind::Italic => self.within(p, flags, BOLD, STRIKE).or_else(|| self.words(p, ITALIC_WORDS)).or(one.filter(|_| c != '_')),
            Kind::Strike => self.words(p, STRIKE_WORDS).or_else(|| self.within(p, flags, ITALIC, BOLD)).or(one.filter(|_| c != '~')),
            Kind::Title => unreachable!(),
        }
    }

    fn words(&self, p: usize, kind: usize) -> Step {
        let end = self.at[p].words[kind] as usize;
        (end > p).then_some((end, Tok::Text))
    }

    /// What may appear inside bold, italic and struck text besides words. Bare links are not looked for there.
    fn within(&mut self, p: usize, flags: u8, first: u8, second: u8) -> Step {
        if is_space(self.byte(p)) {
            return Some((self.at[p].space as usize, Tok::Space));
        }
        self.code(p)
            .or_else(|| self.reference(p, flags))
            .or_else(|| self.inside_word(p, b'@'))
            .or_else(|| self.user(p))
            .or_else(|| self.inside_word(p, b'#'))
            .or_else(|| self.channel(p))
            .or_else(|| self.format(p, first, flags))
            .or_else(|| self.format(p, second, flags))
            .or_else(|| self.emoji(p))
            .or_else(|| self.emoticon(p, flags & ITALIC != 0))
    }

    fn pattern(&mut self, p: usize, flags: u8) -> Step {
        let c = self.byte(p);
        let special = match c {
            b' ' | b'\t' => return Some((self.at[p].space as usize, Tok::Space)),
            b'\\' => (matches!(self.byte(p + 1), b'*' | b'_' | b'~' | b'`' | b'#' | b'.')).then_some((p + 2, Tok::Escaped)),
            b'[' => self.reference(p, flags),
            b'<' => self.reference(p, flags).or_else(|| self.emoticon(p, false)),
            b'!' => self.image(p),
            b'@' => self.user(p),
            b'`' => self.code(p),
            b':' => self.emoji(p).or_else(|| self.emoticon(p, false)),
            b'*' => self.blank_format(p).or_else(|| self.format(p, BOLD, flags)).or_else(|| self.emoticon(p, false)),
            b'~' => self.blank_format(p).or_else(|| self.format(p, STRIKE, flags)),
            b'-' => self.emoticon(p, false),
            b'+' => self.phone(p),
            _ => None,
        };
        special
            .or_else(|| self.email(p))
            .or_else(|| self.underscored_domain(p))
            .or_else(|| self.bare_link(p))
            .or_else(|| self.blank_format(p).filter(|_| c != b'*' && c != b'~'))
            .or_else(|| if c == b'*' { None } else { self.format(p, BOLD, flags) })
            .or_else(|| self.format(p, ITALIC, flags))
            .or_else(|| if c == b'~' { None } else { self.format(p, STRIKE, flags) })
            .or_else(|| self.channel(p))
            .or_else(|| if c == b':' { None } else { self.emoji(p) })
            .or_else(|| if matches!(c, b':' | b'<' | b'*' | b'-') { None } else { self.emoticon(p, false) })
            .or_else(|| self.words(p, LINE_WORDS))
    }

    fn code(&self, p: usize) -> Step {
        if self.byte(p) != b'`' {
            return None;
        }
        let len = self.s[p + 1..].find(['`', '\n'])?;
        (len > 0 && self.byte(p + 1 + len) == b'`').then_some((p + len + 2, Tok::Code))
    }

    /// `* *` and the like are not formatting.
    fn blank_format(&self, p: usize) -> Step {
        let c = self.byte(p);
        if !matches!(c, b'*' | b'_' | b'~') {
            return None;
        }
        let gap = self.at[p].run as usize;
        let after = self.at[gap].space as usize;
        (after > gap && self.byte(after) == c).then(|| (self.at[after].run as usize, Tok::Text))
    }

    fn format(&mut self, p: usize, bit: u8, flags: u8) -> Step {
        if flags & bit != 0 {
            return None;
        }
        let (mark, kind) = match bit {
            BOLD => (b'*', Kind::Bold),
            ITALIC => (b'_', Kind::Italic),
            _ => (b'~', Kind::Strike),
        };
        let flags_inside = flags | bit;
        // A word followed by underscores is taken whole, which is what keeps snake_case_names intact.
        if bit == ITALIC {
            let word = self.at[p].alnum as usize;
            if word > p && self.byte(word) == b'_' {
                return Some((word + if self.byte(word + 1) == b'_' { 2 } else { 1 }, Tok::Text));
            }
        }
        if self.byte(p) != mark {
            return None;
        }
        let double = self.byte(p + 1) == mark;
        let widths = [2, 1].into_iter().filter(|&w| w == 1 || double);
        let mut closed = [None, None];
        for w in widths {
            let end = self.stretch(p + w, kind, flags_inside);
            if end > p + w && self.byte(end) == mark && (w == 1 || self.byte(end + 1) == mark) {
                closed[w - 1] = Some(end);
            }
        }
        if bit == ITALIC {
            for w in [2, 1] {
                let Some(end) = closed[w - 1] else { continue };
                let tail = if w == 2 { self.at[end + w].alnum } else { self.at[end + w].alpha } as usize;
                if tail > end + w {
                    return Some((tail, Tok::Literal { inner: p + w..end, flags: flags_inside }));
                }
            }
        }
        let (w, end) = closed[1].map(|e| (2, e)).or_else(|| closed[0].map(|e| (1, e)))?;
        Some((end + w, Tok::Format { bit, inner: p + w..end, flags: flags_inside }))
    }

    fn inside_word(&self, p: usize, mark: u8) -> Step {
        let c = self.char(p)?;
        // An emoji and the like is two units to the official parser, which looks at one.
        let ordinary = !c.is_ascii() && c.len_utf16() == 1 || (' '..='z').contains(&c) && !"()*[\\]^_`".contains(c);
        let at = p + c.len_utf8();
        if !ordinary || self.byte(at) != mark {
            return None;
        }
        let after = if mark == b'@' { self.at[at].run as usize } else { at + 1 };
        let next = self.char(after).filter(|c| c.is_alphanumeric())?;
        Some((after + next.len_utf8(), Tok::Text))
    }

    fn user(&self, p: usize) -> Step {
        if self.byte(p) != b'@' {
            return None;
        }
        let from = self.at[p].run as usize;
        let mut end = self.at[from].name as usize;
        if end == from {
            return None;
        }
        if matches!(self.byte(end), b':' | b'@') && self.at[end + 1].name as usize > end + 1 {
            end = self.at[end + 1].name as usize;
        }
        (!self.s[from..end].ends_with("__")).then_some((end, Tok::User(from..end)))
    }

    fn channel(&self, p: usize) -> Step {
        if let Some(inside) = self.inside_word(p, b'#') {
            return Some(inside);
        }
        if self.byte(p) != b'#' {
            return None;
        }
        let end = self.at[p + 1].name as usize;
        (end > p + 1).then_some((end, Tok::Channel(p + 1..end)))
    }

    /// The official parser takes `+123` in one piece, so nothing inside it starts anything else. We open no phone links.
    fn phone(&self, p: usize) -> Step {
        let digits = self.b[p + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        (digits > 0).then_some((p + 1 + digits, Tok::Text))
    }

    fn emoji(&self, p: usize) -> Step {
        if let Some((end, shown)) = shortcode_at(self.s, p) {
            return Some((end, Tok::Emoji { shown, typed: true }));
        }
        unicode_emoji(self.s, p).map(|end| (end, Tok::Emoji { shown: None, typed: false }))
    }

    fn emoticon(&self, p: usize, in_italic: bool) -> Step {
        let (end, shown) = emoticon_at(self.s, p)?;
        // `:\` must leave the backslash alone when it protects a mark that cannot follow an emoticon.
        let escaping = self.byte(end - 1) == b'\\' && matches!(self.byte(end), b'_' | b'`');
        let stuck = matches!(self.byte(end), b'!' | b'(' | b')' | b']') || self.byte(end) == b'_' && !in_italic;
        (!escaping && !stuck).then_some((end, Tok::Emoji { shown: Some(shown), typed: true }))
    }

    /// The end of `localhost` or of a name with a dot in it.
    fn domain(&self, p: usize) -> Option<usize> {
        if self.starts(p, "localhost") {
            return Some(p + 9);
        }
        let a = self.at.get(p)?;
        (self.byte(p) != b'_' && a.domain > a.label).then_some(a.domain as usize)
    }

    fn host(&self, p: usize) -> Option<usize> {
        let end = self.domain(p)?;
        let digits = self.b.get(end + 1..).map_or(0, |r| r.iter().take_while(|c| c.is_ascii_digit()).count());
        Some(if self.byte(end) == b':' && digits > 0 { end + 1 + digits } else { end })
    }

    /// The end of `scheme:` at `p`.
    fn scheme(&self, p: usize) -> Option<usize> {
        let len = self.b[p..].iter().take(33).take_while(|&&c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-').count();
        ((1..=32).contains(&len) && self.byte(p + len) == b':').then_some(p + len + 1)
    }

    /// `scheme://user@host:port` or `host:port`, and whether it had a scheme.
    fn address(&self, p: usize) -> Option<(usize, bool)> {
        let with_scheme = self.scheme(p).filter(|&q| self.starts(q, "//")).and_then(|q| {
            let user = |from: usize| from + self.b[from..].iter().take_while(|&&c| c.is_ascii_alphanumeric() || b"$&+_#?-".contains(&c)).count();
            let mut from = q + 2;
            let mut i = user(from);
            if i > from && self.byte(i) == b':' && user(i + 1) > i + 1 {
                i = user(i + 1);
            }
            if i > from && self.byte(i) == b'@' {
                from = i + 1;
            }
            self.host(from)
        });
        with_scheme.map(|end| (end, true)).or_else(|| self.host(p).map(|end| (end, false)))
    }

    fn bare_link(&self, p: usize) -> Step {
        let stop = self.at[p].stop as usize;
        if !(self.byte(stop) == b'.' || self.starts(stop, "://")) {
            return None;
        }
        let (head, schemed) = self.address(p)?;
        let end = self.at[head].url as usize;
        let written = &self.s[p..end];
        let after_scheme = if schemed { written.find("//").map_or(0, |i| i + 2) } else { 0 };
        let authority = &written[after_scheme..];
        let authority = &authority[..authority.find(['/', '?', '#']).unwrap_or(authority.len())];
        let host = &authority[authority.rfind('@').map_or(0, |i| i + 1)..];
        let host = &host[..host.rfind(':').filter(|&i| i + 1 < host.len()).unwrap_or(host.len())];
        let url = if !known_host(host, false) {
            None
        } else if schemed {
            safe(written)
        } else {
            Some(format!("https://{written}"))
        };
        Some((end, url.map_or(Tok::Text, |url| Tok::Link { url, label: p..end, flags: None })))
    }

    fn email(&self, p: usize) -> Step {
        let from = if self.starts(p, "mailto:") { p + 7 } else { p };
        if !self.char(from)?.is_alphanumeric() {
            return None;
        }
        let at = self.at[from].local as usize;
        if self.byte(at) != b'@' {
            return None;
        }
        let end = self.domain(at + 1)?;
        let link = known_host(&self.s[at + 1..end], true);
        Some((end, if link { Tok::Link { url: format!("mailto:{}", &self.s[from..end]), label: from..end, flags: None } } else { Tok::Text }))
    }

    fn underscored_domain(&self, p: usize) -> Step {
        if self.byte(p) != b'_' {
            return None;
        }
        let end = self.domain(p + 1)?;
        (self.byte(end) != b'_').then_some((end, Tok::Text))
    }

    /// The end of the address in `(…)`, and whether it had a scheme.
    fn target(&self, p: usize) -> Option<(usize, bool)> {
        if let Some((head, schemed)) = self.address(p) {
            return Some((self.at[head].titled as usize, schemed));
        }
        let from = self.scheme(p)?;
        let end = self.at[from].titled as usize;
        (end > from).then_some((end, true))
    }

    /// `[title](url)` or `<url|title>`. An address we would not open leaves the whole thing as it was written.
    fn reference(&mut self, p: usize, flags: u8) -> Step {
        if flags & LINK != 0 {
            return None;
        }
        match self.byte(p) {
            b'[' => {
                let close = self.stretch(p + 1, Kind::Title, flags | LINK);
                if !self.starts(close, "](") {
                    return None;
                }
                let (end, schemed) = self.target(close + 2)?;
                if self.byte(end) != b')' {
                    return None;
                }
                let written = &self.s[close + 2..end];
                let url = if schemed { safe(written) } else { Some(format!("https://{written}")) };
                let title = p + 1..close;
                let link = |url| {
                    if self.s[title.clone()].trim().is_empty() {
                        Tok::Link { url, label: close + 2..end, flags: None }
                    } else {
                        Tok::Link { url, label: title.clone(), flags: Some(flags | LINK) }
                    }
                };
                Some((end + 1, url.map_or(Tok::Text, link)))
            }
            b'<' => {
                let from = p + 1;
                let head = self.address(from).map(|(end, schemed)| (self.at[end].pointed as usize, schemed)).or_else(|| {
                    let from = self.scheme(from)?;
                    Some((self.at[from].pointed as usize, true)).filter(|&(end, _)| end > from)
                });
                let (bar, schemed) = head?;
                if self.byte(bar) != b'|' {
                    return None;
                }
                let end = self.at[bar + 1].shut as usize;
                if end == bar + 1 || self.byte(end) != b'>' {
                    return None;
                }
                let written = &self.s[from..bar];
                let url = if schemed { safe(written) } else { Some(format!("https://{written}")) };
                Some((end + 1, url.map_or(Tok::Text, |url| Tok::Link { url, label: bar + 1..end, flags: None })))
            }
            _ => None,
        }
    }

    /// `![description](url)`: we do not fetch pictures from message text, so it is a link.
    fn image(&mut self, p: usize) -> Step {
        if !self.starts(p, "![") {
            return None;
        }
        let from = p + 2;
        let close = from + self.s[from..].find(|c: char| c.is_ascii() && !(' '..='z').contains(&c) || "()*[\\]^_`".contains(c))?;
        if !self.starts(close, "](") {
            return None;
        }
        let (end, schemed) = self.target(close + 2)?;
        if self.byte(end) != b')' {
            return None;
        }
        let written = &self.s[close + 2..end];
        let url = if schemed { safe(written) } else { Some(format!("https://{written}")) };
        let label = if close > from { from..close } else { close + 2..end };
        Some((end + 1, url.map_or(Tok::Text, |url| Tok::Link { url, label, flags: None })))
    }

    fn title_step(&mut self, p: usize, c: char, flags: u8) -> Step {
        if is_space(self.byte(p)) {
            return Some((self.at[p].space as usize, Tok::Space));
        }
        if let Some(found) = self.format(p, BOLD, flags).or_else(|| self.format(p, ITALIC, flags)).or_else(|| self.format(p, STRIKE, flags)) {
            return Some(found);
        }
        if let Some(found) = self.words(p, TITLE_WORDS) {
            return Some(found);
        }
        if self.starts(p, "](") && p + 2 < self.s.len() {
            return None;
        }
        if self.starts(p, "] [") && self.starts(self.at[p + 3].close as usize, "](") {
            return None;
        }
        Some((p + c.len_utf8(), Tok::Text))
    }

    fn tokens(&mut self, kind: Kind, flags: u8, range: Range<usize>, out: &mut Vec<(Range<usize>, Tok)>) {
        let mut p = range.start;
        while p < range.end {
            let Some((end, tok)) = self.step(p, kind, flags) else { break };
            match tok {
                Tok::Literal { inner, flags } => {
                    let closing = inner.end..inner.end + (inner.start - p);
                    out.push((p..inner.start, Tok::Text));
                    self.tokens(Kind::Italic, flags, inner, out);
                    out.push((closing.clone(), Tok::Text));
                    out.push((closing.end..end, Tok::Text));
                }
                tok => out.push((p..end, tok)),
            }
            p = end;
        }
    }

    fn build(&mut self, kind: Kind, flags: u8, range: Range<usize>, style: &Style, out: &mut Rich) {
        let mut found = Vec::new();
        self.tokens(kind, flags, range, &mut found);
        let s = self.s;
        // A name or emoticon touching a word or another emoji is just characters.
        let crowding = |t: Option<&(Range<usize>, Tok)>| {
            t.is_some_and(|(r, tok)| match tok {
                Tok::Emoji { .. } => true,
                Tok::Text => !s[r.clone()].trim().is_empty(),
                Tok::Escaped => true,
                _ => false,
            })
        };
        let alone: Vec<bool> = (0..found.len()).map(|i| !crowding(i.checked_sub(1).and_then(|j| found.get(j))) && !crowding(found.get(i + 1))).collect();
        for ((range, tok), alone) in found.into_iter().zip(alone) {
            let written = &s[range.clone()];
            match tok {
                Tok::Text | Tok::Space | Tok::Literal { .. } => out.push(written, style),
                Tok::Escaped => out.push(&written[1..], style),
                Tok::Emoji { shown, typed } => out.push(shown.filter(|_| alone && typed).unwrap_or(written), style),
                Tok::Code => out.push(&written[1..written.len() - 1], &Style { code: true, ..style.clone() }),
                Tok::Format { bit, inner, flags } => {
                    let mut style = style.clone();
                    let kind = match bit {
                        BOLD => (Kind::Bold, style.bold = true).0,
                        ITALIC => (Kind::Italic, style.italic = true).0,
                        _ => (Kind::Strike, style.strike = true).0,
                    };
                    self.build(kind, flags, inner, &style, out);
                }
                Tok::Link { url, label, flags } => {
                    // A quote mark could end the argument of the program Windows starts.
                    let style = Style { target: Some(Target::Link(url.replace('"', "%22"))), ..style.clone() };
                    match flags {
                        Some(flags) => self.build(Kind::Title, flags, label, &style, out),
                        None => out.push(&s[label], &style),
                    }
                }
                Tok::User(name) => {
                    let target = style.target.clone().or_else(|| Some(Target::User(s[name.clone()].to_owned())));
                    out.push(&format!("@{}", &s[name]), &Style { target, ..style.clone() });
                }
                Tok::Channel(name) => {
                    let target = style.target.clone().or_else(|| Some(Target::Channel(s[name.clone()].to_owned())));
                    out.push(&s[name.start - 1..name.end], &Style { target, ..style.clone() });
                }
            }
        }
    }
}

fn flush(out: &mut Vec<Block>, lines: &mut Option<Rich>) {
    if let Some(rich) = lines.take().filter(|r| !r.text.is_empty()) {
        out.push(Block::Text(rich));
    }
}

/// Whether a written address may be opened as it is.
fn safe(url: &str) -> Option<String> {
    let starts = |p: &str| url.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
    (starts("http://") || starts("https://") || starts("mailto:")).then(|| url.to_owned())
}

/// Bare names are only links when they end like a real address: `example.com`, not `notes.txt`.
fn known_host(host: &str, in_mail: bool) -> bool {
    // As a web address `localhost` and numbers count; after an `@` they do not.
    let name = host.rsplit('.').next().unwrap_or(host);
    if name.eq_ignore_ascii_case("localhost") && !(in_mail && name != host) || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return !in_mail;
    }
    let label = |l: &str| l.len() <= 63 && !l.ends_with('-') && l.chars().all(|c| !c.is_ascii() || c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if host.len() > 255 || host.starts_with('-') || !host.split('.').all(label) {
        return false;
    }
    psl::suffix(host.to_lowercase().as_bytes()).is_some_and(|s| s.is_known())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks as compact text: `{b:…}` for styles, `{link url:…}` for targets.
    fn rich(r: &Rich) -> String {
        let mut out = String::new();
        let mut done = 0;
        for s in &r.spans {
            out += &r.text[done..s.range.start];
            let mut tags = Vec::new();
            for (on, tag) in [(s.style.bold, "b"), (s.style.italic, "i"), (s.style.strike, "s"), (s.style.code, "c")] {
                if on {
                    tags.push(tag.to_owned());
                }
            }
            match &s.style.target {
                Some(Target::Link(u)) => tags.push(format!("link {u}")),
                Some(Target::User(u)) => tags.push(format!("user {u}")),
                Some(Target::Channel(c)) => tags.push(format!("channel {c}")),
                None => {}
            }
            out += &format!("{{{}|{}}}", tags.join(" "), &r.text[s.range.clone()]);
            done = s.range.end;
        }
        out + &r.text[done..]
    }

    fn show(blocks: &[Block]) -> String {
        let one = |b: &Block| match b {
            Block::Text(r) => rich(r),
            Block::Heading(n, r) => format!("H{n}[{}]", rich(r)),
            Block::Code { language, text } => format!("CODE({})[{text}]", language.as_deref().unwrap_or("")),
            Block::Quote(q) => format!("QUOTE[{}]", show(q)),
            Block::List(items) => format!("LIST[{}]", items.iter().map(|i| format!("{:?} {}", i.marker, rich(&i.text))).collect::<Vec<_>>().join("; ")),
            Block::BigEmoji(e) => format!("BIG[{e}]"),
        };
        blocks.iter().map(one).collect::<Vec<_>>().join("¶")
    }

    fn check(cases: &[(&str, &str)]) {
        for (message, expected) in cases {
            assert_eq!(show(&parse(message)), *expected, "for {message:?}");
        }
    }

    #[test]
    fn bold_italic_strike_and_code_nest() {
        check(&[
            ("*a* **b** _c_ __d__ ~e~ ~~f~~ `g`", "{b|a} {b|b} {i|c} {i|d} {s|e} {s|f} {c|g}"),
            ("*_both_* ~a *b* c~", "{b i|both} {s|a }{b s|b}{s| c}"),
            ("`*not bold*` and \\*nor this\\*", "{c|*not bold*} and *nor this*"),
            ("*half, _open and ~so", "*half, _open and ~so"),
        ]);
    }

    #[test]
    fn words_with_punctuation_stay_as_they_are() {
        for text in ["snake_case_name", "a_b", "~ alone", "5 > 3", "file_name_v2.txt", "notes.txt", "a@localhost"] {
            assert_eq!(parse(text), vec![Block::Text(Rich { text: text.into(), spans: Vec::new() })]);
        }
    }

    /// Odd as these look, the official parser does the same, and the web client shows them so.
    #[test]
    fn some_words_are_formatted_as_the_official_parser_does() {
        check(&[("2*3*4", "2{b|3}4"), ("path/to/__init__.py", "path/to/{i|init}.py")]);
    }

    #[test]
    fn links_are_found_and_titled_links_keep_their_real_address() {
        check(&[
            ("see https://a.example.com/x?b=1&c=2.", "see {link https://a.example.com/x?b=1&c=2|https://a.example.com/x?b=1&c=2}."),
            ("www.example.org, example.com/x!", "{link https://www.example.org|www.example.org}, {link https://example.com/x|example.com/x}!"),
            ("mail bo@example.com.", "mail {link mailto:bo@example.com|bo@example.com}."),
            ("[https://good.com](https://evil.com/a_(b))", "{link https://evil.com/a_(b)|https://good.com}"),
            ("<http://example.com|the *page*>", "{link http://example.com|the *page*}"),
            ("[a *b*](www.example.com)", "{link https://www.example.com|a }{b link https://www.example.com|b}"),
            ("http://a.com/\"x\0y", "{link http://a.com/%22x|http://a.com/\"x}\0y"),
        ]);
    }

    #[test]
    fn only_web_and_mail_addresses_ever_become_links() {
        for text in [
            "[x](javascript:alert(1))", "[x](file:///c:/windows/system32/calc.exe)", "<file://server/share|x>", "[x](\\\\server\\share)", "\\\\server\\share",
            "[x](ms-msdt:abc)", "![x](data:text/html;base64,aa)", "file://example.com/a", "ftp://example.com", "javascript://example.com/%0aalert(1)",
            "[x](HTTPS:alert)", "search-ms:query=a", "[x](tel:+123456)",
        ] {
            let blocks = parse(text);
            let Block::Text(r) = &blocks[0] else { panic!("{blocks:?}") };
            for span in &r.spans {
                if let Some(Target::Link(url)) = &span.style.target {
                    assert!(url.starts_with("https://") || url.starts_with("http://"), "{text:?} gave {url:?}");
                    assert!(text.contains(url.trim_start_matches("https://")), "{text:?} gave {url:?}");
                }
            }
            assert!(r.text.contains("server") || r.text.contains(':'), "{text:?} shows {:?}", r.text);
        }
    }

    #[test]
    fn mentions_are_not_found_inside_words_addresses_or_code() {
        check(&[
            ("@bo.b_x-1 @all #general @a:b.org", "{user bo.b_x-1|@bo.b_x-1} {user all|@all} {channel general|#general} {user a:b.org|@a:b.org}"),
            ("*hi @bo*", "{b|hi }{b user bo|@bo}"),
            ("a@b x#y *a@b* `@bo`", "a@b x#y {b|a@b} {c|@bo}"),
        ]);
    }

    #[test]
    fn emoji_names_and_emoticons_become_characters_when_they_stand_alone() {
        check(&[
            ("hi :smile: :) <3 :party_parrot:", "hi 😄 🙂 ❤️ :party_parrot:"),
            ("a:smile: 10:30:45 x:) `:smile:`", "a:smile: 10:30:45 x:) {c|:smile:}"),
            (":tada:", "BIG[🎉]"),
            (" 👨\u{200d}👩\u{200d}👧 :) \n👍🏽 ", "BIG[👨\u{200d}👩\u{200d}👧 🙂 👍🏽]"),
            ("😀😀😀😀", "😀😀😀😀"),
            (":party_parrot:", ":party_parrot:"),
        ]);
    }

    #[test]
    fn headings_quotes_lists_and_code_blocks() {
        check(&[
            ("# Big\n#### small\n##### no", "H1[Big]¶H4[small]¶##### no"),
            ("> a *b*\n> c\nd", "QUOTE[a {b|b}\nc]¶d"),
            ("- a\n- b\n\n1. c\n7. d", "LIST[Bullet a; Bullet b]¶LIST[Number(1) c; Number(7) d]"),
            ("- [ ] a\n- [x] b\n* c", "LIST[Task(false) a; Task(true) b]¶LIST[Bullet c]"),
            ("* bold*", "{b| bold}"),
            ("- [ ]a", "LIST[Bullet [ ]a]"),
            ("x\n```js\n a *b*\n\n  c\n```\ny", "x¶CODE(js)[ a *b*\n\n  c]¶y"),
            ("```\nnever closed", "```\nnever closed"),
            ("text ```\nx\n```", "text ```\nx\n```"),
            ("a\r\n\r\nb", "a\n\nb"),
        ]);
    }

    #[test]
    fn the_mark_of_a_quoted_message_is_dropped() {
        check(&[
            ("[ ](http://localhost:3000/channel/x?msg=abc)\nWhich ones?", "Which ones?"),
            ("[ ](https://chat.example.com/direct/x?msg=a) [ ](https://chat.example.com/direct/x?msg=b) ok", "ok"),
            ("[ ](http://example.com/page)", "{link http://example.com/page|http://example.com/page}"),
        ]);
    }

    fn well_formed(blocks: &[Block]) {
        let rich = |r: &Rich| {
            let mut done = 0;
            for s in &r.spans {
                assert!(s.range.start >= done && s.range.end > s.range.start && s.range.end <= r.text.len(), "{r:?}");
                assert!(r.text.is_char_boundary(s.range.start) && r.text.is_char_boundary(s.range.end), "{r:?}");
                if let Some(Target::Link(u)) = &s.style.target {
                    let u = u.to_ascii_lowercase();
                    assert!(u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:"), "{u}");
                }
                done = s.range.end;
            }
        };
        for b in blocks {
            match b {
                Block::Text(r) | Block::Heading(_, r) => rich(r),
                Block::Quote(q) => well_formed(q),
                Block::List(items) => items.iter().for_each(|i| rich(&i.text)),
                Block::Code { .. } | Block::BigEmoji(_) => {}
            }
        }
    }

    #[test]
    fn hostile_input_neither_panics_nor_breaks_spans() {
        const PIECES: &[&str] = &[
            "*", "_", "~", "`", "```", "[", "]", "(", ")", "<", ">", "|", ":", "@", "#", "!", "\\", "-", ".", "/", " ", "\n", "\r", "a", "1", "x ", "é", "Ω",
            "😀", "\u{200d}", "\u{fe0f}", "\u{301}", "\u{a0}", "](", "http://", "mailto:", "a.com", "- [x] ", "1. ",
        ];
        let mut seed = 0x2545F4914F6CDD1Du64;
        let mut roll = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..20_000 {
            // A few pieces at a time, so that openers meet their closers often.
            let few: Vec<&str> = (0..2 + roll(5)).map(|_| PIECES[roll(PIECES.len())]).collect();
            let text: String = (0..roll(40)).map(|_| few[roll(few.len())]).collect();
            well_formed(&parse(&text));
        }
        for piece in PIECES {
            well_formed(&parse(&piece.repeat(3000)));
        }
    }
}
