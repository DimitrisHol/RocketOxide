//! What shows below a message for the links in it: a picture or GIF by itself, or a small card about the page.

use crate::avatars;
use crate::content::Tools;
use crate::files::{Kept, Look};
use crate::rows::Act;
use crate::zoom::unit;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rocketoxide_core::markup::Target;
use rocketoxide_core::model::{Link, elsewhere, previews};
use rocketoxide_core::web;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// The largest a picture gets, as for the other pictures in messages.
const LARGEST: (f32, f32) = (480., 360.);
/// The height of a picture of unknown size, so that nothing moves when it arrives. Its width follows then.
const UNKNOWN: (f32, f32) = (300., 200.);
const CARD: f32 = 480.;
const THUMB: f32 = 64.;

pub fn draw(links: &[Link], tools: &Tools, cx: &App) -> Vec<AnyElement> {
    previews(links, &tools.own).enumerate().map(|(i, link)| {
        let image = avatars::vault(cx).and_then(|v| web::id(&v, &link.image)).map(|id| tools.files.borrow_mut().kept(id, &link.image));
        match image {
            // One that can't be had leaves the card, which needs no picture.
            Some(Look::Failed(_)) | None => card(i, link, None, tools, cx),
            Some(look) if link.picture => picture(("preview-picture", i), link, look, tools, cx),
            Some(look) => card(i, link, Some(look), tools, cx),
        }
    }).collect()
}

/// The picture of something a bot attached, from elsewhere. Nothing when it can't be had: its link is all there is then.
pub fn attached(i: usize, link: &Link, tools: &Tools, cx: &App) -> Option<AnyElement> {
    let id = avatars::vault(cx).filter(|_| elsewhere(&link.image, &tools.own)).and_then(|v| web::id(&v, &link.image))?;
    let look = tools.files.borrow_mut().kept(id, &link.image);
    (!matches!(look, Look::Failed(_))).then(|| picture(("card-picture", i), link, look, tools, cx))
}

/// A click opens the link, and what it is can be seen before.
fn opens(d: Stateful<Div>, link: &Link, tools: &Tools) -> Stateful<Div> {
    let (act, url) = (tools.act.clone(), link.url.clone());
    let tip = SharedString::from(link.url.clone());
    d.cursor_pointer().tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |_, window, cx| act(Act::Open(Target::Link(url.clone())), window, cx))
}

/// The size in the chat, known before the picture is there when the server has said how large it is.
fn fit(width: u32, height: u32) -> Option<(f32, f32)> {
    (width > 0 && height > 0).then(|| {
        let (w, h) = (width as f32, height as f32);
        let by = (LARGEST.0 / w).min(LARGEST.1 / h).min(1.);
        ((w * by).max(24.), (h * by).max(24.))
    })
}

