//! Scrolling with the middle button, as in a browser: a mark where it was pressed, and the further the mouse is from
//! it, the faster. It works by turning the wheel at the mark, so whatever the wheel scrolls, this does too.

use super::*;
use gpui_kit::InputEvent as _;

/// The mouse can be this far above or below the mark without anything moving.
const STILL: f32 = 12.;
/// The wheel is turned this often while it moves: once for each picture of most screens.
const STEP: Duration = Duration::from_millis(16);
const MARK: f32 = 28.;

#[derive(Clone, Copy)]
struct Active {
    origin: Point<Pixels>,
    pointer: Point<Pixels>,
    /// The button is still down.
    held: bool,
    /// The mouse has left the still zone, so letting go of the button ends it.
    moved: bool,
}

#[derive(Default)]
pub(super) struct Autoscroll {
    active: Option<Active>,
    /// Only while something moves.
    turning: Option<Task<()>>,
    /// The button whose press ended it. Its release is nobody else's either.
    swallow: Option<MouseButton>,
    /// The wheel event now being handled is one of these, not the user's.
    sending: bool,
    _subscriptions: Vec<Subscription>,
}

/// Pixels a second, downwards, for a mouse this far below the mark.
fn speed(below: f32) -> f32 {
    let past = (below.abs() - STILL).max(0.);
    (past * 6. + past * past * 0.02).copysign(below)
}

impl Autoscroll {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = cx.weak_entity();
        // Before any binding, so that Esc ends this and nothing else.
        let escape = cx.intercept_keystrokes(move |e, _, cx| {
            if e.keystroke.key == "escape" && me.update(cx, |this, cx| this.stop(cx)).unwrap_or(false) {
                cx.stop_propagation();
            }
        });
        let left = cx.observe_window_activation(window, |this, window, cx| if !window.is_window_active() {
            this.stop(cx);
        });
        Self { _subscriptions: vec![escape, left], ..Default::default() }
    }

    /// False when there was nothing to stop.
    fn stop(&mut self, cx: &mut Context<Self>) -> bool {
        self.turning = None;
        let was = self.active.take().is_some();
        if was {
            cx.notify();
        }
        was
    }

    fn pressed(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.stop(cx) {
            self.swallow = Some(e.button);
        } else if e.button == MouseButton::Middle {
            self.active = Some(Active { origin: e.position, pointer: e.position, held: true, moved: false });
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn released(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.swallow == Some(e.button) {
            self.swallow = None;
        } else if let Some(active) = &mut self.active {
            if e.button == MouseButton::Middle && active.held {
                active.held = false;
                if active.moved {
                    self.stop(cx);
                }
            }
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn moved(&mut self, to: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.active else { return };
        active.pointer = to;
        let moving = speed((to.y - active.origin.y).as_f32()) != 0.;
        active.moved |= moving;
        if !moving {
            self.turning = None;
        } else if self.turning.is_none() {
            self.turning = Some(self.turn(window, cx));
        }
        cx.stop_propagation();
    }

    fn turn(&self, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(STEP).await;
                let passed = std::mem::replace(&mut last, Instant::now()).elapsed().as_secs_f32();
                let Ok(Some(active)) = this.update(cx, |this, _| {
                    this.sending = true;
                    this.active
                }) else { return };
                let by = -speed((active.pointer.y - active.origin.y).as_f32()) * passed;
                let wheel = ScrollEvent { position: active.origin, delta: ScrollDelta::Pixels(point(px(0.), px(by))), ..Default::default() };
                // Not from inside an update of this: whatever scrolls may ask for anything.
                let sent = cx.update(|window, cx| window.dispatch_event(wheel.to_platform_input(), cx));
                if sent.and_then(|_| this.update(cx, |this, _| this.sending = false)).is_err() {
                    return;
                }
            }
        })
    }
}

impl Render for Autoscroll {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (me, active) = (cx.weak_entity(), self.active);
        // Painted before everything else in the window, so these hear of the mouse first.
        let listen = canvas(|_, _, _| (), move |_, _, window, _| {
            if active.is_some() {
                window.set_window_cursor_style(CursorStyle::ResizeUpDown);
            }
            let this = me.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                this.update(cx, |this, cx| this.pressed(e, cx)).ok();
            });
            let this = me.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                this.update(cx, |this, cx| this.released(e, cx)).ok();
            });
            let this = me.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| if phase == DispatchPhase::Capture {
                this.update(cx, |this, cx| this.moved(e.position, window, cx)).ok();
            });
            let this = me.clone();
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                // The user's own wheel ends it, and scrolls nothing.
                if this.update(cx, |this, cx| !this.sending && this.stop(cx)).unwrap_or(false) {
                    cx.stop_propagation();
                }
            });
        }).size_0();
        let t = cx.theme();
        let arrow = |sign: IconName| Icon::new(sign).size(px(11.)).text_color(t.muted_foreground);
        let mark = active.map(|a| deferred(anchored().position(a.origin - point(px(MARK / 2.), px(MARK / 2.))).child(
            v_flex().id("autoscroll").aria_label("Scrolling").size(px(MARK)).items_center().justify_center().rounded_full()
                .border_1().border_color(t.muted_foreground).bg(t.popover.opacity(0.9)).shadow_md()
                .child(arrow(IconName::ChevronUp)).child(div().my(px(1.)).size(px(4.)).rounded_full().bg(t.foreground)).child(arrow(IconName::ChevronDown))
                .test_support())).with_priority(3));
        div().absolute().size_0().child(listen).children(mark)
    }
}

#[cfg(test)]
mod tests {
    use super::{STILL, speed};
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn further_from_the_mark_is_faster() {
        assert_eq!([speed(0.), speed(STILL), speed(-STILL)], [0., 0., 0.]);
        assert!(speed(STILL + 1.) > 0. && speed(100.) > 2. * speed(50.));
        assert_eq!(speed(-100.), -speed(100.));
    }
}
