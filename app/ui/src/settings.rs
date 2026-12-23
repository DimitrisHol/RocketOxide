//! What the user chose, such as the theme. A small text file of its own, so logging out keeps it.

use gpui_kit::{App, BorrowAppContext as _, Global};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Settings {
    file: PathBuf,
    values: BTreeMap<String, String>,
}

impl Global for Settings {}

impl Settings {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join("settings.txt");
        let values = std::fs::read_to_string(&file).unwrap_or_default().lines()
            .filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).collect();
        Self { file, values }
    }

    pub fn read_only(&self) -> bool {
        self.values.get("read_only").is_some_and(|v| v == "yes")
    }

    /// A line `trial = https://chat.example.com`: one try on that server, read-only and for a few minutes.
    pub fn trial(&self) -> Option<&str> {
        self.values.get("trial").map(String::as_str).filter(|v| !v.is_empty())
    }

    pub fn get<'a>(key: &str, cx: &'a App) -> Option<&'a str> {
        cx.try_global::<Self>()?.values.get(key).map(String::as_str)
    }

    pub fn set(key: &str, value: &str, cx: &mut App) {
        cx.update_global::<Self, _>(|s, _| s.put(key, value));
    }

    fn put(&mut self, key: &str, value: &str) {
        self.values.insert(key.to_owned(), value.to_owned());
        let text: String = self.values.iter().map(|(k, v)| format!("{k} = {v}\n")).collect();
        if let Err(e) = std::fs::write(&self.file, text) {
            eprintln!("settings were not saved: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn choices_are_kept() {
        let folder = std::env::temp_dir().join(format!("rocketoxide-settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut s = Settings::load(&folder);
        s.put("theme", "nord");
        s.put("theme", "tokyo-night");
        assert_eq!(Settings::load(&folder).values.get("theme").map(String::as_str), Some("tokyo-night"));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
