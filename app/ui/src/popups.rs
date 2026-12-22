//! Our entries in Windows' notification list. The toolkit removes the ones it still knows.

use windows::UI::Notifications::ToastNotificationManager;
use windows::core::{HSTRING, Result};

/// The name Windows files our pop-ups under.
pub const APP: &str = "RocketOxide";

/// Removes all of them, also those left by an earlier start of the app, which would do nothing when clicked.
pub fn clear() -> Result<()> {
    ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(APP))
}
