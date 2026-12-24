//! The search over the window: chats and people first, then messages. Before anything is typed it offers the chats of late.

use super::*;

pub(super) enum Found {
    Chat(Room),
    /// Someone the user has no direct chat with yet.
    Person(Person),
    /// Between the chats and the messages.
    Title(SharedString),
    Message { hit: Box<Hit>, line: SharedString, marks: Vec<Range<usize>>, about: SharedString, time: SharedString },
}

const CHAT: f32 = 30.;
const TITLE: f32 = 28.;
const MESSAGE: f32 = 44.;
/// Of the results. It stays the same whatever is typed, so that the box stays where it is.
const HEIGHT: f32 = 450.;

impl Found {
    fn height(&self) -> f32 {
        match self { Self::Chat(_) | Self::Person(_) => CHAT, Self::Title(_) => TITLE, Self::Message { .. } => MESSAGE }
    }

    fn is_title(&self) -> bool {
        matches!(self, Self::Title(_))
    }
}

fn first(found: &[Found]) -> usize {
    found.iter().position(|f| !f.is_title()).unwrap_or(0)
}

/// Replaces the people in the results, after the chats. Returns where the chosen line is now, because the user may
/// be on the way down with the arrow keys.
fn put_in(found: &mut Vec<Found>, new: Vec<Found>, chosen: usize) -> usize {
    let end = found.iter().position(Found::is_title).unwrap_or(found.len());
    let start = end - found.iter().filter(|f| matches!(f, Found::Person(_))).count();
    let name = match found.get(chosen) { Some(Found::Person(p)) => Some(p.username.clone()), _ => None };
    let added = new.len();
    found.splice(start..end, new);
    let now = match name {
        Some(name) => found.iter().position(|f| matches!(f, Found::Person(p) if p.username == name)).unwrap_or(start),
        None if chosen >= end => chosen - (end - start) + added,
        None => chosen,
    };
    if found.get(now).is_some_and(|f| !f.is_title()) { now } else { first(found) }
}

