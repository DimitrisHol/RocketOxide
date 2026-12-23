//! The panel beside a chat that shows one thread, with a message box of its own.

use super::*;

pub struct Thread {
    /// The message it started from.
    pub id: String,
    pub(super) rid: String,
    pub(super) rows: Rc<Vec<Row>>,
    pub(super) scroller: Entity<MessageScrollerState>,
    pub(super) composer: Entity<TextareaState>,
    _typed: Subscription,
}

const WIDTH: f32 = 400.;

impl ChatWindow {
    pub(super) fn open_thread(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rid) = self.here().open.clone() else { return };
        if self.here().thread.as_ref().is_some_and(|t| t.id == id) {
            return self.focus_thread(window, cx);
        }
        self.leave_box();
        self.save_drafts();
        let text = self.drafts.get(&id).cloned().unwrap_or_default();
        let composer = cx.new(|cx| {
            let mut c = TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder("Reply in this thread");
            writing::put(&mut c, text, window, cx);
            c
        });
        let typed = cx.subscribe_in(&composer, window, |this, c, e: &InputEvent, window, cx| {
            let Some(i) = this.panes.iter().position(|p| p.thread.as_ref().is_some_and(|t| &t.composer == c)) else { return };
            match e {
                InputEvent::Change => {
                    let p = &this.panes[i];
                    if let Some(id) = p.thread.as_ref().filter(|_| !p.is_editing(Place::Thread)).map(|t| t.id.clone()) {
                        let text = c.read(cx).value().to_string();
                        this.keep_text(id, text);
                    }
                    this.look_for_name(i, Place::Thread, cx);
                }
                InputEvent::PressEnter { shift: false, .. } => {
                    this.at = i;
                    this.send_reply(window, cx);
                }
                _ => {}
            }
        });
        let rows = Rc::new(self.thread_lines(&id, &rid));
        let count = rows.len();
        let scroller = cx.new(|cx| MessageScrollerState::new(count, cx).with_alignment(ListAlignment::Bottom));
        (self.here_mut().members, self.here_mut().kept) = (None, None); // the same place
        self.here_mut().thread = Some(Thread { id, rid, rows, scroller, composer, _typed: typed });
        self.tell_open();
        self.focus_thread(window, cx);
        cx.notify();
    }

    pub(super) fn focus_thread(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.here().thread {
            Some(t) if !self.read_only => t.composer.update(cx, |c, cx| c.focus(window, cx)),
            _ => self.focus.focus(window, cx),
        }
    }

    pub(super) fn close_thread(&mut self) -> bool {
        let open = self.here_mut().thread.take().is_some();
        if open {
            self.leave_box();
            self.save_drafts();
            self.tell_open();
        }
        open
    }

    /// The thread's message box goes away, with whatever was going on in it.
    fn leave_box(&mut self) {
        let p = self.here_mut();
        p.editing.take_if(|(_, place)| *place == Place::Thread);
        p.names = None;
    }

    fn thread_lines(&self, id: &str, rid: &str) -> Vec<Row> {
        let mut all: Vec<Message> = self.store.message(id).ok().flatten().into_iter().collect();
        all.extend(self.store.thread(id).unwrap_or_default());
        let outbox: Vec<_> = self.store.outbox(rid).unwrap_or_default().into_iter().filter(|o| o.thread.as_deref() == Some(id)).collect();
        rows::build(&all, None, self.session.as_deref().unwrap_or(""), &outbox, &[], Place::Thread, &|c| self.author(c))
    }

    pub(super) fn reload_thread(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(new) = self.panes[i].thread.as_ref().map(|t| self.thread_lines(&t.id, &t.rid)) else { return };
        let Some(t) = &mut self.panes[i].thread else { return };
        if let Some((old, count)) = rows::difference(&t.rows, &new) {
            t.rows = Rc::new(new);
            t.scroller.update(cx, |s, cx| { s.splice(old, count, cx); });
            cx.notify();
        }
    }

    pub(super) fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.here().is_editing(Place::Thread) {
            return self.save_edit(window, cx);
        }
        let Some(t) = self.here().thread.as_ref().filter(|_| !self.read_only) else { return };
        let (rid, id, composer, scroller) = (t.rid.clone(), t.id.clone(), t.composer.clone(), t.scroller.clone());
        let body = composer.read(cx).value().to_string();
        let body = arts::drawn(&body).unwrap_or(body);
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

    pub(super) fn draw_thread(&self, i: usize, t: &Thread, window: &Window, cx: &mut Context<Self>) -> Div {
        let (tools, beside) = (self.tools(i, Place::Thread, cx), self.beside(window));
        let list = self.list_button(i, cx).filter(|_| !beside);
        let theme = cx.theme();
        let over = theme.link.opacity(0.08);
        // Without its chat beside it, the panel has to say where it is.
        let alone = self.is_split() && !beside;
        let title = self.rooms.iter().find(|r| alone && r.rid == t.rid).map_or("Thread".into(), |r| SharedString::from(format!("Thread in {}", r.display)));
        let head = h_flex().id("thread-head").relative().flex_none().h(unit(44.)).px_5().gap_2().border_b_1().border_color(theme.border);
        v_flex().h_full().min_w_0().capture_any_mouse_up(self.after_click(Place::Thread, cx)).drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(over))
            .on_drop(cx.listener(move |this, files: &ExternalPaths, window, cx| {
                this.go_to_pane(i, window, cx);
                this.drop_files(Place::Thread, files, window, cx);
            }))
            .map(|d| if beside { d.flex_none().w(unit(WIDTH)).border_l_1().border_color(theme.border) } else { d.flex_1() })
            .child(match self.rooms.iter().find(|r| alone && r.rid == t.rid) { Some(r) => self.draggable(head, r), None => head }
                .when(alone && i == self.at, |d| d.child(panes::active_line(theme.link))).children(list)
                .child(div().min_w_0().font_semibold().truncate().when(alone && i != self.at, |d| d.text_color(theme.muted_foreground)).child(title)).child(div().flex_1())
                .child(Button::new("close-thread").ghost().small().icon(IconName::Close).tooltip("Close the thread (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| { this.close_thread(); this.focus_chat(window, cx); cx.notify(); }))))
            .child(div().flex_1().min_h_0().child(
                MessageScroller::new("thread", t.scroller.clone(), self.panes[i].drawer(Place::Thread, t.rows.clone(), tools)).with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))))
            .when(!self.read_only, |d| d.child(self.draw_compose(i, Place::Thread, Textarea::new(&t.composer).accessibility_id("compose-reply").aria_label("Reply"), cx)))
    }
}