fn picture(id: (&'static str, usize), link: &Link, look: Look, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let known = fit(link.width, link.height);
    let resource = match look { Look::Here(r) => Some(r), _ => None };
    let (w, h) = known.unwrap_or_else(|| {
        let loaded = resource.as_ref().and_then(|r| tools.pictures.read(cx).size(r));
        loaded.map_or(UNKNOWN, |(w, h)| (w * (UNKNOWN.1 / h).min(1.), UNKNOWN.1))
    });
    // A box of unknown size keeps its height whatever arrives.
    let tall = if known.is_some() { h } else { UNKNOWN.1 };
    let shown = match resource {
        Some(r) => moving(r, tools.pictures.clone(), tools.animate, false).absolute().top_0().left_0().size_full().into_any_element(),
        None => div().absolute().top_0().left_0().size_full().rounded_md().bg(t.muted.opacity(0.6)).into_any_element(),
    };
    // In a narrower chat it shrinks and keeps its shape, which only works inside a row.
    h_flex().w_full().items_start().when(known.is_none(), |d| d.h(px(tall)))
        .child(opens(div().id(id), link, tools).relative().flex_basis(px(w)).flex_shrink_1().min_w_0().aspect_ratio(w / h).child(shown).test_support())
        .into_any_element()
}

/// When the first picture was drawn, so that every moving one knows where it is.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Which frame shows after this long, and how long it still does.
fn frame_at(delays: &[Duration], after: Duration) -> (usize, Duration) {
    let all: Duration = delays.iter().sum();
    let mut left = Duration::from_nanos((after.as_nanos() % all.as_nanos().max(1)) as u64);
    for (i, delay) in delays.iter().enumerate() {
        match left.checked_sub(*delay) {
            Some(rest) => left = rest,
            None => return (i, *delay - left),
        }
    }
    (0, Duration::ZERO)
}

/// A stored picture, moving while the window is in front. The toolkit's own moving pictures draw the window again
/// at the screen's rate. This one only when its next frame is due, and only while it is in view.
/// With `cover` the box is filled, and what is too much cut off.
pub fn moving(resource: Resource, pictures: Entity<Kept>, animate: bool, cover: bool) -> Canvas<()> {
    canvas(|_, _, _| (), move |bounds, _, window, cx| {
        let Some(Ok(image)) = pictures.update(cx, |kept, cx| kept.load(&resource, window, cx)) else { return };
        let delays: Vec<Duration> = (0..image.frame_count()).map(|i| Duration::from(image.delay(i)).max(Duration::from_millis(20))).collect();
        let (frame, left) = if animate && delays.len() > 1 { frame_at(&delays, START.elapsed()) } else { (0, Duration::ZERO) };
        let size = image.size(frame);
        let (w, h) = (size.width.0 as f32, size.height.0 as f32);
        let (across, down) = (bounds.size.width.as_f32() / w, bounds.size.height.as_f32() / h);
        let by = if cover { across.max(down) } else { across.min(down) };
        let drawn = gpui_kit::size(px(w * by), px(h * by));
        // Otherwise against the left edge, like the rest of the message.
        let at = if cover { bounds.origin + point((bounds.size.width - drawn.width) * 0.5, (bounds.size.height - drawn.height) * 0.5) } else { bounds.origin };
        let inside = Bounds::new(at, drawn);
        if let Err(e) = window.paint_image(if cover { bounds } else { inside }, inside, Corners::all(px(6.)), image, frame, false) {
            eprintln!("a picture was not drawn: {e}");
        }
        if left > Duration::ZERO && bounds.intersects(&window.content_mask().bounds) {
            draw_again(left, &pictures, window, cx);
        }
    })
}

/// Draws the window again after this long, unless that is planned sooner already.
fn draw_again(after: Duration, pictures: &Entity<Kept>, window: &mut Window, cx: &mut App) {
    let (now, view) = (Instant::now(), window.current_view());
    let due = now + after;
    let planned = pictures.read(cx).next_frame;
    if planned.is_some_and(|at| at > now && at <= due) {
        return;
    }
    pictures.update(cx, |kept, _| kept.next_frame = Some(due));
    window.spawn(cx, async move |cx| {
        cx.background_executor().timer(after).await;
        cx.update(|_, cx| cx.notify(view)).ok();
    }).detach();
}

fn card(i: usize, link: &Link, image: Option<Look>, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let line = |text: &str| div().min_w_0().child(SharedString::from(text.to_owned()));
    let thumb = image.map(|look| {
        let place = div().flex_none().size(unit(THUMB)).rounded_md().overflow_hidden().bg(t.muted.opacity(0.6));
        match look {
            // Still, also when it is a GIF.
            Look::Here(file) => place.child(moving(file, tools.pictures.clone(), false, true).size_full()),
            _ => place,
        }
    });
    // As high with its picture as without, so that one that can't be had moves little.
    let pictured = !link.image.is_empty();
    opens(h_flex().id(("preview", i)), link, tools).self_start().w_full().max_w(unit(CARD)).px_3().py_2().gap_3().items_start()
        .rounded_md().border_1().border_color(t.border).hover(|d| d.bg(t.muted.opacity(0.4)))
        .when(pictured, |d| d.min_h(unit(THUMB + 18.)))
        .child(v_flex().flex_1().min_w_0().gap_0p5()
            .child(line(&link.site).text_xs().text_color(t.muted_foreground).truncate())
            .child(line(&link.title).font_semibold().text_color(t.link).line_clamp(2).text_ellipsis())
            .when(!link.about.is_empty(), |d| d.child(line(&link.about).text_xs().text_color(t.muted_foreground).line_clamp(2).text_ellipsis())))
        .children(thumb)
        .test_support().into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn a_picture_of_known_size_fits_the_chat() {
        assert_eq!(fit(960, 400), Some((480., 200.)));
        assert_eq!(fit(266, 200), Some((266., 200.)));
        assert_eq!((fit(0, 0), fit(10, 0)), (None, None));
    }

    #[test]
    fn a_moving_picture_goes_round() {
        let ms = Duration::from_millis;
        let delays = [ms(100), ms(50)];
        assert_eq!(frame_at(&delays, ms(0)), (0, ms(100)));
        assert_eq!(frame_at(&delays, ms(120)), (1, ms(30)));
        assert_eq!(frame_at(&delays, ms(150 * 7 + 99)), (0, ms(1)));
    }
}
