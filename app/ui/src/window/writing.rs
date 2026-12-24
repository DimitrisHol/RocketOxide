//! Help with writing: changing and deleting one's own messages, and finishing @names and :emoji:.

use super::*;
use crate::avatars;
use rocketoxide_core::emoji::{self, Emoji};
use rocketoxide_core::model::Person;

actions!(rocketoxide, [Up, Down, Take]);

pub fn keys() -> [KeyBinding; 4] {
    let here = Some("Compose > Input");
    [KeyBinding::new("up", Up, here), KeyBinding::new("down", Down, here), KeyBinding::new("enter", Take, here), KeyBinding::new("tab", Take, here)]
}

/// A name being typed after an @, a colon or a slash, and what it could be.
pub struct Names {
    place: Place,
    /// Where the sign and the letters after it are.
    range: Range<usize>,
    typed: String,
    found: Vec<Name>,
    chosen: usize,
}

enum Name {
    Person(Person),
    Emoji(&'static Emoji),
    Art(&'static arts::Art),
}

impl Name {
    /// What it is called on the server.
    fn id(&self) -> &str {
        match self { Self::Person(p) => &p.username, Self::Emoji(e) => e.name, Self::Art(a) => a.command }
    }
}

const SHOWN: usize = 6;
const EMOJI_SHOWN: usize = 8;
/// The server is asked for more people only after a pause in typing.
const PAUSE: Duration = Duration::from_millis(400);
/// So many lines show above a message that had to be scrolled to.
const ABOVE: usize = 4;

/// Text to go on writing, so with the cursor at its end.
pub(super) fn put(input: &mut TextareaState, text: String, window: &mut Window, cx: &mut Context<TextareaState>) {
    let end = text.len();
    input.set_value(text, window, cx);
    input.set_selected_range(end..end, cx);
}

/// The user's next message in this direction that has text to change. Coming from none, the last one.
fn next_own(rows: &[Row], from: Option<&str>, by: isize) -> Option<SharedString> {
    let own = |r: &Row| match r {
        // The one that was just sent can't be changed yet, and taking the one before it would surprise.
        Row::Message { sending: rows::Sending::OnItsWay, .. } => Some(None),
        Row::Message { id, content, mine: true, sending: rows::Sending::Done, .. } if !content.body.is_empty() => Some(Some(id.clone())),
        _ => None,
    };
    let at = match from { Some(id) => rows.iter().position(|r| r.id().is_some_and(|i| i == id))?, None => rows.len() };
    if by < 0 { rows[..at].iter().rev().find_map(own) } else { rows[at + 1..].iter().find_map(own) }.flatten()
}

/// The @ and the letters after it, if the cursor is at the end of such a name.
fn name_at(text: &str, cursor: usize) -> Option<Range<usize>> {
    word_at(text, cursor, '@', |c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The same for the colon of an emoji. One letter is not enough: that is often a smiley, such as :p.
fn emoji_at(text: &str, cursor: usize) -> Option<Range<usize>> {
    word_at(text, cursor, ':', |c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')).filter(|r| r.len() > 2)
}

fn word_at(text: &str, cursor: usize, sign: char, fits: fn(char) -> bool) -> Option<Range<usize>> {
    let before = text.get(..cursor)?;
    let at = before.rfind(sign)?;
    let letters = before[at + 1..].chars().all(fits);
    let starts = before[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '*' | '_' | '~'));
    (letters && starts).then_some(at..cursor)
}

impl ChatWindow {
    fn text_box(&self, i: usize, place: Place) -> Option<Entity<TextareaState>> {
        match place {
            Place::Chat => Some(self.panes[i].composer.clone()),
            Place::Thread => self.panes[i].thread.as_ref().map(|t| t.composer.clone()),
        }
    }

    pub(super) fn edit(&mut self, id: &str, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(m), Some(input)) = (self.store.message(id).ok().flatten(), self.text_box(self.at, place)) else { return };
        self.stop_editing(window, cx);
        self.here_mut().names = None;
        // Set first, so that this text isn't taken for a new message and kept as one.
        let body = m.body.clone();
        self.here_mut().editing = Some((m, place));
        input.update(cx, |c, cx| {
            put(c, body, window, cx);
            c.focus(window, cx);
        });
        cx.notify();
    }

    /// Adds the message as a quote to what is being written, with the cursor after it.
    pub(super) fn quote_text(&mut self, id: &str, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(m), Some(input)) = (self.store.message(id).ok().flatten(), self.text_box(self.at, place)) else { return };
        if self.read_only {
            return;
        }
        self.stop_editing(window, cx);
        input.update(cx, |c, cx| {
            let text = c.value();
            let line = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
            c.set_selected_range(text.len()..text.len(), cx);
            c.insert(format!("{line}{}", crate::rows::as_quote(&m.body)), window, cx);
            c.focus(window, cx);
        });
        cx.notify();
    }

    /// Puts back what was being written before.
    pub(super) fn stop_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((_, place)) = self.here_mut().editing.take() else { return false };
        self.notice = None;
        let id = match place { Place::Chat => self.here().open.clone(), Place::Thread => self.here().thread.as_ref().map(|t| t.id.clone()) };
        let text = id.and_then(|id| self.drafts.get(&id).cloned()).unwrap_or_default();
        if let Some(input) = self.text_box(self.at, place) {
            input.update(cx, |c, cx| put(c, text, window, cx));
        }
        cx.notify();
        true
    }

    /// Enter was pressed while editing.
    pub(super) fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((m, place)) = &self.here().editing else { return };
        let Some(input) = self.text_box(self.at, *place) else { return };
        let body = input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            self.say("A message can't be empty. To remove it, use Delete.".into());
            return cx.notify();
        }
        if body != m.body {
            self.engine.send(Command::Edit { id: m.id.clone(), body });
        }
        self.stop_editing(window, cx);
    }

    /// Up and Down move within the text, then to its start or end, and from there to the message before or after.
    fn up_or_down(&mut self, place: Place, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.text_box(self.at, place) else { return cx.propagate() };
        let text = input.read(cx);
        let (cursor, end) = (text.selected_range(), text.value().len());
        let (edge, start) = if by < 0 { (0, end) } else { (end, 0) };
        let line = |at: usize| text.range_to_bounds(&(at..at)).map(|b| b.top());
        if cursor == (edge..edge) {
            if !self.step_edit(place, by, window, cx) {
                cx.propagate();
            }
        } else if cursor.is_empty() && line(cursor.start) == line(edge) {
            // On Windows the toolkit would leave it there.
            input.update(cx, |c, cx| c.set_selected_range(edge..edge, cx));
        } else {
            if cursor == (start..start) {
                // The column it aims for may still be from the text that was here before.
                input.update(cx, |c, cx| c.set_selected_range(cursor, cx));
            }
            cx.propagate();
        }
    }

    /// Goes from the message being changed to the user's one before or after it. Without one, back takes the newest.
    pub(super) fn step_edit(&mut self, place: Place, by: isize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let p = self.here();
        let (rows, scroller) = match (&p.thread, place) { (_, Place::Chat) => (&p.rows, &p.scroller), (Some(t), _) => (&t.rows, &t.scroller), _ => return false };
        let now = match &p.editing {
            Some((m, at)) if *at == place => Some(m),
            Some(_) => return false,
            None => None,
        };
        if now.is_none() && by > 0 {
            return false;
        }
        let Some(input) = self.text_box(self.at, place) else { return false };
        if now.is_some_and(|m| input.read(cx).value() != m.body) {
            self.say("This message has changes. Enter saves them, Esc drops them.".into());
            cx.notify();
            return true;
        }
        match next_own(rows, now.map(|m| m.id.as_str()), by) {
            Some(id) => {
                self.edit(&id, place, window, cx);
                if by > 0 {
                    input.update(cx, |c, cx| c.set_selected_range(0..0, cx)); // so that Down goes through it the same way
                }
                self.here_mut().reveal = Some((place, ABOVE));
            }
            None if by > 0 => {
                let end = (place == Place::Thread || p.at_latest).then(|| scroller.clone());
                self.stop_editing(window, cx);
                end.inspect(|s| s.update(cx, |s, cx| s.scroll_to_end(cx)));
            }
            None => return now.is_some(),
        }
        true
    }

    // ---- @names and :emoji:

    /// After every change of the text.
    pub(super) fn look_for_name(&mut self, i: usize, place: Place, cx: &mut Context<Self>) {
        let before = self.panes[i].names.take();
        let Some(input) = self.text_box(i, place) else { return };
        let (text, cursor) = (input.read(cx).value(), input.read(cx).cursor());
        self.gifs_outdated(i, place, &text);
        if text.starts_with('/') && !self.read_only && self.giphy.is_none() {
            self.engine.send(Command::Giphy); // the engine asks the server once
        }
        if let Some(range) = name_at(&text, cursor) {
            let typed = text[range.start + 1..range.end].to_owned();
            self.panes[i].names = Some(Names { place, range, found: self.known_names(&typed), typed: typed.clone(), chosen: 0 }).filter(|n| !n.found.is_empty() || typed.len() > 1);
            self.ask_for_people(typed, cx);
        } else if let Some(range) = emoji_at(&text, cursor) {
            let typed = text[range.start + 1..range.end].to_owned();
            let found: Vec<_> = emoji::search(&typed).into_iter().filter(|e| !e.new).take(EMOJI_SHOWN).map(Name::Emoji).collect();
            self.panes[i].names = (!found.is_empty()).then_some(Names { place, range, typed, found, chosen: 0 });
        } else {
            let found: Vec<_> = arts::suggested(&text, cursor, self.giphy == Some(true) && !self.read_only).into_iter().map(Name::Art).collect();
            self.panes[i].names = (!found.is_empty()).then(|| Names { place, range: 0..cursor, typed: text.to_string(), found, chosen: 0 });
        }
        if before.is_some() || self.panes[i].names.is_some() {
            cx.notify();
        }
    }

    /// The server has said whether it has a /giphy, which may belong in the list that is open.
    pub(super) fn giphy_known(&mut self, has: bool, cx: &mut Context<Self>) {
        self.giphy = Some(has);
        let place = self.here().names.as_ref().filter(|n| matches!(n.found.first(), Some(Name::Art(_)))).map(|n| n.place);
        if let Some(place) = place {
            self.look_for_name(self.at, place, cx);
        }
    }

    /// People other than the user, who fit what was typed.
    pub(super) fn known(&self, typed: &str, limit: usize) -> Vec<Person> {
        let me = self.session.as_deref().unwrap_or_default();
        self.store.people(typed, limit + 1).unwrap_or_default().into_iter().filter(|p| p.username != me).take(limit).collect()
    }

    fn known_names(&self, typed: &str) -> Vec<Name> {
        self.known(typed, SHOWN).into_iter().map(Name::Person).collect()
    }

    /// Asks the server too, once per word and only after a pause.
    pub(super) fn ask_for_people(&mut self, typed: String, cx: &mut Context<Self>) {
        self.finding = (typed.trim().chars().count() > 1).then(|| cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, _| this.engine.send(Command::FindPeople(typed.trim().to_owned()))).ok();
        }));
    }

    /// The server knew more people.
    pub(super) fn more_people(&mut self, cx: &mut Context<Self>) {
        let people = |n: &&Names| !matches!(n.found.first(), Some(Name::Emoji(_) | Name::Art(_)));
        if let Some(found) = self.here().names.as_ref().filter(people).map(|n| self.known_names(&n.typed)) && let Some(n) = &mut self.here_mut().names {
            let kept = n.found.get(n.chosen).and_then(|p| found.iter().position(|f| f.id() == p.id()));
            (n.found, n.chosen) = (found, kept.unwrap_or(0));
        }
        self.more_strangers(cx);
    }

    fn take_name(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.here_mut().names.take() else { return };
        if let (Some(name), Some(input)) = (n.found.get(i), self.text_box(self.at, n.place)) {
            if let Name::Emoji(e) = name {
                Self::count_emoji(e.name, cx);
            }
            let text = match name { Name::Person(p) => format!("@{} ", p.username), Name::Emoji(e) => format!(":{}: ", e.name), Name::Art(a) => format!("/{} ", a.command) };
            input.update(cx, |c, cx| {
                c.set_selected_range(n.range, cx);
                c.replace(text, window, cx);
                c.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn step_name(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(n) = self.here_mut().names.as_mut().filter(|n| !n.found.is_empty()) else { return false };
        n.chosen = (n.chosen as isize + by).rem_euclid(n.found.len() as isize) as usize;
        cx.notify();
        true
    }

    // ---- drawing

    /// A message box, with what belongs above it. Keys it has no use for go on to the text.
    pub(super) fn draw_compose(&self, i: usize, place: Place, input: Textarea, cx: &mut Context<Self>) -> Stateful<Div> {
        let (here, p) = (cx.weak_entity(), &self.panes[i]);
        let t = cx.theme();
        let (muted, back) = (t.muted_foreground, t.muted.opacity(0.5));
        // Buttons are level with the last line of the box: its padding and border stay the same whatever the size of the text.
        let line = |button: Button| h_flex().flex_none().py(px(9.)).child(h_flex().h(rems(1.25)).child(button));
        let bar = |id: &'static str| h_flex().id(id).mb_1().px_3().py_1().gap_2().rounded_md().bg(back).text_xs();
        // Both boxes can be on screen, and must not share the state of their buttons.
        let name = match place { Place::Chat => "write-chat", Place::Thread => "write-thread" };
        let typing = match place { Place::Chat => p.open.as_ref().and_then(|rid| self.typing_line(rid, None)), Place::Thread => p.thread.as_ref().and_then(|t| self.typing_line(&t.rid, Some(&t.id))) };
        let (text, files) = match (place, &p.thread) { (Place::Thread, Some(t)) => (&t.composer, Some(&t.id)), _ => (&p.composer, p.open.as_ref()) };
        let ready = !text.read(cx).value().trim().is_empty() || files.is_some_and(|id| self.has_files(id));
        let send = Button::new("send").icon(icon("send-horizontal")).accessibility_label("Send").disabled(!ready)
            .tooltip(if p.is_editing(place) { "Save the change (Enter)" } else { "Send (Enter)" })
            .map(|b| if ready { b.primary() } else { b.ghost() })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go_to_pane(i, window, cx);
                match place { Place::Chat => this.send(window, cx), Place::Thread => this.send_reply(window, cx) }
                this.focus_place(place, window, cx);
            }));
        let (text, seen) = (text.clone(), self.smileys.clone());
        let id = text.entity_id();
        // Its place is noted, for the selector to open above it. A press on it while that is open only closes it.
        let smiley = div().relative().flex_none()
            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| if this.picking_for(id) {
                this.close_picker(window, cx);
                cx.stop_propagation();
            }))
            .child(canvas(move |bounds, _, _| { seen.borrow_mut().insert(id, bounds); }, |_, _, _, _| {}).absolute().size_full())
            .child(line(Button::new("emoji").ghost().icon(icon("smile")).accessibility_label("Emoji").tooltip_with_action("Choose an emoji", &ShowEmoji, None)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_pane(i, window, cx);
                    this.write_emoji(text.clone(), window, cx);
                }))));
        let keys = if self.chooses_gifs(i, place, cx) { "Compose Gifs" } else { "Compose" };
        let gifs = self.draw_gifs(i, place, cx);
        self.gif_keys(div().id(name), i, cx).relative().flex_none().px_5().pt_1().pb_1().key_context(keys)
            .on_action(cx.listener(move |this, _: &Up, window, cx| if !this.step_name(-1, cx) { this.up_or_down(place, -1, window, cx) }))
            .on_action(cx.listener(move |this, _: &Down, window, cx| if !this.step_name(1, cx) { this.up_or_down(place, 1, window, cx) }))
            .on_action(cx.listener(|this, _: &Take, window, cx| match this.here().names.as_ref().filter(|n| !n.found.is_empty()).map(|n| n.chosen) {
                Some(i) => this.take_name(i, window, cx),
                None => cx.propagate(),
            }))
            .children(p.names.as_ref().filter(|n| n.place == place && !n.found.is_empty()).map(|n| self.draw_names(n, cx)))
            .children(p.quoting.as_ref().filter(|_| place == Place::Chat && !p.is_editing(place)).map(|m| bar("quoting")
                .child(icon("reply").xsmall().text_color(muted)).child(div().flex_none().font_semibold().child(m.sender.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(muted).child(content::one_line(m)))
                .child(Button::new("no-quote").ghost().xsmall().icon(IconName::Close).tooltip("Don't quote it (Esc)").on_click(cx.listener(|this, _, _, cx| { this.here_mut().quoting = None; cx.notify(); })))))
            .when(p.is_editing(place), |d| d.child(bar("editing").child(icon("pencil").xsmall().text_color(muted))
                .child(div().flex_1().child("Editing your message. Enter saves it."))
                .child(Button::new("no-edit").ghost().xsmall().icon(IconName::Close).tooltip("Leave it as it was (Esc)")
                    .on_click(cx.listener(|this, _, window, cx| { this.stop_editing(window, cx); })))))
            .children(self.draw_files(i, place, cx))
            .children(gifs)
            .child(h_flex().items_end().gap_1()
                .child(line(Button::new("choose-files").ghost().icon(icon("paperclip")).tooltip("Send files. You can also drop them here, or paste a picture.")
                    .on_click(cx.listener(move |this, _, window, cx| this.choose_files(place, window, cx)))))
                .child(div().flex_1().min_w_0().child(input.on_paste(move |item, _, cx| here.update(cx, |this, cx| this.paste(place, item, cx)).unwrap_or(false))))
                .child(smiley)
                .child(line(send)))
            // Always there, so that nothing moves when someone starts.
            .child(div().id("typing").h(unit(16.)).pl(unit(36.)).text_xs().line_height(unit(16.)).truncate().text_color(muted)
                .when_some(typing, |d, text| d.role(Role::Status).aria_label(text.clone()).child(text)).test_support())
    }

    fn draw_names(&self, n: &Names, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (active, hover, muted) = (t.list_active, t.list_hover, t.muted_foreground);
        deferred(v_flex().id("names").occlude().absolute().left_5().bottom_full().w(unit(320.)).p_1().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
            .children(n.found.iter().enumerate().map(|(i, name)| h_flex().id(SharedString::from(format!("name-{}", name.id()))).px_2().py_1().gap_2().rounded_md().text_sm().cursor_pointer()
                .when(i == n.chosen, |d| d.bg(active)).when(i != n.chosen, |d| d.hover(move |d| d.bg(hover)))
                .map(|d| match name {
                    Name::Person(p) => d.child(avatars::person(&p.username, &p.name, 20., cx)).child(div().min_w_0().truncate().child(p.name.clone())).child(div().flex_none().text_xs().text_color(muted).child(p.username.clone())),
                    Name::Emoji(e) => d.child(div().w(unit(24.)).flex_none().text_lg().child(e.shown)).child(div().min_w_0().truncate().child(format!(":{}:", e.name))),
                    Name::Art(a) => d.child(div().flex_1().child(format!("/{}", a.command))).child(div().flex_none().text_color(muted).child(a.shown)),
                }).test_support()
                .on_click(cx.listener(move |this, _, window, cx| this.take_name(i, window, cx))))))
    }

    /// Asks once before a message is gone for everyone.
    pub(super) fn draw_delete(&self, m: &Message, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let id = m.id.clone();
        let mut line = content::one_line(m);
        if line.is_empty() {
            line = m.extra.files.first().map(|f| f.name.clone()).unwrap_or_default();
        }
        div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(hsla(0., 0., 0., 0.45)).child(
            v_flex().id("delete").w(unit(420.)).p_5().gap_3().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                .child(div().font_semibold().child("Delete this message?"))
                .child(div().text_sm().truncate().text_color(t.muted_foreground).child(line))
                .child(div().text_sm().child("It disappears for everyone and can't be brought back."))
                .child(h_flex().justify_end().gap_2()
                    .child(Button::new("keep-message").small().label("Keep it").on_click(cx.listener(|this, _, window, cx| { this.deleting = None; this.focus_chat(window, cx); cx.notify(); })))
                    .child(Button::new("delete-message").small().danger().label("Delete").on_click(cx.listener(move |this, _, window, cx| {
                        this.deleting = None;
                        if this.here().editing.as_ref().is_some_and(|(m, _)| m.id == id) {
                            this.stop_editing(window, cx);
                        }
                        this.engine.send(Command::Delete(id.clone()));
                        this.focus_chat(window, cx);
                        cx.notify();
                    })))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn up_and_down_go_through_ones_own_messages() {
        use rocketoxide_core::store::Outgoing;
        let msg = |id: &str, ts: i64, who: &str, body: &str| Message { id: id.into(), rid: "r".into(), ts: 1_700_000_000_000 + ts, username: who.into(), sender: who.into(), body: body.into(), ..Message::default() };
        let all = [msg("a", 1, "me", "one"), msg("b", 2, "bo", "two"), msg("c", 3, "me", "three"), msg("d", 4, "me", ""), msg("e", 5, "me", "five"), msg("f", 6, "bo", "six")];
        let go = |rows: &[Row], from, by| next_own(rows, from, by).map(|s| s.to_string());
        let rows = rows::build(&all, None, "me", &[], &[], Place::Chat, &|_| unreachable!());
        assert_eq!(go(&rows, None, -1).as_deref(), Some("e"), "the last one");
        assert_eq!(go(&rows, Some("e"), -1).as_deref(), Some("c"), "past the one without text");
        assert_eq!(go(&rows, Some("c"), -1).as_deref(), Some("a"), "past the other person's");
        assert_eq!((go(&rows, Some("a"), -1), go(&rows, Some("e"), 1), go(&rows, Some("gone"), -1)), (None, None, None));
        assert_eq!((go(&rows, Some("a"), 1).as_deref(), go(&rows, Some("c"), 1).as_deref()), (Some("c"), Some("e")));
        let sent = |error: Option<&str>| [Outgoing { id: "g".into(), rid: "r".into(), body: "seven".into(), made: 1_700_000_000_007, error: error.map(Into::into), thread: None, quote: None }];
        assert_eq!(go(&rows::build(&all, None, "me", &sent(None), &[], Place::Chat, &|_| unreachable!()), None, -1), None, "the newest is still on its way");
        assert_eq!(go(&rows::build(&all, None, "me", &sent(Some("offline")), &[], Place::Chat, &|_| unreachable!()), None, -1).as_deref(), Some("e"), "that one was never sent");
    }

    #[test]
    fn names_are_recognised_where_they_are_typed() {
        let at = |text: &str| name_at(text, text.len()).map(|r| text[r].to_owned());
        assert_eq!(at("@").as_deref(), Some("@"));
        assert_eq!(at("hello @mar").as_deref(), Some("@mar"));
        assert_eq!(at("(@maria.k").as_deref(), Some("@maria.k"));
        assert_eq!(at("γειά @Μαρ").as_deref(), Some("@Μαρ"));
        assert_eq!((at("someone@example"), at("@maria hello"), at("no name"), at("@a @")), (None, None, None, Some("@".into())));
        assert_eq!(name_at("hi @maria there", 6), Some(3..6), "only up to the cursor");
        assert_eq!(name_at("é", 1), None, "a cursor inside a letter");
    }

    #[test]
    fn emoji_are_recognised_where_they_are_typed() {
        let at = |text: &str| emoji_at(text, text.len()).map(|r| text[r].to_owned());
        assert_eq!([at(":jo"), at("well :thinkin"), at("(:+1")].map(Option::unwrap), [":jo", ":thinkin", ":+1"]);
        for text in [":", ":j", "haha :p", ":joy:", ":joy: ", "at 10:30", "https://chat", "re:jo", "so: well", "γειά :Μα"] {
            assert_eq!(at(text), None, "{text}");
        }
        assert!([":-D", ":-p", ":)", ":DD"].iter().all(|s| emoji::search(s).is_empty()), "smileys don't open the list, so Enter sends them");
    }
}
