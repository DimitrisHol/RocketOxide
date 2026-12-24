//! Pop-ups of our own, in the corner where Windows shows its: those with something drawn behind the text, which Windows can't do.

use crate::looks;
use crate::settings::Settings;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::hash::{BuildHasher as _, RandomState};
use std::sync::Arc;
use std::time::Duration;

/// Key and name. The first is the one Windows draws.
pub const DESIGNS: [(&str, &str); 6] = [("plain", "Plain, drawn by Windows"), ("arcs", "Arcs"), ("flight", "Flight path"), ("planet", "Planet"), ("icon", "Your app icon"), ("pixels", "Pixels")];
const DESIGN: &str = "pop_up_design";

pub const WIDE: f32 = 364.;
pub const HIGH: f32 = 112.;
/// Between two of them, and to the edges of the screen.
const GAP: f32 = 12.;
/// On screen at once. A flood is stopped before it gets here.
const MOST: usize = 5;
const SHOWN: Duration = Duration::from_secs(6);
const STEP: Duration = Duration::from_millis(250);
/// A longer text reaches the drawing, which is weaker then.
const SHORT: usize = 34;

/// Those the user picked, which take turns. Never none.
pub fn picked(cx: &App) -> Vec<&'static str> {
    named(Settings::get(DESIGN, cx))
}

/// Those of a list with commas, in the order above. An earlier version kept just one, which reads the same.
fn named(saved: Option<&str>) -> Vec<&'static str> {
    let all: Vec<_> = DESIGNS.iter().map(|d| d.0).filter(|key| saved.is_some_and(|s| s.split(',').any(|part| part.trim() == *key))).collect();
    if all.is_empty() { vec![DESIGNS[0].0] } else { all }
}

/// Picks one, or lets it go again. The last one stays.
pub fn toggle(key: &'static str, cx: &mut App) {
    Settings::set(DESIGN, &toggled(&picked(cx), key).join(","), cx);
}

fn toggled(picked: &[&'static str], key: &'static str) -> Vec<&'static str> {
    let mut all = picked.to_vec();
    match all.iter().position(|k| *k == key) {
        Some(at) if all.len() > 1 => drop(all.remove(at)),
        Some(_) => {}
        None => all.push(key),
    }
    named(Some(&all.join(",")))
}

/// The design of the pop-up that was last made.
#[derive(Default)]
struct Last(&'static str);

impl Global for Last {}

/// The design for the next pop-up: any of the picked ones but the last. One to try takes them in order, so that all are seen.
pub fn next(to_try: bool, cx: &mut App) -> &'static str {
    let (picked, last) = (picked(cx), cx.default_global::<Last>().0);
    let design = if to_try { after(&picked, last) } else { other(&picked, last, RandomState::new().hash_one(0)) };
    cx.default_global::<Last>().0 = design;
    design
}

