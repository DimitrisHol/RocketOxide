//! Our entries in Windows' notification list, and how many may appear at once. The toolkit removes the ones it still knows.

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::UI::Notifications::ToastNotificationManager;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::core::{HSTRING, Result, w};

/// The name Windows files our pop-ups under.
pub const APP: &str = "RocketOxide";
/// The tag of the one pop-up that stands for many. The others are tagged with their chat.
pub const MANY: &str = "many";

const AT_ONCE: usize = 4;
const SOON: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(30);

/// Keeps a flood of messages from flooding Windows with pop-ups: after a few, one says there is more, and then none for a while.
#[derive(Default)]
pub struct Limit {
    shown: VecDeque<Instant>,
    quiet_until: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Show {
    This,
    /// One that stands for this and whatever follows.
    Many,
    Nothing,
}

impl Limit {
    pub fn next(&mut self, now: Instant) -> Show {
        if self.quiet_until.is_some_and(|t| now < t) {
            return Show::Nothing;
        }
        self.shown.retain(|t| now.duration_since(*t) < SOON);
        if self.shown.len() < AT_ONCE {
            self.shown.push_back(now);
            return Show::This;
        }
        self.shown.clear();
        self.quiet_until = Some(now + QUIET);
        Show::Many
    }
}

/// Removes all of them, also those left by an earlier start of the app, which would do nothing when clicked.
pub fn clear() -> Result<()> {
    ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(APP))
}

/// The largest picture in an icon file, which is a PNG there.
fn png(icon: &[u8]) -> Option<&[u8]> {
    let number = |at: usize| Some(u32::from_le_bytes(icon.get(at..at + 4)?.try_into().ok()?) as usize);
    (0..*icon.get(4)? as usize).filter_map(|i| {
        let (length, start) = (number(6 + i * 16 + 8)?, number(6 + i * 16 + 12)?);
        icon.get(start..start + length).filter(|p| p.starts_with(b"\x89PNG"))
    }).max_by_key(|p| p.len())
}

/// Tells Windows which icon goes with our pop-ups. It wants the picture as a file, under another name when it is another
/// picture. The name to show beside it comes from the toolkit.
pub fn brand(folder: &Path, key: &str, icon: &[u8]) -> Result<()> {
    let file = folder.join(format!("icon-{key}.png"));
    if let Some(picture) = png(icon).filter(|p| std::fs::metadata(&file).map_or(true, |m| m.len() != p.len() as u64)) {
        std::fs::write(&file, picture)?;
    }
    let (entry, path) = (HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP}")), HSTRING::from(file.as_os_str()));
    // SAFETY: the text ends with a zero, which is counted, and outlives the call.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &entry, w!("IconUri"), REG_SZ.0, Some(path.as_ptr().cast()), (path.len() as u32 + 1) * 2) }.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_picture_for_the_pop_ups() {
        for icon in crate::looks::files() {
            let picture = png(icon).unwrap();
            assert_eq!(&picture[16..24], [0, 0, 1, 0, 0, 0, 1, 0], "256 by 256");
        }
        assert_eq!((png(b""), png(b"\0\0\x01\0\x05\0")), (None, None));
    }

    #[test]
    fn a_flood_shows_a_few_then_one_for_the_rest_then_none_for_a_while() {
        let (mut limit, start) = (Limit::default(), Instant::now());
        let mut at = |ms: u64| limit.next(start + Duration::from_millis(ms));
        assert_eq!((0..500).map(|i| at(i)).filter(|s| *s == Show::This).count(), AT_ONCE);
        assert_eq!(at(29_000), Show::Nothing);
        assert_eq!(at(31_000), Show::This);
        // Now and then is never held back.
        assert!((0..50).all(|i| at(60_000 + i * 4_000) == Show::This));
        // A flood that never ends: five every half minute at most.
        assert!((0..3_000).filter(|i| at(500_000 + i * 100) != Show::Nothing).count() <= 55);
    }

    #[test]
    fn the_one_for_the_rest_comes_once() {
        let (mut limit, now) = (Limit::default(), Instant::now());
        let shown: Vec<Show> = (0..100).map(|_| limit.next(now)).collect();
        assert_eq!(shown.iter().position(|s| *s == Show::Many), Some(AT_ONCE));
        assert_eq!(shown.iter().filter(|s| **s == Show::Many).count(), 1);
    }
}
