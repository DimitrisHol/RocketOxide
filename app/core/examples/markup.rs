//! Compares our message parser with Rocket.Chat's own, and times it.
//! Reads lines of `{"msg": …, "md": …}` from stdin, where `md` is the official tree, and prints where the two differ.
//! Without input (`markup time`) only the timings are printed.

use rocketoxide_core::markup::{Block, Item, Marker, Rich, Span, Style, Target, parse};
use serde_json::Value;
use std::io::BufRead;
use std::time::Instant;

fn push(rich: &mut Rich, text: &str, style: &Style) {
    let start = rich.text.len();
    rich.text.push_str(text);
    if text.is_empty() || *style == Style::default() {
        return;
    }
    match rich.spans.last_mut() {
        Some(last) if last.range.end == start && last.style == *style => last.range.end = rich.text.len(),
        _ => rich.spans.push(Span { range: start..rich.text.len(), style: style.clone() }),
    }
}

/// Our character for a name or emoticon, or the thing itself when we have none.
fn emoji(written: &str) -> String {
    match parse(written).as_slice() {
        [Block::BigEmoji(e)] => e.clone(),
        _ => written.to_owned(),
    }
}

fn inline(node: &Value, style: &Style, out: &mut Rich) {
    let value = &node["value"];
    let text = |v: &Value| v["value"].as_str().unwrap_or_default().to_owned();
    let all = |v: &Value, style: &Style, out: &mut Rich| match v.as_array() {
        Some(list) => list.iter().for_each(|n| inline(n, style, out)),
        None => inline(v, style, out),
    };
    match node["type"].as_str().unwrap_or_default() {
        "PLAIN_TEXT" => push(out, value.as_str().unwrap_or_default(), style),
        "BOLD" => all(value, &Style { bold: true, ..style.clone() }, out),
        "ITALIC" => all(value, &Style { italic: true, ..style.clone() }, out),
        "STRIKE" => all(value, &Style { strike: true, ..style.clone() }, out),
        "INLINE_CODE" => push(out, &text(value), &Style { code: true, ..style.clone() }),
        "MENTION_USER" | "MENTION_CHANNEL" => {
            let (mark, name) = (if node["type"] == "MENTION_USER" { "@" } else { "#" }, text(value));
            let target = if mark == "@" { Target::User(name.clone()) } else { Target::Channel(name.clone()) };
            push(out, &format!("{mark}{name}"), &Style { target: style.target.clone().or(Some(target)), ..style.clone() });
        }
        "EMOJI" => match node["unicode"].as_str() {
            Some(c) => push(out, c, style),
            None => {
                let (written, name) = (text(value), node["shortCode"].as_str().unwrap_or_default());
                push(out, &emoji(&if written == name { format!(":{name}:") } else { written }), style);
            }
        },
        "LINK" | "IMAGE" => {
            let src = text(&value["src"]);
            let lower = src.to_ascii_lowercase();
            let scheme = lower.split_once(':').filter(|(s, rest)| !s.contains(['.', '/']) && !rest.starts_with(|c: char| c.is_ascii_digit()));
            let url = match scheme {
                Some(("http" | "https" | "mailto", _)) => Some(src.clone()),
                Some(_) => None,
                None if lower.starts_with("tel:") => None,
                None => Some(format!("https://{}", src.trim_start_matches('/'))),
            };
            let style = match url {
                Some(url) => Style { target: Some(Target::Link(url)), ..style.clone() },
                None => style.clone(),
            };
            let label = &value["label"];
            let blank = label.as_array().is_some_and(|l| l.iter().all(|n| n["type"] == "PLAIN_TEXT" && text(n).trim().is_empty()));
            if blank {
                push(out, &src, &style);
            } else {
                all(label, &style, out);
            }
        }
        "SPOILER" => {
            push(out, "||", style);
            all(value, style, out);
            push(out, "||", style);
        }
        other => push(out, &format!("<{other}>"), style),
    }
}

fn rich(list: &Value) -> Rich {
    let mut out = Rich::default();
    list.as_array().into_iter().flatten().for_each(|n| inline(n, &Style::default(), &mut out));
    out
}

