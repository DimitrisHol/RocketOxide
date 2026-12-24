//! A picture shown large, over everything else. The wheel makes it bigger towards the mouse, and then it can be dragged.

use super::*;
use std::cell::Cell;

/// Times the size at which it first shows.
const MOST: f32 = 8.;
/// How much one pixel of the wheel enlarges: a notch is about a quarter.
const PER_PIXEL: f32 = 0.004;
/// The mouse can move this far during a click.
const CLICK: f32 = 4.;
const HEADER: f32 = 44.;
const ROUND: f32 = 16.;

type Pair = (f32, f32);

/// The size at which a picture first shows: its own, or smaller so that it fits the room.
fn fitted(picture: Pair, room: Pair) -> Pair {
    let by = (room.0 / picture.0).min(room.1 / picture.1).min(1.);
    (picture.0 * by, picture.1 * by)
}

/// The new zoom and offset after turning the wheel. `at` is the mouse and `off` the middle of the picture, both
/// counted from the middle of the room. What is under the mouse stays there.
fn zoomed(by: f32, off: Pair, at: Pair, wheel: f32) -> (f32, Pair) {
    let next = (by * (wheel * PER_PIXEL).exp()).clamp(1., MOST);
    let grown = next / by;
    (next, (at.0 - (at.0 - off.0) * grown, at.1 - (at.1 - off.1) * grown))
}

/// The offset held so that the picture covers the room where it is larger than it, and is in its middle where not.
fn held(off: Pair, shown: Pair, room: Pair) -> Pair {
    let one = |off: f32, shown: f32, room: f32| {
        let free = ((shown - room) / 2.).max(0.);
        off.clamp(-free, free)
    };
    (one(off.0, shown.0, room.0), one(off.1, shown.1, room.1))
}

/// Where the picture can be, in the window: its corner and size.
fn room(window: &Window) -> (Pair, Pair) {
    let (scale, size) = (zoom::scale(window), window.viewport_size());
    let above = titlebar::HIGH + HEADER * scale;
    let corner = (ROUND * scale, above + ROUND * scale);
    (corner, ((size.width.as_f32() - 2. * corner.0).max(1.), (size.height.as_f32() - above - 2. * ROUND * scale).max(1.)))
}

pub(super) struct Viewer {
    window: WeakEntity<ChatWindow>,
    by: f32,
    off: Pair,
    /// The size at which the picture on screen first showed, and the room it is in, as last drawn.
    drawn: Rc<Cell<(Pair, Pair)>>,
    /// Where the button was pressed, and the offset then.
    press: Option<(Point<Pixels>, Pair)>,
    dragged: bool,
}

impl Viewer {
    pub(super) fn new(window: WeakEntity<ChatWindow>) -> Self {
        Self { window, by: 1., off: (0., 0.), drawn: Rc::default(), press: None, dragged: false }
    }

    /// The next picture starts at its normal size.
    pub(super) fn reset(&mut self) {
        (self.by, self.off, self.press, self.dragged) = (1., (0., 0.), None, false);
        self.drawn.take();
    }

    fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (corner, space) = room(window);
        let at = (e.position.x.as_f32() - corner.0 - space.0 / 2., e.position.y.as_f32() - corner.1 - space.1 / 2.);
        let turned = e.delta.pixel_delta(window.line_height()).y.as_f32();
        let (by, off) = zoomed(self.by, self.off, at, turned);
        let base = self.drawn.get().0;
        (self.by, self.off) = (by, held(off, (base.0 * by, base.1 * by), space));
        cx.notify();
    }

    fn drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((from, off)) = self.press.filter(|_| e.pressed_button == Some(MouseButton::Left)) else { return };
        let moved = e.position - from;
        let (x, y) = (moved.x.as_f32(), moved.y.as_f32());
        self.dragged |= x.hypot(y) > CLICK;
        if self.dragged {
            let (base, space) = self.drawn.get();
            self.off = held((off.0 + x, off.1 + y), (base.0 * self.by, base.1 * self.by), space);
            cx.notify();
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        // Letting go after dragging is no click.
        if !std::mem::take(&mut self.dragged) {
            self.window.update(cx, |this, cx| { this.viewing = None; cx.notify(); }).ok();
        }
    }
}

/// What the window knows about the picture that is open.
struct Shown {
    file: File,
    picture: Option<Resource>,
    note: Option<SharedString>,
    pictures: Entity<files::Kept>,
    animate: bool,
}

