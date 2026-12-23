//! Dragging a chat, from the list or by the top of its side: onto the middle of a side to replace what is there, or
//! onto its left or right part to have it beside that.

use super::*;
use super::panes::{MOST, Pane};

/// The chat on its way.
#[derive(Clone)]
pub(super) struct Dragged(Room);

/// What goes along with the mouse.
struct Label { room: Room, grip: Point<Pixels> }

impl Render for Label {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        // The picture starts where the row did, and the label belongs beside the mouse.
        div().pl(self.grip.x + px(12.)).pt(self.grip.y + px(8.)).child(h_flex().max_w(unit(260.)).px_2().py_1().gap_2().rounded_md().shadow_lg()
            .bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).text_sm()
            .child(avatars::chat(&self.room, Status::default(), cx)).child(div().min_w_0().truncate().child(self.room.display.clone())))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part { Left, Middle, Right }

/// What happens to the chat when it is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Landing {
    /// In place of what this side shows.
    Instead(usize),
    /// On a new side, which will have this number.
    New(usize),
    /// Its own side goes there.
    Move { from: usize, to: usize },
}

/// `from` is the side that shows the chat already. `more` says whether another side is possible.
fn landing(more: bool, from: Option<usize>, onto: usize, part: Part) -> Option<Landing> {
    let after = usize::from(part == Part::Right);
    match (from, part) {
        (Some(from), _) if from == onto => None,
        (Some(from), Part::Left | Part::Right) => {
            let to = onto - usize::from(from < onto) + after;
            (to != from).then_some(Landing::Move { from, to })
        }
        (None, Part::Left | Part::Right) if more => Some(Landing::New(onto + after)),
        _ => Some(Landing::Instead(onto)),
    }
}

/// Where a chat would land now, and on which half of which side to show that. Without a half, on all of it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Target { onto: usize, right: Option<bool>, landing: Landing }

impl ChatWindow {
    pub(super) fn draggable(&self, what: Stateful<Div>, room: &Room) -> Stateful<Div> {
        what.on_drag(Dragged(room.clone()), |d, grip, _, cx| { let room = d.0.clone(); cx.new(|_| Label { room, grip }) })
    }

