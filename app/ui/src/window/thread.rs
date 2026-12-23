//! The panel beside a chat that shows one thread, with a message box of its own.

use super::*;

pub struct Thread {
    /// The message it started from.
    pub id: String,
    pub(super) rid: String,
    pub(super) rows: Rc<Vec<Row>>,
    scroller: Entity<MessageScrollerState>,
    pub(super) composer: Entity<TextareaState>,
    _typed: Subscription,
}

/// In a narrower window the thread takes the place of the chat.
const BESIDE: f32 = 1000.;
const WIDTH: f32 = 400.;

impl ChatWindow {
    pub(super) fn open_thread(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rid) = self.open.clone() else { return };
        if self.thread.as_ref().is_some_and(|t| t.id == id) {
            return self.focus_thread(window, cx);
        }
        self.leave_box();
        self.save_drafts();
        let text = self.drafts.get(&id).cloned().unwrap_or_default();
        let composer = cx.new(|cx| {
            let mut c = TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder("Reply in this thread");
            c.set_value(text, window, cx);
            c
        });
        let typed = cx.subscribe_in(&composer, window, |this, c, e: &InputEvent, window, cx| match e {
            InputEvent::Change => {
                if let Some(id) = this.thread.as_ref().filter(|_| !this.is_editing(Place::Thread)).map(|t| t.id.clone()) {
                    let text = c.read(cx).value().to_string();
                    this.keep_text(id, text);
                }
                this.look_for_name(Place::Thread, cx);
            }
            InputEvent::PressEnter { shift: false, .. } => this.send_reply(window, cx),
            _ => {}
        });
        let rows = Rc::new(self.thread_lines(&id, &rid));
        let count = rows.len();
        let scroller = cx.new(|cx| MessageScrollerState::new(count, cx).with_alignment(ListAlignment::Bottom));
        self.engine.send(Command::Thread(Some(id.clone())));
        self.thread = Some(Thread { id, rid, rows, scroller, composer, _typed: typed });
        self.focus_thread(window, cx);
        cx.notify();
    }

    fn focus_thread(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.thread {
            Some(t) if !self.read_only => t.composer.update(cx, |c, cx| c.focus(window, cx)),
            _ => self.focus.focus(window, cx),
        }
    }

    pub(super) fn close_thread(&mut self) -> bool {
        let open = self.thread.take().is_some();
        if open {
            self.leave_box();
            self.save_drafts();
            self.engine.send(Command::Thread(None));
        }
        open
    }

    /// The thread's message box goes away, with whatever was going on in it.
    fn leave_box(&mut self) {
        self.editing.take_if(|(_, place)| *place == Place::Thread);
        self.names = None;
    }

    fn thread_lines(&self, id: &str, rid: &str) -> Vec<Row> {
        let mut all: Vec<Message> = self.store.message(id).ok().flatten().into_iter().collect();
        all.extend(self.store.thread(id).unwrap_or_default());
        let outbox: Vec<_> = self.store.outbox(rid).unwrap_or_default().into_iter().filter(|o| o.thread.as_deref() == Some(id)).collect();
        rows::build(&all, None, self.session.as_deref().unwrap_or(""), &outbox, Place::Thread)
    }

    pub(super) fn reload_thread(&mut self, rid: &str, cx: &mut Context<Self>) {
        let Some(new) = self.thread.as_ref().filter(|t| t.rid == rid).map(|t| self.thread_lines(&t.id, rid)) else { return };
        let Some(t) = &mut self.thread else { return };
        if let Some((old, count)) = rows::difference(&t.rows, &new) {
            t.rows = Rc::new(new);
            t.scroller.update(cx, |s, cx| { s.splice(old, count, cx); });
            cx.notify();
        }
    }

    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing(Place::Thread) {
            return self.save_edit(window, cx);
        }
        let Some(t) = self.thread.as_ref().filter(|_| !self.read_only) else { return };
        let (rid, id, composer, scroller) = (t.rid.clone(), t.id.clone(), t.composer.clone(), t.scroller.clone());
        let body = composer.read(cx).value().to_string();
        let files = self.has_files(&id);
        if body.trim().is_empty() && !files || self.refuse_command(&body, cx) {
            return;
        }
        if files {
            self.send_files(&rid, Some(&id), body);
        } else {
            self.engine.send(Command::Send { rid, body, thread: Some(id.clone()), quote: None });
        }
        composer.update(cx, |c, cx| c.set_value("", window, cx));
        self.keep_text(id, String::new());
        scroller.update(cx, |s, cx| s.scroll_to_end(cx));
    }

    /// Whether the thread is shown beside the chat and not instead of it.
    pub(super) fn beside(window: &Window) -> bool {
        window.viewport_size().width >= px(BESIDE)
    }

    pub(super) fn draw_thread(&self, t: &Thread, window: &Window, cx: &mut Context<Self>) -> Div {
        let (rows, marked, tools) = (t.rows.clone(), self.marked.clone(), self.tools(Place::Thread, cx));
        let theme = cx.theme();
        let over = theme.link.opacity(0.08);
        v_flex().h_full().min_w_0().drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(over))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| this.drop_files(Place::Thread, files, window, cx)))
           .map(|d| if Self::beside(window) { d.flex_none().w(px(WIDTH)).border_l_1().border_color(theme.border) } else { d.flex_1() })
            .child(h_flex().flex_none().h(px(44.)).px_5().gap_2().border_b_1().border_color(theme.border)
                .child(div().font_semibold().child("Thread")).child(div().flex_1())
                .child(Button::new("close-thread").ghost().small().icon(IconName::Close).tooltip("Close the thread (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| { this.close_thread(); this.focus_chat(window, cx); cx.notify(); }))))
            .child(div().flex_1().min_h_0().child(
                MessageScroller::new("thread", t.scroller.clone(), move |i, _, cx| match rows.get(i) {
                    Some(row) => rows::draw(row, matches!((row, &marked), (Row::Message { id, .. }, Some(m)) if id == m), &tools, cx),
                    None => div().into_any_element(),
                }).with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))))
            .when(!self.read_only, |d| d.child(self.draw_compose(Place::Thread, Textarea::new(&t.composer).accessibility_id("compose-reply").aria_label("Reply"), cx)))
    }
}
