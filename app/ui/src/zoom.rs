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
/// What the toolkit measures everything in, in pixels. Most text is a little smaller than that.
const NORMAL: f32 = 16.;
pub const SMALLEST: f32 = 12.;
pub const LARGEST: f32 = 24.;

/// So many pixels with text of the normal size.
pub fn unit(pixels: f32) -> Rems {
    rems(pixels / NORMAL)
}

/// How much bigger than normal everything is.
pub fn scale(window: &Window) -> f32 {
    f32::from(window.rem_size()) / NORMAL
}

/// The size there is nearest to what someone typed, or none for what is no number.
pub fn number(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|s| s.is_finite()).map(|s| s.round().clamp(SMALLEST, LARGEST))
}

/// Whatever is in the settings, it is one of the sizes.
pub fn saved(cx: &App) -> f32 {
    Settings::get(SETTING, cx).and_then(number).unwrap_or(NORMAL)
}

/// Themes don't know about it, so it follows each of them.
pub fn apply_saved(cx: &mut App) {
    let size = px(saved(cx));
    Theme::update(cx, |theme| theme.font_size = size);
}

pub fn set(size: f32, cx: &mut App) {
    Settings::set(SETTING, &size.clamp(SMALLEST, LARGEST).to_string(), cx);
    apply_saved(cx);
}

/// One size up or down, or with `None` back to normal.
pub fn change(by: Option<isize>, cx: &mut App) {
    set(by.map_or(NORMAL, |by| saved(cx) + by as f32), cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn what_is_typed_or_saved_becomes_a_size() {
        assert_eq!(["16", " 13 ", "19.4", "900", "-3"].map(number), [16., 13., 19., 24., 12.].map(Some));
        assert_eq!(["", "nonsense", "NaN", "inf", "1x"].map(number), [None; 5]);
    }
}