impl ChatWindow {
    /// What was found last is still there after going to a message, until another chat is opened.
    pub(super) fn go_to_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.searching = true;
        (self.viewing, self.picker, self.deleting, self.menu) = (None, None, None, None);
        self.forwarding = None;
        self.search.update(cx, |f, cx| {
            f.focus(window, cx);
            f.select_all(window, cx);
        });
        if self.search.read(cx).value().is_empty() {
            self.show_recent(cx);
        }
        cx.notify();
    }

    pub(super) fn end_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_search(window, cx);
        self.show_in_list();
        self.focus_chat(window, cx);
        cx.notify();
    }

    pub(super) fn forget_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_serial.fetch_add(1, Ordering::Relaxed);
        self.search.update(cx, |f, cx| f.set_value("", window, cx));
        (self.searching, self.found) = (false, None);
    }

    pub(super) fn run_search(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value().to_string();
        let serial = self.search_serial.fetch_add(1, Ordering::Relaxed) + 1;
        let wanted = fold(typed.trim());
        if wanted.is_empty() {
            return self.show_recent(cx);
        }
        let started = Instant::now();
        let fits = |r: &&Room| {
            let name = fold(&format!("{} {}", r.display, r.name));
            wanted.split_whitespace().all(|w| name.contains(w))
        };
        let chats: Vec<Room> = self.rooms.iter().filter(fits).take(8).chain(self.hidden.iter().filter(fits).take(5)).cloned().collect();
        self.ask_for_people(typed.clone(), cx);
        let (store, current) = (self.search_store.clone(), self.search_serial.clone());
        cx.spawn(async move |this, cx| {
            let query = typed.clone();
            let result = cx.background_executor().spawn(async move {
                let store = store.lock().unwrap();
                // Another letter was typed while this one waited.
                (current.load(Ordering::Relaxed) == serial).then(|| {
                    let t = Instant::now();
                    let hits = store.search(&query, 100).unwrap_or_default();
                    (hits, t.elapsed())
                })
            }).await;
            let Some((hits, database)) = result else { return };
            this.update(cx, |this, cx| {
                if this.search_serial.load(Ordering::Relaxed) != serial {
                    return;
                }
                let mut found: Vec<Found> = chats.into_iter().map(Found::Chat).chain(this.strangers(&typed)).collect();
                if !hits.is_empty() {
                    found.push(Found::Title(if hits.len() < 100 { "Messages" } else { "Messages (newest 100)" }.into()));
                }
                found.extend(hits.into_iter().map(|h| {
                    let (line, marks) = snippet(&h.message.all_text(), &typed);
                    let place = match h.kind { RoomKind::Direct => h.room.clone(), _ => format!("#{}", h.room) };
                    Found::Message { line: line.into(), marks, about: format!("{} in {place}", h.message.sender).into(), time: short(h.message.ts).into(), hit: Box::new(h) }
                }));
                this.chosen = first(&found);
                this.found = Some(found);
                this.found_scroll.scroll_to_item(0, ScrollStrategy::Top);
                this.timing = Some(Timing { what: "search", started, database, work: started.elapsed() });
                cx.notify();
            }).ok();
        }).detach();
    }

    /// People the user has no direct chat with yet.
    fn strangers(&self, typed: &str) -> Vec<Found> {
        let mut people = self.known(typed, 20);
        people.retain(|p| !self.rooms.iter().chain(&self.hidden).any(|r| r.kind == RoomKind::Direct && r.name == p.username));
        people.truncate(5);
        people.into_iter().map(Found::Person).collect()
    }

    /// The server knew more people.
    pub(super) fn more_strangers(&mut self, cx: &App) {
        let typed = self.search.read(cx).value();
        if typed.trim().is_empty() {
            return;
        }
        let new = self.strangers(&typed);
        if let Some(found) = &mut self.found {
            self.chosen = put_in(found, new, self.chosen);
        }
    }

    pub(super) fn step_result(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.forwarding.is_some() {
            return self.step_target(by, cx);
        }
        let Some(found) = &self.found else { return };
        let mut next = self.chosen;
        while let Some(f) = next.checked_add_signed(by).and_then(|i| { next = i; found.get(i) }) {
            if !f.is_title() {
                self.chosen = next;
                self.found_scroll.scroll_to_item(next, ScrollStrategy::Center);
                return cx.notify();
            }
        }
    }

    /// `aside` opens it beside the chat that is open now.
    pub(super) fn open_chosen(&mut self, aside: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.found.as_ref().and_then(|f| f.get(self.chosen)) else { return };
        match found {
            Found::Title(_) => {}
            Found::Person(p) => {
                self.engine.send(Command::Direct(p.username.clone()));
                self.end_search(window, cx);
                if aside {
                    self.aside("", window, cx); // a new chat, so no side shows it yet
                }
            }
            Found::Chat(r) => {
                let rid = r.rid.clone();
                self.end_search(window, cx);
                if aside {
                    self.aside(&rid, window, cx);
                }
                self.go_to(rid, None, window, cx);
                self.show_in_list();
            }
            Found::Message { hit, .. } => {
                let m = hit.message.clone();
                self.searching = false;
                if aside {
                    self.aside(&m.rid, window, cx);
                }
                self.go_to(m.rid.clone(), Some(m), window, cx);
                self.show_in_list();
            }
        }
    }

    // ---- drawing

    /// Looks like the box it opens.
    pub(super) fn search_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.theme();
        h_flex().id("search-button").role(Role::Button).aria_label("Search chats and messages").h(unit(24.)).w_full().px_2().gap_2().rounded_md().border_1().border_color(t.input).bg(t.background)
            .text_sm().text_color(t.muted_foreground).cursor_pointer().hover(|d| d.border_color(t.muted_foreground))
            .child(Icon::new(IconName::Search).small()).child(div().flex_1().child("Search")).child(div().text_xs().child("Ctrl+K"))
            .on_click(cx.listener(|this, _, window, cx| this.go_to_search(window, cx))).test_support()
    }

    fn draw_found(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let Some(f) = self.found.as_ref().and_then(|f| f.get(i)) else { return div().into_any_element() };
        if let Found::Title(title) = f {
            return div().relative().h(unit(TITLE)).w_full().px_4().flex().items_end().pb_1()
                .when(i > 0, |d| d.child(div().absolute().top(unit(5.)).left_2().right_2().h(px(1.)).bg(t.border)))
                .child(div().text_xs().font_semibold().text_color(t.muted_foreground).child(title.clone())).into_any_element();
        }
        let row = h_flex().id(("found", i)).h(unit(f.height())).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
            .when(i == self.chosen, |d| d.bg(t.list_active)).when(i != self.chosen, |d| d.hover(|d| d.bg(t.list_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.chosen = i;
                this.open_chosen(e.modifiers().control, window, cx);
            }));
        let name = |name: &str| div().flex_1().min_w_0().truncate().child(name.to_owned());
        let label = match f {
            Found::Person(p) => p.name.clone(),
            Found::Chat(r) => r.display.clone(),
            Found::Message { line, about, .. } => format!("{about}: {line}"),
            Found::Title(title) => title.to_string(),
        };
        let row = row.role(Role::Button).aria_label(label);
        let row = match f {
            Found::Person(p) => row.child(avatars::direct(&p.username, &p.name, self.statuses.get(&p.uid).copied().unwrap_or_default(), cx)).child(name(&p.name)),
            Found::Chat(r) => row.child(self.dot(r, cx)).child(name(&r.display)).when(r.count() > 0, |d| d.child(count(r.count(), r.mentions > 0, cx))),
            Found::Message { line, marks, about, time, .. } => {
                let mark = HighlightStyle { font_weight: Some(FontWeight::BOLD), background_color: Some(t.warning.opacity(themes::FOUND)), ..Default::default() };
                row.child(v_flex().flex_1().min_w_0()
                    .child(h_flex().gap_2().text_xs().text_color(t.muted_foreground).child(div().flex_1().min_w_0().truncate().child(about.clone())).child(time.clone()))
                    .child(div().truncate().child(StyledText::new(line.clone()).with_highlights(marks.iter().map(|r| (r.clone(), mark))))))
            }
            Found::Title(_) => row,
        };
        div().w_full().px_2().child(row.test_support()).into_any_element()
    }

    pub(super) fn draw_search(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (t, scale) = (cx.theme(), zoom::scale(window));
        let height = px((HEIGHT * scale).min(f32::from(window.viewport_size().height) - 180. * scale).max(CHAT * scale));
        let list = match &self.found {
            Some(f) if f.is_empty() => div().id("nothing-found").h(height).px_4().py_2().text_sm().text_color(t.muted_foreground).child("No chat or stored message matches").test_support().into_any_element(),
            found => {
                let sizes = found.iter().flatten().map(|f| size(px(0.), px(f.height() * scale))).collect();
                v_virtual_list(cx.entity(), "found", Rc::new(sizes), |this, range, _, cx| range.map(|i| this.draw_found(i, cx)).collect::<Vec<_>>())
                    .track_scroll(&self.found_scroll).h(height).into_any_element()
            }
        };
        let panel = v_flex().id("search-box").w(unit(600.)).max_w(relative(0.95)).py_2().gap_1().rounded_lg().border_1().border_color(t.input).shadow_lg()
            .bg(t.sidebar).text_color(t.foreground).occlude()
            // Not while a menu of the text box is open.
            .on_mouse_down_out(cx.listener(|this, _, window, cx| if this.search.focus_handle(cx).is_focused(window) { this.end_search(window, cx) }))
            .child(div().key_context("ChatSearch").px_2().child(Input::new(&self.search).id("search").small().cleanable(true).aria_label("Search").prefix(Icon::new(IconName::Search).small().text_color(t.muted_foreground))))
            .child(list)
            .child(div().px_4().text_xs().text_color(t.muted_foreground).child("Enter: open   Shift+Enter: open to the side   Esc: close"));
        div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().occlude().child(panel.test_support())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn people_found_later_do_not_move_the_choice() {
        let title = || Found::Title("Messages".into());
        let people = |names: &[&str]| -> Vec<Found> { names.iter().map(|n| Found::Person(Person { username: (*n).into(), name: (*n).into(), uid: String::new() })).collect() };
        let hit = || Found::Message { hit: Box::new(Hit { message: Message::default(), room: String::new(), kind: RoomKind::Channel }), line: "".into(), marks: vec![], about: "".into(), time: "".into() };
        let mut found = vec![title(), hit(), hit()];
        assert_eq!(put_in(&mut found, people(&["ann", "bo"]), 2), 4, "still the second message");
        assert_eq!(put_in(&mut found, people(&["bo"]), 1), 0, "still bo");
        assert_eq!((put_in(&mut found, vec![], 2), found.len()), (1, 3), "still the first message, and nobody left");
        let mut nothing = vec![];
        assert_eq!((put_in(&mut nothing, people(&["ann"]), 0), nothing.len()), (0, 1), "the first person, when nothing was found before");
    }
}
