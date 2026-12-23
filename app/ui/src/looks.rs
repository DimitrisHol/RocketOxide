//! The app's own icon. There are a few to choose from, and the window and its taskbar button change at once.

use crate::popups;
use crate::settings::Settings;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::*;
use raw_window_handle::RawWindowHandle;
use std::borrow::Cow;
use std::cell::OnceCell;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, PostMessageW, SM_CXICON, SM_CXSMICON, WM_SETICON};
use windows::core::{PCWSTR, Result};

/// Key, name, the drawing for small sizes and the icon file, in the order of `rocketoxide.rc`, which numbers them from 1. The exe file itself always shows the first.
const ICONS: [(&str, &str, &str, &[u8]); 4] = [
    ("oxide", "O for Oxide", "own/app/oxide-small.svg", include_bytes!("../icons/app/oxide.ico")),
    ("orbit", "Orbit", "own/app/orbit-small.svg", include_bytes!("../icons/app/orbit.ico")),
    ("pixels", "Pixels", "own/app/pixels-12.svg", include_bytes!("../icons/app/pixels.ico")),
    ("close-up", "Close-up", "own/app/close-up-small.svg", include_bytes!("../icons/app/close-up.ico")),
];

#[cfg(test)]
pub fn files() -> impl Iterator<Item = &'static [u8]> {
    ICONS.iter().map(|i| i.3)
}

fn saved(cx: &App) -> usize {
    Settings::get("icon", cx).and_then(|key| ICONS.iter().position(|(k, ..)| *k == key)).unwrap_or(0)
}

/// The drawing of the chosen icon that is still clear when it is small.
pub fn drawing(cx: &App) -> Option<Cow<'static, [u8]>> {
    cx.asset_source().load(path(cx)).ok().flatten()
}

/// The same, to draw it in a window.
pub fn path(cx: &App) -> &'static str {
    ICONS[saved(cx)].2
}

type Pair = [(u32, isize); 2];

/// Every icon, large for the taskbar and small for the title bar. Loaded once, because the window goes on using them.
fn load() -> Result<[Pair; ICONS.len()]> {
    let mut all = [[(ICON_BIG, 0), (ICON_SMALL, 0)]; ICONS.len()];
    // SAFETY: plain calls with constants. The numbers stand for icons built into this exe.
    unsafe {
        let module = GetModuleHandleW(None)?;
        for (i, pair) in all.iter_mut().enumerate() {
            // The taskbar would shrink a full-sized one to three quarters, and blur it.
            for ((_, icon), side) in pair.iter_mut().zip([GetSystemMetrics(SM_CXICON) * 3 / 4, GetSystemMetrics(SM_CXSMICON)]) {
                *icon = LoadImageW(Some(module.into()), PCWSTR((i + 1) as _), IMAGE_ICON, side, side, LR_DEFAULTCOLOR)?.0 as isize;
            }
        }
    }
    Ok(all)
}

fn show(window: HWND, chosen: usize) -> Result<()> {
    thread_local!(static LOADED: OnceCell<[Pair; ICONS.len()]> = const { OnceCell::new() });
    LOADED.with(|loaded| {
        if loaded.get().is_none() {
            let _ = loaded.set(load()?);
        }
        for (kind, icon) in loaded.get().map(|all| all[chosen]).into_iter().flatten() {
            // SAFETY: the icons are never destroyed. Posted, not sent, so that Windows doesn't call back into an update.
            unsafe { PostMessageW(Some(window), WM_SETICON, WPARAM(kind as usize), LPARAM(icon))? };
        }
        Ok(())
    })
}

/// Puts the chosen icon on the window, and on the pop-ups of Windows.
pub fn apply_saved(window: &Window, cx: &App) {
    if let Ok(RawWindowHandle::Win32(h)) = raw_window_handle::HasWindowHandle::window_handle(window).map(|h| h.as_raw())
        && let Err(e) = show(HWND(h.hwnd.get() as *mut _), saved(cx)) {
        eprintln!("the icon was not changed: {e}");
    }
    let (key, .., icon) = ICONS[saved(cx)];
    // Windows has one entry for all copies of the app, and it is not for a test to change.
    if std::env::var_os("RO_DATA").is_none() && let Err(e) = popups::brand(&crate::data_folder(), key, icon) {
        eprintln!("pop-ups have no icon: {e}");
    }
}

/// All of them in a row. A click uses one, and nothing closes, so the next can be tried.
pub fn choices(cx: &App) -> impl IntoElement + use<> {
    let (now, chosen, other) = (saved(cx), cx.theme().primary, cx.theme().transparent);
    h_flex().gap_2().children(ICONS.iter().enumerate().map(|(i, &(key, name, drawing, _))| {
        Button::new(SharedString::from(format!("icon-{key}"))).ghost().size(px(60.)).p_0().accessibility_label(name).tooltip(name)
            .border_2().border_color(if i == now { chosen } else { other })
            .child(img(drawing).size(px(48.)))
            .on_click(move |_, window, cx| {
                Settings::set("icon", key, cx);
                apply_saved(window, cx);
                window.refresh();
            })
    }))
}
