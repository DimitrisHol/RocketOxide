//! Our entries in Windows' notification list, and how many may appear at once. The toolkit removes the ones it still knows.

use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::UI::Notifications::ToastNotificationManager;
use windows::core::{HSTRING, Result};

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

#[cfg(test)]
mod tests {
    use super::*;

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
