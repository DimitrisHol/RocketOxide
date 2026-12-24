//! The chats on screen: one, or two side by side. Each has its own messages, message box, thread and search.

use super::*;
use rocketoxide_core::store::Outgoing;
use gpui_kit::base::TextSelection;
use rocketoxide_core::engine::Shown;
use std::cell::Cell;

actions!(panes, [Split, ClosePane, LeftPane, RightPane]);

pub(super) fn keys() -> [KeyBinding; 4] {
    [KeyBinding::new("ctrl-\\", Split, None), KeyBinding::new("ctrl-w", ClosePane, None), KeyBinding::new("alt-left", LeftPane, None), KeyBinding::new("alt-right", RightPane, None)]
}

pub(super) const MOST: usize = 2;
/// In less room than this only the active side is shown.
const NARROWEST: f32 = 300.;
/// In less room than this a thread takes the place of its chat.
const WITH_THREAD: f32 = 700.;

pub(super) struct Pane {
    pub(super) open: Option<String>,
    pub(super) messages: Vec<Message>,
    pub(super) rows: Rc<Vec<Row>>,
    pub(super) marked: Option<SharedString>,
    pub(super) scroller: Entity<MessageScrollerState>,
    /// False when showing the surroundings of an old search result that don't reach the present.
    pub(super) at_latest: bool,
    around: bool,
    pub(super) asked_older: bool,
    pub(super) no_older: bool,
    pub(super) loading: Option<Instant>,
    pub(super) error: Option<SharedString>,

    pub(super) thread: Option<thread::Thread>,
    /// The list of members is open, scrolled to here. Never together with a thread.
    pub(super) members: Option<VirtualListScrollHandle>,
    /// The list of pinned or starred messages is open. Never together with a thread or the members.
    pub(super) kept: Option<ScrollHandle>,
    pub(super) within: Option<within::Within>,
    pub(super) composer: Entity<TextareaState>,
    /// The message the next one will quote.
    pub(super) quoting: Option<Message>,
    /// The message being changed, and in which message box.
    pub(super) editing: Option<(Message, Place)>,
    pub(super) names: Option<writing::Names>,
    pub(super) gifs: Option<gifs::Gifs>,
    /// The message being changed has to come into view, with so many lines above it if it wasn't.
    pub(super) reveal: Option<(Place, usize)>,
    /// Set while drawing, when all of that message is in view.
    seen: Rc<Cell<bool>>,

    /// Marks the chat as read when it finishes. Dropping it cancels that.
    reading: Option<(String, Task<()>)>,
    /// Marked as unread by the user, so it stays that way until they open it again.
    pub(super) held: Option<String>,
    _typed: Subscription,
}

impl Pane {
    pub(super) fn new(window: &mut Window, cx: &mut Context<ChatWindow>) -> Self {
        let composer = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true));
        let typed = cx.subscribe_in(&composer, window, |this, c, e: &InputEvent, window, cx| {
            let Some(i) = this.panes.iter().position(|p| &p.composer == c) else { return };
            match e {
                InputEvent::Change => {
                    this.keep_draft(i, cx);
                    this.look_for_name(i, Place::Chat, cx);
                }
                InputEvent::PressEnter { shift: false, .. } => {
                    this.at = i;
                    this.send(window, cx);
                }
                _ => {}
            }
        });
        Self {
            open: None, messages: vec![], rows: Rc::default(), marked: None, scroller: ChatWindow::new_scroller(0, cx),
            at_latest: true, around: false, asked_older: false, no_older: false, loading: None, error: None,
            thread: None, members: None, kept: None, within: None, composer, quoting: None, editing: None, names: None, gifs: None, reveal: None, seen: Rc::default(), reading: None, held: None, _typed: typed,
        }
    }

    pub(super) fn mark_again(&mut self) {
        for rows in std::iter::once(&mut self.rows).chain(self.thread.as_mut().map(|t| &mut t.rows)) {
            Rc::make_mut(rows).iter_mut().for_each(Row::mark_again);
        }
    }

    /// A list is open on the right of the chat.
    pub(super) fn has_panel(&self) -> bool {
        self.members.is_some() || self.kept.is_some()
    }

    pub(super) fn is_editing(&self, place: Place) -> bool {
        self.editing.as_ref().is_some_and(|(_, p)| *p == place)
    }

    /// The message that stands out: the one being changed, or else the one that was searched for.
    fn standing_out(&self, place: Place) -> Option<SharedString> {
        self.editing.as_ref().filter(|(_, p)| *p == place).map(|(m, _)| m.id.clone().into()).or_else(|| self.marked.clone())
    }

    /// What draws the lines of the chat or of its thread.
    pub(super) fn drawer(&self, place: Place, rows: Rc<Vec<Row>>, tools: Tools) -> impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static {
        let (special, seen) = (self.standing_out(place), self.reveal.filter(|(p, _)| *p == place).map(|_| self.seen.clone()));
        move |i, _, cx| {
            let Some(row) = rows.get(i) else { return div().into_any_element() };
            let special = special.is_some() && row.id() == special.as_ref();
            let line = rows::draw(row, special, &tools, cx);
            let Some(seen) = seen.clone().filter(|_| special) else { return line };
            div().relative().child(line).child(canvas(move |line, window, _| {
                let view = window.content_mask().bounds;
                seen.set(line.top() >= view.top() && line.bottom() <= view.bottom());
            }, |_, _, _, _| ()).absolute().inset_0()).into_any_element()
        }
    }

    /// Everything here that can have the keyboard.
    fn boxes(&self, cx: &App) -> Vec<FocusHandle> {
        [Some(self.composer.focus_handle(cx)), self.thread.as_ref().map(|t| t.composer.focus_handle(cx)), self.within.as_ref().map(|w| w.input.focus_handle(cx))].into_iter().flatten().collect()
    }
}