fn after(picked: &[&'static str], last: &str) -> &'static str {
    let at = DESIGNS.iter().position(|d| d.0 == last);
    let later = |key: &&&str| DESIGNS.iter().position(|d| d.0 == **key) > at;
    picked.iter().find(later).copied().unwrap_or(picked[0])
}

fn other(picked: &[&'static str], last: &str, roll: u64) -> &'static str {
    let rest: Vec<_> = picked.iter().copied().filter(|k| *k != last || picked.len() == 1).collect();
    rest[(roll % rest.len() as u64) as usize]
}

/// How one looks. 1 is the size it has on screen. The picture gets a square of 56.
pub fn card(design: &str, title: SharedString, text: SharedString, picture: impl IntoElement, by: f32, cx: &App) -> Div {
    let at = |x: f32| px(x * by);
    let weak = if text.chars().count() > SHORT { 0.4 } else { 1. };
    let icon = looks::path(cx);
    div().relative().w(at(WIDE)).h(at(HIGH)).flex_none().overflow_hidden().bg(rgb(0x1f1f1f)).text_color(white()).font_family("Segoe UI")
        .map(|d| match design {
            "plain" => d,
            "icon" => d.child(img(icon).absolute().left(at(222.)).top(at(-12.)).size(at(162.)).opacity(0.3 * weak)),
            _ => d.child(img(SharedString::from(format!("own/backdrop/{design}.svg"))).absolute().top_0().left_0().size_full().opacity(weak)),
        })
        .child(img(icon).absolute().left(at(16.)).top(at(12.)).size(at(17.)))
        .child(div().absolute().left(at(40.)).top(at(11.)).text_size(at(12.)).line_height(at(18.)).child("RocketOxide"))
        .child(div().absolute().left(at(16.)).top(at(40.)).size(at(56.)).child(picture))
        .child(div().absolute().left(at(86.)).top(at(39.)).w(at(262.)).flex().flex_col()
            .child(div().text_size(at(15.)).line_height(at(20.)).font_weight(FontWeight::SEMIBOLD).truncate().child(title))
            .child(div().text_size(at(14.)).line_height(at(19.)).text_color(rgb(0xb4b4b4)).line_clamp(2).text_ellipsis().child(text)))
}

/// What to show, and what a click does.
pub struct New {
    pub tag: String,
    pub design: &'static str,
    pub title: SharedString,
    pub text: SharedString,
    pub picture: Option<Arc<RenderImage>>,
    pub clicked: Box<dyn Fn()>,
}

struct Banner {
    new: New,
    held: bool,
}

impl Render for Banner {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let New { design, title, text, picture, .. } = &self.new;
        let picture = div().size_full().children(picture.clone().map(|p| img(ImageSource::Render(p)).size_full()));
        card(design, title.clone(), text.clone(), picture, 1., cx).id("banner").border_1().border_color(rgb(0x3a3a3a)).cursor_pointer()
            .on_hover(cx.listener(|this, over, _, _| this.held = *over))
            .on_click(cx.listener(|this, _, window, _| {
                (this.new.clicked)();
                window.remove_window();
            }))
            .child(div().id("close-banner").absolute().top_0().right_0().size(px(36.)).flex().items_center().justify_center().text_size(px(13.)).text_color(rgb(0xb4b4b4))
                .hover(|d| d.text_color(white())).child("✕")
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    window.remove_window();
                }))
    }
}

struct Place {
    tag: String,
    number: u64,
    /// Not there yet while Windows makes it.
    window: Option<WindowHandle<Banner>>,
}

/// Those on screen, from the bottom up.
#[derive(Default)]
struct Places {
    all: [Option<Place>; MOST],
    last: u64,
}

impl Global for Places {}

pub fn show(new: New, cx: &mut App) {
    hide(&new.tag, cx);
    let Some(screen) = cx.primary_display() else { return };
    let places = cx.default_global::<Places>();
    let Some(at) = places.all.iter().position(Option::is_none) else { return };
    places.last += 1;
    let number = places.last;
    places.all[at] = Some(Place { tag: new.tag.clone(), number, window: None });
    let corner = screen.visible_bounds().bottom_right();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(corner.x - px(WIDE + GAP), corner.y - px((HIGH + GAP) * (at + 1) as f32)), size(px(WIDE), px(HIGH))))),
        display_id: Some(screen.id()),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    let opening = cx.open_window(options, |window, cx| cx.new(|cx| {
        cx.spawn_in(window, async move |this: WeakEntity<Banner>, cx| {
            let mut left = SHOWN;
            while !left.is_zero() {
                cx.background_executor().timer(STEP).await;
                let Ok(held) = this.read_with(cx, |this, _| this.held) else { return };
                if !held {
                    left = left.saturating_sub(STEP);
                }
            }
            this.update_in(cx, |_, window, _| window.remove_window()).ok();
        }).detach();
        Banner { new, held: false }
    }));
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let place = cx.default_global::<Places>().all.iter_mut().find(|p| p.as_ref().is_some_and(|p| p.number == number));
            match (opened, place) {
                (Ok(window), Some(Some(place))) => place.window = Some(window),
                (Ok(window), _) => close(window, cx), // it was hidden meanwhile
                (Err(e), place) => {
                    eprintln!("a pop-up was not shown: {e}");
                    place.map(Option::take);
                }
            }
        });
    }).detach();
}

pub fn hide(tag: &str, cx: &mut App) {
    let found = cx.default_global::<Places>().all.iter_mut().find(|p| p.as_ref().is_some_and(|p| p.tag == tag)).and_then(Option::take);
    if let Some(window) = found.and_then(|p| p.window) {
        close(window, cx);
    }
}

pub fn clear(cx: &mut App) {
    let all = std::mem::take(&mut cx.default_global::<Places>().all);
    all.into_iter().flatten().filter_map(|p| p.window).for_each(|w| close(w, cx));
}

/// Afterwards, because this may come from an update of that very window.
fn close(window: WindowHandle<Banner>, cx: &mut App) {
    cx.defer(move |cx| { window.update(cx, |_, window, _| window.remove_window()).ok(); });
}

/// A window is gone, so its place is free.
pub fn closed(id: WindowId, cx: &mut App) {
    for place in &mut cx.default_global::<Places>().all {
        if place.as_ref().is_some_and(|p| p.window.is_some_and(|w| w.window_id() == id)) {
            *place = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{after, named, other, toggled};
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn the_picked_designs_are_read_and_changed() {
        assert_eq!([named(None), named(Some("")), named(Some("gone"))], [["plain"], ["plain"], ["plain"]]);
        assert_eq!(named(Some("planet")), ["planet"], "as an earlier version kept it");
        assert_eq!(named(Some("pixels, arcs,gone")), ["arcs", "pixels"]);
        assert_eq!(toggled(&["planet"], "arcs"), ["arcs", "planet"]);
        assert_eq!(toggled(&["arcs", "planet"], "arcs"), ["planet"]);
        assert_eq!(toggled(&["planet"], "planet"), ["planet"], "one stays");
    }

    #[test]
    fn no_design_comes_twice_in_a_row() {
        let picked = ["plain", "arcs", "planet"];
        let mut last = "";
        let mut seen = [0; 3];
        for roll in 0..300u64 {
            let next = other(&picked, last, roll.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32);
            assert_ne!(next, last);
            seen[picked.iter().position(|k| *k == next).unwrap()] += 1;
            last = next;
        }
        assert!(seen.iter().all(|n| *n > 30), "{seen:?}");
        assert_eq!(other(&["arcs"], "arcs", 7), "arcs");
    }

    #[test]
    fn trying_goes_through_them_in_turn() {
        let picked = ["arcs", "planet", "pixels"];
        assert_eq!([after(&picked, ""), after(&picked, "arcs"), after(&picked, "flight"), after(&picked, "pixels")], ["arcs", "planet", "planet", "arcs"]);
    }
}