fn blocks(tree: &Value) -> Vec<Block> {
    let mut out = Vec::new();
    let mut lines: Option<Rich> = None;
    let flush = |out: &mut Vec<Block>, lines: &mut Option<Rich>| out.extend(lines.take().filter(|r| !r.text.is_empty()).map(Block::Text));
    let mut after_code = false;
    for node in tree.as_array().into_iter().flatten() {
        let value = &node["value"];
        let kind = node["type"].as_str().unwrap_or_default();
        if after_code && kind == "LINE_BREAK" {
            // Ours does not count the end of the closing fence's line.
            after_code = false;
            continue;
        }
        after_code = false;
        if kind == "PARAGRAPH" || kind == "LINE_BREAK" {
            let line = match &mut lines {
                Some(rich) => {
                    rich.text.push('\n');
                    rich
                }
                none => none.insert(Rich::default()),
            };
            value.as_array().into_iter().flatten().for_each(|n| inline(n, &Style::default(), line));
            continue;
        }
        flush(&mut out, &mut lines);
        out.push(match kind {
            "HEADING" => Block::Heading(node["level"].as_u64().unwrap_or(1) as u8, rich(value)),
            "CODE" => {
                after_code = true;
                let text: Vec<&str> = value.as_array().into_iter().flatten().filter_map(|l| l["value"]["value"].as_str()).collect();
                let language = node["language"].as_str().map(str::trim).filter(|l| !l.is_empty() && *l != "none").map(str::to_owned);
                Block::Code { language, text: text.join("\n") }
            }
            "QUOTE" => Block::Quote(blocks(value)),
            "UNORDERED_LIST" | "ORDERED_LIST" | "TASKS" => Block::List(
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| {
                        let marker = match (i["type"].as_str(), i["number"].as_u64()) {
                            (Some("TASK"), _) => Marker::Task(i["status"].as_bool().unwrap_or(false)),
                            (_, Some(n)) => Marker::Number(n.min(u32::MAX.into()) as u32),
                            _ => Marker::Bullet,
                        };
                        Item { marker, text: rich(&i["value"]) }
                    })
                    .collect(),
            ),
            "BIG_EMOJI" => {
                let shown: Vec<String> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|n| {
                        let mut r = Rich::default();
                        inline(n, &Style::default(), &mut r);
                        r.text
                    })
                    .collect();
                Block::BigEmoji(shown.join(" "))
            }
            other => Block::Text(Rich { text: format!("<{other}>"), spans: Vec::new() }),
        });
    }
    flush(&mut out, &mut lines);
    out
}

fn describe(blocks: &[Block]) -> String {
    let rich = |r: &Rich| {
        let spans: Vec<String> = r
            .spans
            .iter()
            .map(|s| {
                let st = &s.style;
                let flags: String = [(st.bold, 'b'), (st.italic, 'i'), (st.strike, 's'), (st.code, 'c')].iter().filter(|f| f.0).map(|f| f.1).collect();
                format!("{flags}{}={:?}", st.target.as_ref().map(|t| format!(" {t:?}")).unwrap_or_default(), &r.text[s.range.clone()])
            })
            .collect();
        format!("{:?} [{}]", r.text, spans.join(", "))
    };
    let one = |b: &Block| match b {
        Block::Text(r) => format!("Text {}", rich(r)),
        Block::Heading(n, r) => format!("H{n} {}", rich(r)),
        Block::Quote(q) => format!("Quote({})", describe(q)),
        Block::List(items) => format!("List({})", items.iter().map(|i| format!("{:?} {}", i.marker, rich(&i.text))).collect::<Vec<_>>().join("; ")),
        other => format!("{other:?}"),
    };
    blocks.iter().map(one).collect::<Vec<_>>().join(" | ")
}

fn time(label: &str, text: &str) -> f64 {
    let runs = 50;
    let start = Instant::now();
    for _ in 0..runs {
        std::hint::black_box(parse(std::hint::black_box(text)));
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs);
    if !label.is_empty() {
        println!("{label}: {ms:.4} ms");
    }
    ms
}

fn timings() {
    time("ordinary line", "Hello @dana, the *new* list is at https://example.com/docs :smile:");
    time("plain line", "Shall we order the new printers? I think two of them would do for now.");
    // Every short mixture of the characters that mean something, repeated to 5,000 characters.
    const SPECIAL: &[&str] = &[
        "*", "_", "[", ">", "`", "~", ":", "(", ")", "]", "<", "|", "@", "#", ".", "/", "-", "\\", "!", " ", "\n", "a", "](", "```", "http://", "a.", "> ", "- ", "😀",
    ];
    let mut worst = (0.0, String::new());
    for a in SPECIAL {
        for b in SPECIAL {
            for c in SPECIAL {
                let unit = format!("{a}{b}{c}");
                let text: String = unit.chars().cycle().take(5000).collect();
                let start = Instant::now();
                std::hint::black_box(parse(&text));
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                if ms > worst.0 {
                    let ms = time("", &text);
                    if ms > worst.0 {
                        worst = (ms, unit);
                    }
                }
            }
        }
    }
    for c in ["*", "_", "[", ">", "`", "~", ":"] {
        time(&format!("5000 × {c}"), &c.repeat(5000));
    }
    // Openers that never close, after each other.
    let mut seed = 7u64;
    for _ in 0..3000 {
        let text: String = (0..5000)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ['*', '_', '[', '>', '`', '~', ':', ' ', 'a', ']', '(', '.'][(seed >> 33) as usize % [7, 8, 9, 12][(seed >> 20) as usize % 4]]
            })
            .collect();
        let start = Instant::now();
        std::hint::black_box(parse(&text));
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if ms > worst.0 {
            let ms = time("", &text);
            if ms > worst.0 {
                worst = (ms, "random".into());
            }
        }
    }
    println!("slowest 5,000 special characters: {:.3} ms ({:?} repeated)", worst.0, worst.1);
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("time") {
        return timings();
    }
    let (mut total, mut different) = (0, 0);
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(case) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(message) = case["msg"].as_str().filter(|_| case["md"].is_array()) else { continue };
        total += 1;
        let (ours, theirs) = (parse(message), blocks(&case["md"]));
        if ours != theirs {
            different += 1;
            println!("{message:?}\n  ours:   {}\n  theirs: {}", describe(&ours), describe(&theirs));
        }
    }
    println!("{total} texts, {different} differ");
}
