//! The app's own title bar, in the colours of the theme, instead of the one Windows draws. Windows still does the moving,
//! the double click, snapping and resizing: the toolkit tells it where the bar and its buttons are.

use crate::looks;
use crate::zoom::unit;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, TitleBar, h_flex, v_flex};
use gpui_kit::*;

/// Not measured with `unit`: a bigger text is for reading, and the window's buttons stay where they are.
pub const HIGH: f32 = 32.;
/// As wide as those of Windows.
const BUTTON: f32 = 46.;

/// A page with the bar over it. Nothing on the page reaches over the bar, so the window can always be moved and closed.
pub fn framed(page: impl IntoElement, window: &Window, cx: &App) -> Div {
    let t = cx.theme();
    let plain = (t.secondary_hover, t.foreground);
    let button = |id: &'static str, name: &'static str, sign: IconName, area: WindowControlArea, (under, over): (Hsla, Hsla)| {
        div().id(id).role(Role::Button).aria_label(name).w(px(BUTTON)).h_full().flex_none().flex().items_center().justify_center()
            .window_control_area(area).hover(move |d| d.bg(under).text_color(over))
            .child(Icon::new(sign).size(px(14.))).test_support()
    };
    let (larger, sign) = if window.is_maximized() { ("Restore", IconName::WindowRestore) } else { ("Maximise", IconName::WindowMaximize) };
    let name = h_flex().gap_2().child(img(looks::path(cx)).size(px(16.))).child(div().text_size(unit(12.)).text_color(t.muted_foreground).child("RocketOxide"));
    let bar = h_flex().id("window-bar").flex_none().w_full().h(px(HIGH)).bg(t.sidebar).text_color(t.foreground).border_b_1().border_color(t.sidebar_border)
        .child(div().flex_1().min_w_0().h_full()
            .child(TitleBar::new().window_controls(false).h(px(HIGH - 1.)).pl(px(10.)).border_b_0().bg(transparent_black()).child(name)))
        .child(button("minimise", "Minimise", IconName::WindowMinimize, WindowControlArea::Min, plain))
        .child(button("maximise", larger, sign, WindowControlArea::Max, plain))
        // The red of Windows, which people aim for without reading.
        .child(button("close", "Close", IconName::WindowClose, WindowControlArea::Close, (rgb(0xc42b1c).into(), white())))
        .test_support();
    v_flex().size_full().bg(t.background).child(bar).child(div().flex_1().min_h_0().w_full().relative().child(page))
}
