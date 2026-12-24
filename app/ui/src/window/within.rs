//! Search in the open chat: a line under its name, and the messages found below it.

use super::*;
use crate::format::day;

actions!(within, [FindInChat, Older, Newer]);

pub(super) fn keys() -> [KeyBinding; 3] {
    let here = Some("ChatFind > Input");
    [KeyBinding::new("ctrl-f", FindInChat, None), KeyBinding::new("down", Older, here), KeyBinding::new("up", Newer, here)]
}

const LIMIT: usize = 500;
const LINE: f32 = 44.;
/// So many lines of the list are in view, and the rest of the room is for the chat itself.
const VISIBLE: usize = 5;

pub(super) struct Within {
    pub(super) rid: String,
    pub(super) input: Entity<InputState>,
    /// The newest first. None until something was typed.
    hits: Option<Vec<Message>>,
    /// What they were found with.
    typed: SharedString,
    /// The one that is shown in the chat.
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    /// Counts the letters typed, so that an earlier one is not searched for or shown any more.
    serial: Arc<AtomicU64>,
    _typed: Subscription,
}

impl ChatWindow {
    pub(super) fn find_in_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rid) = self.here().open.clone() else { return self.go_to_search(window, cx) };
        if self.here().within.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search in this chat"));
            let typed = cx.subscribe_in(&input, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::Change => this.look_within(cx),
                InputEvent::PressEnter { shift, .. } => this.step_within(if *shift { -1 } else { 1 }, window, cx),
                _ => {}
            });
            self.here_mut().within = Some(Within { rid, input, hits: None, typed: "".into(), chosen: None, scroll: UniformListScrollHandle::new(), serial: Arc::default(), _typed: typed });
        }
        self.focus_within(window, cx);
        cx.notify();
    }

    fn focus_within(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(w) = &self.here().within {
            w.input.update(cx, |f, cx| f.focus(window, cx));
        }
    }

    fn look_within(&mut self, cx: &mut Context<Self>) {
        self.look_in(self.at, false, cx);
    }

    /// There are other messages than before, perhaps older ones that were searched for.
    pub(super) fn look_again(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(rid) = self.panes[i].within.as_ref().map(|w| w.rid.clone()) else { return };
        // How far back it goes shows below the search.
        if let (Ok(Some(now)), Some(r)) = (self.store.room(&rid), self.rooms.iter_mut().find(|r| r.rid == rid)) {
            r.coverage = now.coverage;
        }
        self.look_in(i, true, cx);
    }

    /// `again` keeps the place in the list, and the message that is shown.
    fn look_in(&mut self, i: usize, again: bool, cx: &mut Context<Self>) {
        let Some(w) = &mut self.panes[i].within else { return };
        let (started, typed, rid) = (Instant::now(), w.input.read(cx).value().to_string(), w.rid.clone());
        let (current, serial) = (w.serial.clone(), w.serial.fetch_add(1, Ordering::Relaxed) + 1);
        let same = current.clone();
        if typed.trim().is_empty() {
            (w.hits, w.chosen) = (None, None);
            return cx.notify();
        }
        let store = self.search_store.clone();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move {
                let store = store.lock().unwrap();
                (current.load(Ordering::Relaxed) == serial).then(|| {
                    let t = Instant::now();
                    (store.search_in(&rid, &typed, LIMIT).unwrap_or_default(), typed, t.elapsed())
                })
            }).await;
            let Some((hits, typed, database)) = found else { return };
            this.update(cx, |this, cx| if let Some(w) = this.panes.iter_mut().filter_map(|p| p.within.as_mut()).find(|w| Arc::ptr_eq(&w.serial, &same) && w.serial.load(Ordering::Relaxed) == serial) {
                let shown = w.chosen.filter(|_| again).and_then(|i| Some(w.hits.as_ref()?.get(i)?.id.clone()));
                w.chosen = shown.and_then(|id| hits.iter().position(|m| m.id == id));
                (w.hits, w.typed) = (Some(hits), typed.into());
                if again {
                    return cx.notify();
                }
                w.scroll.scroll_to_item(0, ScrollStrategy::Top);
                this.timing = Some(Timing { what: "find", started, database, work: started.elapsed() });
                cx.notify();
            }).ok();
        }).detach();
    }

    /// Goes to an older or a newer message that was found, and shows it in the chat.
    pub(super) fn step_within(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &self.here().within else { return };
        let count = w.hits.as_ref().map_or(0, Vec::len);
        let next = match w.chosen { Some(i) => i as isize + by, None => 0 };
        if next >= 0 && (next as usize) < count {
            self.show_within(next as usize, window, cx);
        }
    }

    fn show_within(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(w) = &mut self.here_mut().within else { return };
        let Some(m) = w.hits.as_ref().and_then(|h| h.get(i)).cloned() else { return };
        w.chosen = Some(i);
        w.scroll.scroll_to_item(i, ScrollStrategy::Center);
        self.open_chat(m.rid.clone(), Some(&m), window, cx);
        self.focus_within(window, cx);
    }

    /// True when it was open.
    pub(super) fn close_within(&mut self) -> bool {
        self.here_mut().within.take().is_some()
    }

    pub(super) fn draw_within(&self, pane: usize, room: &Room, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let w = self.panes[pane].within.as_ref()?;
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let count = w.hits.as_ref().map_or(0, Vec::len);
        let words: Option<SharedString> = w.hits.as_ref().map(|_| match (count, w.chosen) {
            (0, _) => "Nothing found".into(),
            (LIMIT.., None) => format!("The newest {LIMIT}").into(),
            (LIMIT.., Some(i)) => format!("{} of {LIMIT}+", i + 1).into(),
            (_, None) => format!("{count} found").into(),
            (_, Some(i)) => format!("{} of {count}", i + 1).into(),
        });
        // Older history may never have been fetched, and then "nothing found" says little.
        let back = room.coverage.as_ref().filter(|c| c.has_older).map(|c| {
            let (rid, on) = (room.rid.clone(), !room.whole);
            let (words, label) = if on {
                (format!("Messages before {} are not on this PC, so they are not searched.", day(c.from)), "Download them")
            } else {
                (format!("Downloading older messages, back to {} so far.", day(c.from)), "Stop")
            };
            h_flex().gap_2().text_xs().text_color(muted).child(div().min_w_0().child(words))
                .child(Button::new("whole-history").flex_none().xsmall().label(label).on_click(cx.listener(move |this, _, _, _| this.engine.send(Command::Whole { rid: rid.clone(), on }))))
        });
        let step = |id: &'static str, name, tip, by: isize| Button::new(id).ghost().small().icon(name).tooltip(tip).disabled(count == 0)
            .on_click(cx.listener(move |this, _, window, cx| this.step_within(by, window, cx)));
        let (newer, older) = (step("newer", IconName::ChevronUp, "Newer (Up)", -1), step("older", IconName::ChevronDown, "Older (Down or Enter)", 1));
        let shown = count.min(VISIBLE);
        Some(v_flex().id("find").key_context("ChatFind").flex_none().px_5().py_2().gap_1().border_b_1().border_color(border)
            .on_action(cx.listener(|this, _: &Older, window, cx| this.step_within(1, window, cx)))
            .on_action(cx.listener(|this, _: &Newer, window, cx| this.step_within(-1, window, cx)))
            .child(h_flex().gap_1()
                .child(div().flex_1().min_w_0().child(Input::new(&w.input).id("find-in-chat").small().aria_label("Search in this chat").prefix(Icon::new(IconName::Search).small().text_color(muted))))
                .children(words.map(|n| div().flex_none().px_2().text_xs().text_color(muted).child(n)))
                .child(newer).child(older)
                .child(Button::new("close-find").ghost().small().icon(IconName::Close).tooltip("Close (Esc)").on_click(cx.listener(|this, _, window, cx| {
                    this.close_within();
                    this.focus_chat(window, cx);
                    cx.notify();
                }))))
            .when(shown > 0, |d| d.child(div().h(unit(LINE * shown as f32)).child(uniform_list("found-in-chat", count,
                cx.processor(move |this, range: Range<usize>, _, cx| range.map(|i| this.draw_line(pane, i, cx)).collect::<Vec<_>>())).size_full().track_scroll(&w.scroll))))
            .children(back))
    }

    fn draw_line(&self, pane: usize, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let Some((w, m)) = self.panes.get(pane).and_then(|p| p.within.as_ref()).and_then(|w| Some((w, w.hits.as_ref()?.get(i)?))) else { return div().into_any_element() };
        let (text, marks) = snippet(&m.all_text(), &w.typed);
        let mark = HighlightStyle { font_weight: Some(FontWeight::BOLD), background_color: Some(t.warning.opacity(themes::FOUND)), ..Default::default() };
        let chosen = w.chosen == Some(i);
        v_flex().id(("hit", i)).h(unit(LINE)).w_full().px_2().justify_center().rounded_md().text_sm().cursor_pointer()
            .when(chosen, |d| d.bg(t.list_active)).when(!chosen, |d| d.hover(|d| d.bg(t.list_hover)))
            .on_click(cx.listener(move |this, _, window, cx| this.show_within(i, window, cx)))
            .child(h_flex().gap_2().text_xs().text_color(t.muted_foreground).child(div().flex_1().min_w_0().truncate().child(m.sender.clone())).child(short(m.ts)))
            .child(div().truncate().child(StyledText::new(text).with_highlights(marks.into_iter().map(|r| (r, mark)))))
            .test_support().into_any_element()
    }
}
