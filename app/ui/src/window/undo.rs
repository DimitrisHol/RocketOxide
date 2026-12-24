//! Taking back that a chat was hidden: a button beside the message, filling up until it goes.

use super::*;

/// How long there is to take it back.
const TIME: Duration = Duration::from_secs(10);
/// Between two steps of the filling: 25 a second look smooth, and cost far less than the screen's rate.
const STEP: Duration = Duration::from_millis(40);

pub(super) struct Undo {
    rid: String,
    /// The side it was open on, and whether there were two then. `None` if it wasn't open.
    was: Option<(usize, bool)>,
    /// When the chat last had a message. A newer one means that it came back by itself. That it is listed again doesn't:
    /// while it is being hidden, an older word from the server can put it there for a moment.
    last_ts: i64,
    pub(super) text: SharedString,
    pub(super) button: Entity<Countdown>,
}

/// A view of its own, so that each step of the filling leaves the chat list and the messages as they were drawn.
pub(super) struct Countdown {
    window: WeakEntity<ChatWindow>,
    since: Instant,
    _steps: Task<()>,
}

impl Countdown {
    fn new(window: WeakEntity<ChatWindow>, cx: &mut Context<Self>) -> Self {
        let since = Instant::now();
        let steps = cx.spawn(async move |this, cx| {
            while since.elapsed() < TIME {
                cx.background_executor().timer(STEP.min(TIME.saturating_sub(since.elapsed()))).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
            this.update(cx, |this, cx| this.window.update(cx, |window, cx| {
                window.undo = None;
                cx.notify();
            }).ok()).ok();
        });
        Self { window, since, _steps: steps }
    }
}

impl Render for Countdown {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let filled = (self.since.elapsed().as_secs_f32() / TIME.as_secs_f32()).min(1.);
        let window = self.window.clone();
        // The filling is see-through, so that the word reads the same on both sides of its edge.
        div().id("undo-hide").role(Role::Button).aria_label("Undo").relative().flex_none().overflow_hidden()
            .h(unit(22.)).min_w(unit(64.)).px_3().flex().items_center().justify_center().rounded_sm().border_1()
            .border_color(t.primary.opacity(0.7)).bg(t.background).text_xs().font_semibold().text_color(t.foreground).cursor_pointer()
            .hover(|d| d.border_color(t.primary))
            .child(div().absolute().top_0().left_0().h_full().w(relative(filled)).bg(t.primary.opacity(0.3)))
            .child(div().relative().child("Undo"))
            .on_click(move |_, window_, cx| { window.update(cx, |this, cx| this.undo_hide(window_, cx)).ok(); })
            .test_support()
    }
}

impl ChatWindow {
    pub(super) fn hide(&mut self, rid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, last_ts)) = self.rooms.iter().find(|r| r.rid == rid).map(|r| (r.display.clone(), r.last_ts)).filter(|_| !self.read_only) else { return };
        let was = self.pane_with(&rid).map(|i| (i, self.is_split()));
        if let Some((i, _)) = was {
            self.close_chat(i, cx);
            self.focus_chat(window, cx);
        }
        let this = cx.weak_entity();
        let text = format!("{name} is hidden until someone writes there. Ctrl+K finds it.").into();
        self.notice = None;
        self.returning = None;
        self.undo = Some(Undo { rid: rid.clone(), was, last_ts, text, button: cx.new(|cx| Countdown::new(this, cx)) });
        self.engine.send(Command::Hide(rid));
        cx.notify();
    }

    fn undo_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.take() else { return };
        // It is opened once it is back in the list.
        self.returning = Some((undo.rid.clone(), undo.was));
        self.engine.send(Command::Show(undo.rid));
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// The list of chats changed: a hidden one may be back, asked for or not.
    pub(super) fn hidden_changed(&mut self, cx: &mut Context<Self>) {
        if self.undo.as_ref().is_some_and(|u| self.rooms.iter().any(|r| r.rid == u.rid && r.last_ts > u.last_ts)) {
            self.undo = None;
        }
        let Some((rid, was)) = self.returning.take_if(|(rid, _)| self.rooms.iter().any(|r| &r.rid == rid)) else { return };
        let (window, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.reopen(rid, was, window, cx)).ok()).ok();
        });
    }

    /// Where it was open before it was hidden.
    fn reopen(&mut self, rid: String, was: Option<(usize, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((side, split)) = was.filter(|_| self.pane_with(&rid).is_none()) else { return };
        self.here_mut().names = None;
        if self.is_split() {
            self.at = side.min(self.panes.len() - 1);
        } else if split && self.here().open.is_some() {
            self.at = side.min(self.panes.len());
            self.panes.insert(self.at, panes::Pane::new(window, cx));
        }
        self.open_chat(rid, None, window, cx);
        self.show_in_list();
    }

    /// The line that says what happened, with the button that takes it back.
    pub(super) fn said(&self) -> Option<SharedString> {
        self.undo.as_ref().map(|u| u.text.clone()).or_else(|| self.notice.as_ref().map(|(n, _)| n.clone()))
    }

    pub(super) fn undo_button(&self) -> Option<Entity<Countdown>> {
        self.undo.as_ref().map(|u| u.button.clone())
    }
}