fn star(on: bool, cx: &App) -> Button {
    let t = cx.theme();
    Button::new("favourite").ghost().small().tooltip(if on { "Remove from favourites" } else { "Add to favourites" })
        .icon(Icon::new(if on { IconName::StarFill } else { IconName::Star }).text_color(if on { t.warning } else { t.foreground }))
}

/// Along the top of the side that the keys go to.
pub(super) fn active_line(color: Hsla) -> Div {
    div().absolute().top_0().left_0().right_0().h(px(2.)).bg(color)
}

impl ChatWindow {
    /// The side that the keys and the chat list work on.
    pub(super) fn here(&self) -> &Pane {
        &self.panes[self.at]
    }

    pub(super) fn here_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.at]
    }

    pub(super) fn pane_with(&self, rid: &str) -> Option<usize> {
        self.panes.iter().position(|p| p.open.as_deref() == Some(rid))
    }

    pub(super) fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    pub(super) fn on_screen(&self, i: usize) -> bool {
        i == self.at || !self.narrow
    }

    /// Whether a thread is shown beside its chat and not instead of it.
    pub(super) fn beside(&self, window: &Window) -> bool {
        let shown = if self.narrow { 1 } else { self.panes.len() };
        (f32::from(window.viewport_size().width) - self.list_width(window)) / shown as f32 >= WITH_THREAD * zoom::scale(window)
    }

    /// Tells the engine what is on screen.
    pub(super) fn tell_open(&self) {
        let shown = |p: &Pane| Some(Shown { rid: p.open.clone()?, thread: p.thread.as_ref().map(|t| t.id.clone()) });
        self.engine.send(Command::Open(self.panes.iter().filter_map(shown).collect()));
    }

    // ---- two sides

    pub(super) fn go_to_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i != self.at && i < self.panes.len() {
            self.here_mut().names = None;
            self.at = i;
            self.focus_chat(window, cx);
            cx.notify();
        }
    }

    /// Makes another side the one where the next chat opens.
    fn other_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.here_mut().names = None;
        if self.panes.len() < MOST {
            self.panes.push(Pane::new(window, cx));
            self.at = self.panes.len() - 1;
        } else {
            self.at = (self.at + 1) % self.panes.len();
        }
    }

    /// Before opening a chat: beside the one that is open now, if there is one.
    pub(super) fn aside(&mut self, rid: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.here().open.is_some() && self.pane_with(rid).is_none() {
            self.other_pane(window, cx);
        }
    }

    pub(super) fn split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_split() {
            return self.go_to_pane((self.at + 1) % self.panes.len(), window, cx);
        }
        if self.here().open.is_some() {
            self.other_pane(window, cx);
        }
        // The next thing is to say which chat.
        self.go_to_search(window, cx);
    }

    pub(super) fn close_pane(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.is_split() {
            self.close_chat(i, cx);
            cx.notify();
        }
    }

    pub(super) fn step_pane(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        match self.at.checked_add_signed(by).filter(|i| *i < self.panes.len()) {
            Some(i) => {
                self.go_to_pane(i, window, cx);
                self.show_in_list();
            }
            None => cx.propagate(),
        }
    }

    /// Everything has another size now, so the lines on screen are measured again.
    pub(super) fn zoom(&mut self, by: Option<isize>, cx: &mut Context<Self>) {
        zoom::change(by, cx);
        self.show_size(cx);
        self.remeasure(cx);
    }

    /// The same when the letters change.
    pub(crate) fn remeasure(&mut self, cx: &mut Context<Self>) {
        for p in &self.panes {
            for s in [Some(&p.scroller), p.thread.as_ref().map(|t| &t.scroller)].into_iter().flatten() {
                s.update(cx, |s, cx| s.remeasure(cx));
            }
        }
        cx.refresh_windows();
    }

    /// The side with the keyboard is the active one, however it got there.
    pub(super) fn follow_keyboard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let has = |p: &Pane, cx: &App| p.boxes(cx).iter().any(|b| b.is_focused(window));
        if self.is_split() && !has(self.here(), cx) && let Some(i) = self.panes.iter().position(|p| has(p, cx)) {
            self.at = i;
        }
        // A click or a shortcut took the keyboard elsewhere.
        if self.searching && (self.focus.is_focused(window) || self.panes.iter().any(|p| has(p, cx))) {
            self.searching = false;
        }
        self.narrow = self.is_split() && !self.fits(self.panes.len(), window);
    }

    /// The window became too narrow for the chat beside its thread or a list, and the keys would go to a box that is
    /// not on screen, where not even Esc works.
    pub(super) fn leave_covered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.here();
        let boxes = [Some(p.composer.focus_handle(cx)), p.within.as_ref().map(|w| w.input.focus_handle(cx))];
        if (p.thread.is_some() || p.has_panel()) && !self.beside(window) && boxes.iter().flatten().any(|b| b.is_focused(window)) {
            self.focus_chat(window, cx);
        }
    }

    /// Whether there is room for so many sides.
    pub(super) fn fits(&self, sides: usize, window: &Window) -> bool {
        f32::from(window.viewport_size().width) >= self.list_width(window) + sides as f32 * NARROWEST * zoom::scale(window)
    }

    /// A click on a message leaves the keyboard with no text box. It goes back to the one beside it, unless
    /// there is selected text now, which Ctrl+C has to reach.
    pub(super) fn after_click(&self, place: Place, cx: &Context<Self>) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |_, window, cx| {
            let this = this.clone();
            window.defer(cx, move |window, cx| {
                let selected = TextSelection::has_selection(window, cx);
                this.update(cx, |this, cx| if !selected && this.nobody_types(window) {
                    match place { Place::Chat => this.focus_chat(window, cx), Place::Thread => this.focus_thread(window, cx) }
                }).ok();
            });
        }
    }

    /// A chat is open, and what is typed goes nowhere.
    fn nobody_types(&self, window: &Window) -> bool {
        (!self.here().has_panel() || self.beside(window)) && self.focus.is_focused(window) && self.here().open.is_some() && !self.read_only && self.viewing.is_none() && self.deleting.is_none() && self.page.is_none() && self.about.is_none() && self.alerting.is_none() && self.leaving_role.is_none() && self.picker.is_none()
    }

    /// Letters typed while some text is selected belong to the message.
    pub(super) fn typed_nowhere(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.home_key(e, window, cx) {
            return cx.stop_propagation();
        }
        let (key, m) = (&e.keystroke, &e.keystroke.modifiers);
        let Some(text) = key.key_char.clone().filter(|c| !c.is_empty() && !c.chars().any(char::is_control)) else { return };
        if m.control || m.alt || m.platform || !self.nobody_types(window) {
            return;
        }
        self.focus_chat(window, cx);
        let p = self.here();
        let input = p.thread.as_ref().filter(|_| !self.beside(window)).map_or(&p.composer, |t| &t.composer);
        input.update(cx, |c, cx| c.insert(text, window, cx));
        cx.stop_propagation(); // or it would be typed twice
    }

    // ---- the chat of one side

    /// Closes the chat, and its side too if there is another one.
    pub(super) fn close_chat(&mut self, i: usize, cx: &mut Context<Self>) {
        self.save_drafts();
        let boxes = self.panes[i].boxes(cx);
        if self.is_split() {
            self.panes.remove(i);
            if self.at > i || self.at == self.panes.len() {
                self.at -= 1;
            }
        } else {
            let p = &mut self.panes[i];
            (p.open, p.thread, p.members, p.kept, p.within, p.quoting, p.editing, p.names) = (None, None, None, None, None, None, None, None);
            (p.held, p.reading, p.loading, p.error) = (None, None, None, None);
            self.home_at = None;
            p.messages.clear();
            p.rows = Rc::default();
            p.scroller.update(cx, |s, cx| s.reset(0, cx));
        }
        // What had the keyboard is gone, and until something else has it no shortcut works.
        let (window, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| if boxes.iter().any(|b| b.is_focused(window)) {
                this.update(cx, |this, cx| if this.session.is_some() { this.focus_chat(window, cx) }).ok();
            }).ok();
        });
        self.tell_open();
    }

    /// Opens a chat on the active side, or goes to the side that shows it already.
    pub(super) fn open_chat(&mut self, rid: String, hit: Option<&Message>, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        if let Some(i) = self.pane_with(&rid).filter(|i| *i != self.at) {
            self.here_mut().names = None;
            self.at = i;
        }
        let p = &mut self.panes[self.at];
        p.messages = match hit {
            Some(m) => {
                let mut v = self.store.before(&rid, m.ts, 50).unwrap_or_default();
                v.extend(self.store.since(&rid, m.ts, AROUND).unwrap_or_default());
                v
            }
            None => self.store.latest(&rid, SCREEN).unwrap_or_default(),
        };
        p.around = hit.is_some();
        p.at_latest = hit.is_none_or(|m| p.messages.iter().filter(|x| x.ts >= m.ts).count() < AROUND);
        p.marked = hit.map(|m| m.id.clone().into());
        (p.asked_older, p.no_older, p.loading, p.error) = (false, false, None, None);
        let rows = Rc::new(self.lines(self.at, &rid));
        let database = started.elapsed();
        let p = &mut self.panes[self.at];
        p.rows = rows;
        let target = p.marked.as_ref().and_then(|id| p.rows.iter().position(|r| matches!(r, Row::Message { id: i, .. } | Row::Reply { id: i, .. } if i == id)));
        let count = p.rows.len();
        p.scroller.update(cx, |s, cx| {
            s.reset(count, cx);
            if let Some(ix) = target {
                s.scroll_to_item(ix.saturating_sub(3), cx); // a few lines above it, for context
            }
        });
        p.held = None;
        if p.open.as_ref() != Some(&rid) {
            (p.quoting, p.editing, p.names, p.thread, p.members, p.kept, p.within) = (None, None, None, None, None, None, None);
            p.open = Some(rid.clone());
            self.expected = None;
            self.save_drafts();
            self.tell_open();
            if let Some(room) = self.rooms.iter().find(|r| r.rid == rid) {
                let (text, hint) = (self.drafts.get(&rid).cloned().unwrap_or_default(), format!("Message {}", room.display));
                self.panes[self.at].composer.update(cx, |c, cx| {
                    writing::put(c, text, window, cx);
                    c.set_placeholder(hint, window, cx);
                });
            }
        }
        if hit.is_none() {
            self.forget_search(window, cx);
        }
        self.remove_pop_up(&rid, cx);
        self.focus_chat(window, cx);
        self.timing = Some(Timing { what: if hit.is_some() { "open-result" } else { "open-chat" }, started, database, work: started.elapsed() });
        cx.notify();
    }

    /// Reads the chat again after a change, and replaces only the lines that differ.
    pub(super) fn reload(&mut self, i: usize, cx: &mut Context<Self>) {
        let p = &mut self.panes[i];
        let Some(rid) = p.open.clone() else { return };
        p.messages = match p.messages.first() {
            Some(first) if p.around || p.messages.len() >= SCREEN => {
                self.store.since(&rid, first.ts, if p.at_latest { EVERYTHING } else { p.messages.len() })
            }
            _ => self.store.latest(&rid, SCREEN),
        }.unwrap_or_default();
        self.show(i, &rid, cx);
    }

    fn lines(&self, i: usize, rid: &str) -> Vec<Row> {
        let p = &self.panes[i];
        let coverage = self.store.room(rid).ok().flatten().and_then(|r| r.coverage);
        let outbox = if p.at_latest { self.store.outbox(rid).unwrap_or_default().into_iter().filter(|o| o.thread.is_none()).collect() } else { vec![] };
        rows::build(&p.messages, coverage, self.session.as_deref().unwrap_or(""), &outbox, &self.forwarded(&outbox), Place::Chat, &|c| self.author(c))
    }

    /// The messages of other chats that unsent ones pass on.
    fn forwarded(&self, outbox: &[Outgoing]) -> Vec<(Message, String)> {
        outbox.iter().filter_map(|o| {
            let m = self.store.message(o.quote.as_ref()?).ok().flatten().filter(|m| m.rid != o.rid)?;
            let from = self.store.room(&m.rid).ok().flatten()?.path();
            Some((m, from))
        }).collect()
    }

    /// Who wrote a quoted message. The server only gives one name, which can be either.
    pub(super) fn author(&self, c: &Card) -> (String, String) {
        c.quoted.as_ref().and_then(|id| self.store.author_of(id).ok().flatten())
            .unwrap_or_else(|| (c.author.clone(), self.store.name_of(&c.author).ok().flatten().unwrap_or_else(|| c.author.clone())))
    }

    fn show(&mut self, i: usize, rid: &str, cx: &mut Context<Self>) {
        let new = self.lines(i, rid);
        let p = &mut self.panes[i];
        if let Some((old, count)) = rows::difference(&p.rows, &new) {
            p.scroller.update(cx, |s, cx| {
                let hold = if s.is_following_tail() { None } else { rows::hold(&p.rows, &new, &old, s.logical_scroll_top()) };
                s.splice(old, count, cx);
                if let Some(top) = hold {
                    s.scroll_to_offset(top, cx);
                }
            });
            p.rows = Rc::new(new);
            cx.notify();
        }
    }

    /// Before drawing.
    pub(super) fn look_for_edited(&self) {
        self.panes.iter().for_each(|p| p.seen.set(false));
    }

    /// After drawing: scrolls to the message being changed, unless it is in view.
    pub(super) fn show_edited(&mut self, cx: &mut Context<Self>) {
        for p in &mut self.panes {
            let Some((place, above)) = p.reveal.take().filter(|_| !p.seen.get()) else { continue };
            let Some((m, _)) = p.editing.as_ref().filter(|(_, at)| *at == place) else { continue };
            let (rows, scroller) = match (&p.thread, place) { (_, Place::Chat) => (&p.rows, &p.scroller), (Some(t), _) => (&t.rows, &t.scroller), _ => continue };
            let Some(line) = rows.iter().position(|r| r.id().is_some_and(|id| **id == *m.id)) else { continue };
            scroller.update(cx, |s, cx| s.scroll_to_item(line.saturating_sub(above), cx));
            // Those above it may have been too high.
            p.reveal = (above > 0).then_some((place, 0));
            cx.notify();
        }
    }

    /// The user has scrolled close to the first message that is loaded.
    pub(super) fn wants_older(&self, i: usize, cx: &App) -> bool {
        let p = &self.panes[i];
        self.on_screen(i) && !p.no_older && !p.asked_older && !p.messages.is_empty() && p.scroller.read(cx).logical_scroll_top().item_ix < 10
    }

    /// Adds older messages from the database, or asks the server when it holds more than we do.
    pub(super) fn load_older(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(i) else { return };
        let (Some(rid), Some(first)) = (p.open.clone(), p.messages.first()) else { return };
        let started = Instant::now();
        let mut older = self.store.before(&rid, first.ts + 1, SCREEN).unwrap_or_default();
        let database = started.elapsed();
        older.retain(|m| m.ts < first.ts || !p.messages.iter().take_while(|x| x.ts == m.ts).any(|x| x.id == m.id));
        if !older.is_empty() {
            older.append(&mut p.messages);
            p.messages = older;
            self.show(i, &rid, cx);
            self.timing = Some(Timing { what: "older", started, database, work: started.elapsed() });
            return;
        }
        let more = self.store.room(&rid).ok().flatten().and_then(|r| r.coverage).is_none_or(|c| c.has_older);
        if !more {
            p.no_older = true;
        } else if matches!(self.connection, Connection::Online) && !p.asked_older {
            p.asked_older = true;
            self.engine.send(Command::Older(rid));
        }
    }

    // ---- reading

    /// The newest messages of an unread chat are in view, in the window in front.
    fn looking(&self, i: usize, cx: &App) -> Option<String> {
        let p = &self.panes[i];
        let rid = p.open.as_ref().filter(|rid| p.held.as_ref() != Some(rid) && self.on_screen(i))?;
        let new = self.rooms.iter().any(|r| &r.rid == rid && (r.unread > 0 || r.mentions > 0 || r.alert));
        let seen = self.active && p.at_latest && !p.scroller.read(cx).is_scrolled_up();
        (new && seen && !self.read_only && matches!(self.connection, Connection::Online)).then(|| rid.clone())
    }

    pub(super) fn notice_reading(&mut self, cx: &mut Context<Self>) {
        for i in 0..self.panes.len() {
            let now = self.looking(i, cx);
            if self.panes[i].reading.as_ref().map(|(rid, _)| rid) == now.as_ref() {
                continue;
            }
            self.panes[i].reading = now.map(|rid| (rid.clone(), cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LOOKED_AT).await;
                this.update(cx, |this, cx| {
                    let Some(i) = this.pane_with(&rid) else { return };
                    if this.looking(i, cx).is_some() {
                        this.remove_pop_up(&rid, cx);
                        this.engine.send(Command::Read(rid));
                    }
                    this.panes[i].reading = None;
                }).ok();
            })));
        }
    }

    /// The user sees new messages of this chat as they come.
    pub(super) fn in_view(&self, rid: &str) -> bool {
        self.active && self.pane_with(rid).is_some_and(|i| self.on_screen(i))
    }

    // ---- drawing

    pub(super) fn draw_pane(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (border, beside) = (cx.theme().border, self.beside(window));
        let p = &self.panes[i];
        let (thread, members) = (p.thread.as_ref(), p.members.as_ref().and_then(|m| self.draw_members(i, m, window, cx)));
        let kept = p.kept.as_ref().and_then(|k| self.draw_kept(i, k, window, cx));
        // The name keeps what is in one side apart from the same things in the other.
        let side = h_flex().id(("pane", i)).size_full().min_w_0().items_start().when(i > 0 && !self.narrow, |d| d.border_l_1().border_color(border))
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| this.go_to_pane(i, window, cx)))
            .when(thread.is_none() && members.is_none() && kept.is_none() || beside, |d| d.child(div().flex_1().h_full().min_w_0().capture_any_mouse_up(self.after_click(Place::Chat, cx)).child(self.draw_chat(i, cx))))
            .children(thread.map(|t| self.draw_thread(i, t, window, cx))).children(members).children(kept);
        self.landing_place(i, side, cx).test_support().into_any_element()
    }

    pub(super) fn draw_messages(&self, i: usize, place: Place, cx: &mut Context<Self>) -> AnyElement {
        let (p, tools) = (&self.panes[i], self.tools(i, place, cx));
        let (id, scroller, rows) = match (place, &p.thread) {
            (Place::Chat, _) => ("messages", &p.scroller, &p.rows),
            (_, Some(t)) => ("thread", &t.scroller, &t.rows),
            _ => return div().into_any_element(),
        };
        MessageScroller::new(id, scroller.clone(), p.drawer(place, rows.clone(), tools)).with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.))).into_any_element()
    }

    fn draw_chat(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.panes[i];
        let (list, active) = (self.list_button(i, cx), i == self.at);
        let t = cx.theme();
        let (muted, border, over, accent) = (t.muted_foreground, t.border, t.link.opacity(0.08), t.link);
        let (said, undo) = (self.said().filter(|_| active), self.undo_button().filter(|_| active));
        let note: Option<SharedString> = match (said, &p.error, p.loading) {
            (Some(n), ..) => Some(n),
            (_, Some(e), _) => Some(e.clone()),
            (_, None, Some(until)) => Some(match until.saturating_duration_since(Instant::now()).as_secs() {
                0 => "Loading…".into(),
                s => format!("Loading in {s} s, to go easy on the server").into(),
            }),
            _ => None,
        };
        let room = p.open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid));
        let head = h_flex().id("head").relative().flex_none().h(unit(44.)).px_5().gap_2().border_b_1().border_color(border)
            .when(self.is_split() && active, |d| d.child(active_line(accent))).children(list);
        let close = self.is_split().then(|| Button::new("close-pane").ghost().small().icon(IconName::Close).tooltip("Close this side (Ctrl+W)")
            .on_click(cx.listener(move |this, _, _, cx| this.close_pane(i, cx))));
        let Some(room) = room else {
            if self.at_home() {
                return v_flex().size_full().child(head).child(self.draw_home(note, undo, cx)).into_any_element();
            }
            return v_flex().size_full().child(head.child(div().flex_1()).children(close))
                .child(v_flex().flex_1().items_center().justify_center().gap_2().px_5().text_center().text_color(muted).child(if self.list_shown() { "Pick a chat on the left, or press Ctrl+K to search." } else { "Press Ctrl+K to search for a chat, or Ctrl+B to see them all." })
                    .children(note.map(|n| v_flex().items_center().gap_2().text_sm().child(n).children(undo)))).into_any_element();
        };
        let head = if self.is_split() { self.draggable(head, room) } else { head };
        v_flex().size_full().min_w_0().drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(over))
            .on_drop(cx.listener(move |this, files: &ExternalPaths, window, cx| {
                this.go_to_pane(i, window, cx);
                this.drop_files(Place::Chat, files, window, cx);
            }))
            .child(head.child(self.dot(room, cx)).child(div().min_w_0().font_semibold().truncate().when(!active, |d| d.text_color(muted)).child(room.display.clone()))
                .child(self.draw_topic(room, cx)).children(note.map(|n| h_flex().min_w_0().gap_2()
                    .child(div().id("notice").role(Role::Status).aria_label(n.clone()).min_w_0().truncate().text_xs().text_color(muted).child(n).test_support())
                    .children(undo)))
                .when(!self.read_only, |d| d.child(star(room.favourite, cx).on_click({
                    let (rid, on) = (room.rid.clone(), !room.favourite);
                    cx.listener(move |this, _, _, _| this.engine.send(Command::Favourite { rid: rid.clone(), on }))
                })))
                .when(room.kind != RoomKind::Direct, |d| d.child(Button::new("members").ghost().small().icon(icon("users")).tooltip("Who is in this chat (Ctrl+U)").on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_pane(i, window, cx);
                    this.show_members(window, cx);
                }))))
                .child({
                    let (kind, tip) = if room.kind == RoomKind::Direct { ("bookmark", "Starred messages") } else { ("pin", "Pinned messages") };
                    Button::new("kept").ghost().small().icon(icon(kind)).tooltip(tip).on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to_pane(i, window, cx);
                        this.show_kept(window, cx);
                    }))
                })
                .child(Button::new("find").ghost().small().icon(IconName::Search).tooltip("Search in this chat (Ctrl+F)").on_click(cx.listener(|this, _, window, cx| this.find_in_chat(window, cx))))
                .when(!self.is_split() || self.narrow, |d| d.child(Button::new("split").ghost().small().icon(icon("columns-2"))
                    .tooltip(if self.narrow { "Show the other chat. The window is too narrow for both (Alt+Left, Alt+Right)" } else { "Open another chat beside this one (Ctrl+\\)" })
                    .on_click(cx.listener(|this, _, window, cx| this.split(window, cx)))))
                .children(close))
            .children(self.draw_announcement(i, room, cx))
            .children(self.draw_within(i, room, cx))
            .children(self.part(What::Messages(i, Place::Chat), StyleRefinement::default().w_full().flex_1().min_h_0()))
            .when(!p.at_latest, |d| d.child(h_flex().flex_none().justify_center().py_1().child(Button::new("newest").small().label("Show newest messages")
                .on_click(cx.listener(|this, _, window, cx| if let Some(rid) = this.here().open.clone() { this.open_chat(rid, None, window, cx) })))))
            .child(if self.read_only {
                div().flex_none().px_5().py_2().border_t_1().border_color(border).text_xs().text_color(muted).child("Read-only. Nothing is sent, and no chat is marked as read.").into_any_element()
            } else {
                self.draw_compose(i, Place::Chat, Textarea::new(&p.composer).accessibility_id("compose").aria_label("Message"), cx).into_any_element()
            })
            .into_any_element()
    }
}
