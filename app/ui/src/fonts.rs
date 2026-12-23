//! Fonts to try, until the user has picked one. Then this goes away: the module, its section in the settings and its line
//! in `themes.rs`.

use crate::settings::Settings;
use crate::window::ChatWindow;
use crate::zoom::unit;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::OnceCell;
use windows::Win32::Graphics::Gdi::LOGFONTW;
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETICONTITLELOGFONT, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};

/// What was picked. Empty is the default.
const SETTING: &str = "font";
/// The toolkit's name for the font of Windows.
const SYSTEM: &str = ".SystemUIFont";
const TO_TRY: [&str; 19] = ["Segoe UI Variable", "Segoe UI", "Inter", "Geist", "Roboto", "Open Sans", "Noto Sans", "IBM Plex Sans", "Bahnschrift", "Calibri", "Candara", "Corbel", "Tahoma", "Trebuchet MS", "Verdana", "Georgia", "Sitka Text", "Consolas", "Cascadia Mono"];

/// Themes may bring a font of their own, so this follows each of them.
pub fn apply_saved(cx: &mut App) {
    let Some(name) = Settings::get(SETTING, cx) else { return };
    let family: SharedString = if name.is_empty() { SYSTEM.into() } else { name.to_owned().into() };
    Theme::update(cx, |theme| theme.font_family = family);
}

/// The one Windows writes its own windows with, which the toolkit takes for that name.
fn system() -> String {
    let mut found = LOGFONTW::default();
    // SAFETY: the structure has the size that is given, and Windows fills it.
    let asked = unsafe { SystemParametersInfoW(SPI_GETICONTITLELOGFONT, size_of::<LOGFONTW>() as u32, Some((&raw mut found).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let name = String::from_utf16_lossy(&found.lfFaceName);
    asked.ok().map(|_| name.trim_end_matches('\0').to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Segoe UI".into())
}

/// Those of the list that are on this PC, asked once because that takes a while.
fn installed(cx: &App) -> Vec<&'static str> {
    thread_local!(static FOUND: OnceCell<Vec<&'static str>> = const { OnceCell::new() });
    FOUND.with(|found| found.get_or_init(|| {
        let all = cx.text_system().all_font_names();
        TO_TRY.into_iter().filter(|n| all.iter().any(|a| a == n)).collect()
    }).clone())
}

/// Each font in its own letters. A click writes the whole app with it.
pub fn section(cx: &mut Context<ChatWindow>) -> Div {
    let system = SharedString::from(system());
    let others = installed(cx).into_iter().filter(|n| *n != system.as_ref()).map(|n| (n, SharedString::from(n), SharedString::from(n)));
    let all: Vec<_> = std::iter::once(("", system.clone(), SharedString::from(format!("{system} (default)")))).chain(others).collect();
    let now = Settings::get(SETTING, cx).unwrap_or("").to_owned();
    let t = cx.theme();
    let (muted, border, chosen, under) = (t.muted_foreground, t.border, t.primary, t.list_hover);
    h_flex().flex_wrap().gap_2().children(all.into_iter().map(|(key, family, label)| {
        let on = key == now;
        v_flex().id(SharedString::from(format!("font-{}", family.replace(' ', "-")))).role(Role::RadioButton).aria_label(label.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .w(unit(188.)).px_2().py_1().rounded_md().border_2().border_color(if on { chosen } else { border }).cursor_pointer()
            .when(!on, |d| d.hover(move |d| d.bg(under)))
            .font_family(family)
            .child(div().text_sm().font_semibold().truncate().child(label))
            .child(div().text_xs().text_color(muted).truncate().child("Lunch at one? 0123"))
            .on_click(cx.listener(move |this, _, _, cx| {
                Settings::set(SETTING, key, cx);
                apply_saved(cx);
                this.remeasure(cx);
            })).test_support()
    }))
}
