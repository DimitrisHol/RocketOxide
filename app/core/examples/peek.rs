//! What a test stored, which nothing else can read. Each writes a readable copy to a new file.
//! `peek <data folder> database <new file>`
//! `peek <data folder> picture <id> <new file>`
//! `peek <data folder> person|room <name or id> <new file>`: the profile photo, empty when there is known to be none.
use rocketoxide_core::{avatars::{self, Avatar}, files, store, vault::Vault};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = Path::new(&args[0]);
    assert!(data.join("key").exists(), "nothing was stored there");
    let vault = Vault::open(data).unwrap();
    let args: Vec<&str> = args[1..].iter().map(String::as_str).collect();
    let (found, to) = match args[..] {
        ["database", to] => return store::export(&data.join("chat.sqlite"), &vault, Path::new(to)).unwrap(),
        ["picture", id, to] => (files::read_picture(&vault, id), to),
        ["person", name, to] => (avatars::answer(&vault, &Avatar::Person(name.into())), to),
        ["room", rid, to] => (avatars::answer(&vault, &Avatar::Room(rid.into())), to),
        _ => panic!("see the top of peek.rs"),
    };
    match found {
        Some(bytes) => std::fs::write(to, bytes).unwrap(),
        None => std::process::exit(2),
    }
}
