//! The small window for choosing an emoji to react with.

use super::*;
use rocketoxide_core::emoji::{self, Emoji};

pub struct Picker {
    /// The message to react to.
    id: String,
    at: Point<Pixels>,
    input: Entity<InputState>,
    found: Rc<Vec<&'static Emoji>>,
    _typed: Subscription,
}

const USUAL: [&str; 8] = ["thumbsup", "heart", "joy", "tada", "eyes", "white_check_mark", "pray", "smile"];
const PER_ROW: usize = 8;

impl ChatWindow {
    pub(super) fn pick(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find an emoji"));
        input.update(cx, |i, cx| i.focus(window, cx));
        let typed = cx.subscribe_in(&input, window, |this, i, e: &InputEvent, window, cx| match e {
            InputEvent::Change => if let Some(p) = &mut this.picker {
                p.found = Rc::new(found(&i.read(cx).value()));
                cx.notify();
            },
            InputEvent::PressEnter { .. } => if let Some(first) = this.picker.as_ref().and_then(|p| p.found.first().map(|e| e.name)) {
                this.picked(first, window, cx);
            },
            _ => {}
        });
        self.picker = Some(Picker { id, at: window.mouse_position(), input, found: Rc::new(found("")), _typed: typed });
        cx.notify();
    }

    fn picked(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.picker.take() {
            self.engine.send(Command::React { id: p.id, emoji: format!(":{name}:"), on: true });
            self.focus_chat(window, cx);
            cx.notify();
        }
    }

    pub(super) fn draw_picker(&self, p: &Picker, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let t = cx.theme();
        let (found, muted) = (p.found.clone(), t.muted);
        let rows = found.len().div_ceil(PER_ROW);
        let grid = uniform_list("emoji", rows, move |range, _, _| range.map(|row| h_flex().children(found.iter().skip(row * PER_ROW).take(PER_ROW).copied().map(|e| {
            let this = this.clone();
            div().id(e.name).size(px(36.)).flex().items_center().justify_center().rounded_md().text_xl().cursor_pointer().hover(move |d| d.bg(muted))
                .child(e.shown).test_support()
                .tooltip(move |window, cx| Tooltip::new(format!(":{}:", e.name)).build(window, cx))
                .on_click(move |_, window, cx| { this.update(cx, |this, cx| this.picked(e.name, window, cx)).ok(); })
        }))).collect::<Vec<_>>());
        deferred(anchored().position(p.at).anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(
            v_flex().occlude().w(px(PER_ROW as f32 * 36. + 18.)).p_2().gap_2().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                .child(Input::new(&p.input).small().accessibility_id("emoji-search").aria_label("Find an emoji"))
                .child(if rows == 0 { div().h(px(216.)).text_sm().text_color(t.muted_foreground).child("Nothing found.").into_any_element() } else { grid.h(px(216.)).into_any_element() })
                .on_mouse_down_out(cx.listener(|this, _, _, cx| { this.picker = None; cx.notify(); })),
        )).with_priority(1)
    }
}

/// Without anything typed, all of them, with the usual ones first.
fn found(typed: &str) -> Vec<&'static Emoji> {
    if !typed.trim().is_empty() {
        return emoji::search(typed).into_iter().filter(|e| !e.new).collect();
    }
    USUAL.iter().filter_map(|u| emoji::all().iter().find(|e| e.name == *u)).chain(emoji::all()).filter(|e| !e.new).collect()
}
