//! Fills a database from JSON lines on stdin, for tests that need a lot of stored history at once.
//! `fill <folder> [copies]`: more than one copy makes the history that much larger, and times searches in it.
use rocketoxide_core::{model::{Message, Subscription}, store::Store};
use std::{collections::HashMap, io::BufRead, time::Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let copies: i64 = args.get(2).map_or(1, |n| n.parse().unwrap());
    std::fs::create_dir_all(&args[1]).unwrap();
    let file = std::path::Path::new(&args[1]).join("chat.sqlite");
    let mut store = Store::open_readable(&file).unwrap();
    let mut chats: HashMap<String, Vec<Message>> = HashMap::new();
    for line in std::io::stdin().lock().lines() {
        let v: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        if let Some(m) = Message::parse(&v["msg"]) {
            for c in 0..copies {
                let (id, ts) = (if c == 0 { m.id.clone() } else { format!("{}-{c}", m.id) }, m.ts - c * 90 * 86_400_000);
                chats.entry(m.rid.clone()).or_default().push(Message { id, ts, updated_at: ts, ..m.clone() });
            }
        } else if let Some(s) = Subscription::parse(&v["sub"]) {
            store.save_subscriptions(&[s]).unwrap();
        } else if let Some(k) = v["meta"].as_str() {
            store.set_meta(k, v["value"].as_str().unwrap()).unwrap();
        }
    }
    let t = Instant::now();
    for (rid, mut l) in chats {
        l.sort_by_key(|m| m.ts);
        store.save_page(&rid, &l, None, usize::MAX).unwrap();
    }
    println!("{} messages stored in {:.1} s, {} MB", store.message_count().unwrap(), t.elapsed().as_secs_f32(), std::fs::metadata(&file).unwrap().len() >> 20);
    if copies > 1 {
        let rooms = store.rooms().unwrap();
        let time = |what: &str, f: &mut dyn FnMut() -> usize| {
            let mut all: Vec<f64> = Vec::new();
            let mut n = 0;
            for _ in 0..30 {
                let t = Instant::now();
                n = f();
                all.push(t.elapsed().as_secs_f64() * 1000.);
            }
            all.sort_by(f64::total_cmp);
            println!("{what:<34} {n:>4} rows   typical {:>7.2} ms   slowest {:>7.2} ms", all[15], all[29]);
        };
        for q in ["pr", "prin", "printer", "screen p", "printer screen", "printer screen slow server", "needle", "zzz"] {
            time(&format!("search \"{q}\""), &mut || store.search(q, 100).unwrap().len());
        }
        time("open every chat once, last 200", &mut || rooms.iter().map(|r| store.latest(&r.rid, 200).unwrap().len()).sum::<usize>() / rooms.len());
    }
}