    /// Makes a side a place to drop chats on.
    pub(super) fn landing_place(&self, i: usize, side: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let shown = self.target.filter(|t| t.onto == i && cx.has_active_drag()).map(|t| self.draw_landing(t, cx));
        side.relative()
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Dragged>, window, cx| this.drag_over(i, e, window, cx)))
            .on_drop(cx.listener(|this, d: &Dragged, window, cx| if let Some(t) = this.target.take() { this.land(d.0.rid.clone(), t.landing, window, cx) }))
            .children(shown)
    }

    /// The side goes dark, and where the chat would land it says what will happen.
    fn draw_landing(&self, target: Target, cx: &App) -> impl IntoElement + use<> {
        let t = cx.theme();
        let there = self.panes[target.onto].open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid));
        let what: SharedString = match (target.landing, target.right == Some(true)) {
            (Landing::New(_), false) => "Open on the left".into(),
            (Landing::New(_), true) => "Open on the right".into(),
            (Landing::Move { .. }, false) => "Move to the left".into(),
            (Landing::Move { .. }, true) => "Move to the right".into(),
            (Landing::Instead(_), _) => there.map_or("Open here".into(), |r| format!("Replace {}", r.display).into()),
        };
        div().absolute().inset_0().bg(hsla(0., 0., 0., 0.5)).child(
            h_flex().id("landing").aria_label(what.clone()).absolute().top_0().bottom_0().justify_center().px_4()
                .map(|d| match target.right { None => d.left_0().right_0(), Some(false) => d.left_0().w_1_2(), Some(true) => d.right_0().w_1_2() })
                .border_2().border_color(t.link).bg(t.link.opacity(0.15))
                .child(div().min_w_0().truncate().px_4().py_2().rounded_lg().shadow_lg().bg(t.popover).text_color(t.popover_foreground).font_semibold().child(what))
                .test_support())
    }

    fn drag_over(&mut self, i: usize, e: &DragMoveEvent<Dragged>, window: &Window, cx: &mut Context<Self>) {
        let (mouse, side) = (e.event.position, e.bounds);
        let new = if side.contains(&mouse) {
            let part = match (mouse.x - side.left()) / side.size.width { x if x < 1. / 3. => Part::Left, x if x > 2. / 3. => Part::Right, _ => Part::Middle };
            let more = self.panes.len() < MOST && self.panes[i].open.is_some() && self.fits(self.panes.len() + 1, window);
            landing(more, self.pane_with(&e.drag(cx).0.rid), i, part).map(|landing| {
                Target { onto: i, right: (!matches!(landing, Landing::Instead(_))).then_some(part == Part::Right), landing }
            })
        } else if self.target.is_some_and(|t| t.onto == i) {
            None
        } else {
            return;
        };
        if self.target != new {
            self.target = new;
            cx.notify();
        }
    }

    fn land(&mut self, rid: String, landing: Landing, window: &mut Window, cx: &mut Context<Self>) {
        self.here_mut().names = None;
        match (landing, self.pane_with(&rid)) {
            (Landing::New(to), _) => {
                self.panes.insert(to, Pane::new(window, cx));
                self.at = to;
            }
            (Landing::Move { from, to }, _) => {
                let side = self.panes.remove(from);
                self.panes.insert(to, side);
                self.at = to;
            }
            // It keeps its own side, with all that is going on there, and the other one goes.
            (Landing::Instead(i), Some(from)) if from != i => {
                self.close_chat(i, cx);
                self.at = self.pane_with(&rid).unwrap_or(0);
            }
            (Landing::Instead(i), _) => self.at = i,
        }
        if self.here().open.as_ref() == Some(&rid) {
            self.focus_chat(window, cx);
            cx.notify();
        } else {
            self.open_chat(rid, None, window, cx);
        }
        self.show_in_list();
    }

    /// Opens a chat on the right side, whichever one is active, and makes that side if there is only one.
    fn open_right(&mut self, rid: String, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.panes.len() - 1;
        let landing = match self.pane_with(&rid) {
            Some(from) if from != last => Landing::Move { from, to: last },
            None if !self.is_split() && self.here().open.is_some() => Landing::New(1),
            _ => Landing::Instead(last),
        };
        self.land(rid, landing, window, cx);
    }

    /// A click on a chat, in the list or on the page that shows while none is open.
    pub(super) fn click_chat(&mut self, rid: String, keys: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        if keys.shift {
            return self.open_right(rid, window, cx);
        }
        if keys.control {
            self.aside(&rid, window, cx);
        }
        self.open_chat(rid, None, window, cx);
    }

    /// Let go over the row it came from: a click with a hand that wasn't still.
    pub(super) fn dropped_on_row(&mut self, d: &Dragged, rid: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.target = None;
        if d.0.rid == rid {
            self.click_chat(rid.to_owned(), window.modifiers(), window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Landing, Part, landing};

    #[test]
    fn the_middle_replaces_and_the_sides_split_or_move() {
        use Part::*;
        let all = |more, from, onto| [Left, Middle, Right].map(|p| landing(more, from, onto, p));
        assert_eq!(all(true, None, 0), [Some(Landing::New(0)), Some(Landing::Instead(0)), Some(Landing::New(1))]);
        assert_eq!(all(false, None, 1), [Some(Landing::Instead(1)); 3], "no room for another side");
        assert_eq!(all(true, Some(0), 0), [None; 3], "it is there already");
        assert_eq!(all(false, Some(0), 1), [None, Some(Landing::Instead(1)), Some(Landing::Move { from: 0, to: 1 })]);
        assert_eq!(all(false, Some(1), 0), [Some(Landing::Move { from: 1, to: 0 }), Some(Landing::Instead(0)), None]);
    }
}
