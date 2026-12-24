//! The size of the text, and of everything around it that has to grow with it.

use crate::settings::Settings;
use gpui_kit::component::Theme;
use gpui_kit::*;

actions!(zoom, [Bigger, Smaller, NormalSize]);

pub fn keys() -> [KeyBinding; 4] {
    // The key with the + is Ctrl+= without Shift on many keyboards.
    [KeyBinding::new("ctrl-+", Bigger, None), KeyBinding::new("ctrl-=", Bigger, None), KeyBinding::new("ctrl--", Smaller, None), KeyBinding::new("ctrl-0", NormalSize, None)]
}

const SETTING: &str = "text_size";
const NORMAL: f32 = 16.;
/// What the toolkit measures everything in, in pixels. Most text is a little smaller than that.
const SIZES: [f32; 10] = [12., 13., 14., 15., NORMAL, 17., 18., 20., 22., 24.];

/// So many pixels with text of the normal size.
pub fn unit(pixels: f32) -> Rems {
    rems(pixels / NORMAL)
}

/// How much bigger than normal everything is.
pub fn scale(window: &Window) -> f32 {
    f32::from(window.rem_size()) / NORMAL
}

/// The place in the list of sizes. Whatever is in the settings, it is one of them.
fn at(saved: Option<&str>) -> usize {
    let size = saved.and_then(|s| s.parse().ok()).filter(|s: &f32| s.is_finite()).unwrap_or(NORMAL);
    let off = |i: &usize| (SIZES[*i] - size).abs();
    (0..SIZES.len()).min_by(|a, b| off(a).total_cmp(&off(b))).unwrap_or(0)
}

fn step(from: usize, by: isize) -> usize {
    from.saturating_add_signed(by).min(SIZES.len() - 1)
}

/// Themes don't know about it, so it follows each of them.
pub fn apply_saved(cx: &mut App) {
    let size = px(SIZES[at(Settings::get(SETTING, cx))]);
    Theme::update(cx, |theme| theme.font_size = size);
}

/// One size up or down, or with `None` back to normal.
pub fn change(by: Option<isize>, cx: &mut App) {
    let next = by.map_or(NORMAL, |by| SIZES[step(at(Settings::get(SETTING, cx)), by)]);
    Settings::set(SETTING, &next.to_string(), cx);
    apply_saved(cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn sizes_go_up_and_down_and_stop_at_the_ends() {
        let normal = at(None);
        assert_eq!(SIZES[normal], NORMAL);
        assert_eq!([at(Some("16")), at(Some("nonsense")), at(Some("NaN"))], [normal; 3]);
        assert_eq!([SIZES[at(Some("900"))], SIZES[at(Some("-3"))]], [24., 12.]);
        assert_eq!([SIZES[step(normal, 1)], SIZES[step(normal, -1)]], [17., 15.]);
        assert_eq!([step(0, -1), step(SIZES.len() - 1, 1)], [0, SIZES.len() - 1]);
    }
}