impl ChatWindow {
    fn shown_large(&self) -> Option<Shown> {
        let file = self.viewing.clone()?;
        let mut files = self.files.borrow_mut();
        let (large, note) = match files.look(&file.path) {
            Look::Here(p) => (Some(p), None),
            Look::Coming => (None, Some("Loading…".into())),
            Look::Failed(why) => (None, Some(why.into())),
        };
        // The small one stands in for it until then.
        let picture = large.or_else(|| match file.picture.as_ref().map(|p| files.look(&p.path)) { Some(Look::Here(p)) => Some(p), _ => None });
        Some(Shown { file, picture, note, pictures: self.pictures.clone(), animate: self.active })
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(Some(shown)) = self.window.update(cx, |this, _| this.shown_large()).ok() else { return div() };
        let (_, space) = room(window);
        let natural = shown.picture.as_ref().and_then(|r| {
            shown.pictures.update(cx, |kept, cx| kept.load(r, window, cx));
            shown.pictures.read(cx).size(r)
        });
        let picture = natural.zip(shown.picture).map(|(natural, resource)| {
            let base = fitted(natural, space);
            self.drawn.set((base, space));
            let size = (base.0 * self.by, base.1 * self.by);
            // The window may have changed size meanwhile.
            self.off = held(self.off, size, space);
            let (left, top) = ((space.0 - size.0) / 2. + self.off.0, (space.1 - size.1) / 2. + self.off.1);
            previews::moving(resource, shown.pictures, shown.animate, false).absolute().left(px(left)).top(px(top)).w(px(size.0)).h(px(size.1))
        });
        let light = hsla(0., 0., 1., 0.85);
        let percent = (self.by > 1.001).then(|| format!("{}%", (self.by * 100.).round()));
        let larger = self.drawn.get().0.0 * self.by > space.0 + 0.5 || self.drawn.get().0.1 * self.by > space.1 + 0.5;
        let (file, outer) = (shown.file.clone(), self.window.clone());
        let save = Button::new("save-picture").small().label("Save to Downloads").on_click(move |_, window, cx| {
            cx.stop_propagation();
            outer.update(cx, |this, cx| this.act(Act::Download(file.clone()), window, cx)).ok();
        });
        let header = h_flex().flex_none().h(unit(HEADER)).px_5().gap_3()
            .child(div().min_w_0().font_semibold().truncate().child(shown.file.name.clone()))
            .children(percent.map(|p| div().id("picture-zoom").flex_none().text_xs().aria_label(p.clone()).child(p).test_support()))
            .children(shown.note.map(|n| div().text_xs().child(n))).child(div().flex_1())
            .child(save).child(div().flex_none().text_xs().child("Esc closes"));
        let area = div().flex_1().min_h_0().w_full().p(unit(ROUND))
            .child(div().id("picture-room").relative().size_full().overflow_hidden().children(picture));
        div().absolute().inset_0().child(v_flex().id("picture-large").size_full().occlude().bg(hsla(0., 0., 0., 0.88)).text_color(light)
            .when(larger, |d| d.cursor(if self.press.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }))
            .on_scroll(cx.listener(|this, e, window, cx| this.wheel(e, window, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                (this.press, this.dragged) = (Some((e.position, this.off)), false);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, e, _, cx| this.drag(e, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| { this.press = None; cx.notify(); }))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(header).child(area).test_support())
    }
}

#[cfg(test)]
mod tests {
    use super::{MOST, fitted, held, zoomed};
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn a_picture_first_fits_the_room_and_is_never_made_larger() {
        assert_eq!(fitted((2000., 500.), (1000., 600.)), (1000., 250.));
        assert_eq!(fitted((500., 1200.), (1000., 600.)), (250., 600.));
        assert_eq!(fitted((40., 30.), (1000., 600.)), (40., 30.));
    }

    #[test]
    fn the_wheel_keeps_what_is_under_the_mouse_there() {
        let (by, off) = zoomed(1., (0., 0.), (100., -50.), 200.);
        assert!(by > 2. && by < 2.5);
        // The point of the picture under the mouse, at the normal size.
        let under = |by: f32, off: (f32, f32)| ((100. - off.0) / by, (-50. - off.1) / by);
        let (a, b) = (under(1., (0., 0.)), under(by, off));
        assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
    }

    #[test]
    fn the_zoom_stops_at_both_ends() {
        assert_eq!(zoomed(1., (0., 0.), (100., 100.), -500.), (1., (0., 0.)));
        assert_eq!(zoomed(1., (0., 0.), (0., 0.), 100_000.).0, MOST);
    }

    #[test]
    fn a_picture_cannot_be_dragged_out_of_sight() {
        assert_eq!(held((900., -900.), (1600., 1000.), (1000., 600.)), (300., -200.));
        assert_eq!(held((100., 50.), (1600., 300.), (1000., 600.)), (100., 0.), "smaller in one direction");
        assert_eq!(held((10., 10.), (400., 300.), (1000., 600.)), (0., 0.));
    }
}
