//! The box for passing a message on to other chats.

use super::*;
use rocketoxide_core::engine::FORWARD_MOST;

pub(super) struct Forwarding {
    message: Message,
    search: Entity<InputState>,
    note: Entity<TextareaState>,
    /// The chats it goes to, by id, in the order they were picked.
    picked: Vec<String>,
    /// The line of the list the keyboard is on.
    chosen: usize,
    scroll: UniformListScrollHandle,
    _typed: [Subscription; 2],
}

const WIDTH: f32 = 480.;
const LINE: f32 = 30.;
const LINES: f32 = 6.;

impl ChatWindow {
    pub(super) fn forward(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message) = self.store.message(id).ok().flatten().filter(|m| !self.read_only && m.can_forward()) else { return };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a chat or person"));
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 4).placeholder("Add a message (optional)"));
        let found = cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::Change => if let Some(f) = &mut this.forwarding {
                f.chosen = 0;
                f.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            },
            InputEvent::PressEnter { secondary: true, .. } => this.send_forward(window, cx),
            InputEvent::PressEnter { .. } => this.pick_chosen(window, cx),
            _ => {}
        });
        let written = cx.subscribe_in(&note, window, |this, _, e: &InputEvent, window, cx| if matches!(e, InputEvent::PressEnter { secondary: true, .. }) {
            this.send_forward(window, cx);
        });
        search.update(cx, |s, cx| s.focus(window, cx));
        self.forwarding = Some(Forwarding { message, search, note, picked: vec![], chosen: 0, scroll: UniformListScrollHandle::new(), _typed: [found, written] });
        cx.notify();
    }

    fn close_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forwarding = None;
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// The chats to choose from: the latest first, or those whose name fits what was typed.
    fn targets(&self, typed: &str) -> Vec<&Room> {
        let wanted = fold(typed.trim());
        if wanted.is_empty() {
            return self.recent();
        }
        self.rooms.iter().chain(&self.hidden).filter(|r| {
            let name = fold(&format!("{} {}", r.display, r.name));
            wanted.split_whitespace().all(|w| name.contains(w))
        }).collect()
    }

    pub(super) fn step_target(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(f) = &self.forwarding else { return };
        let lines = self.targets(&f.search.read(cx).value()).len();
        let next = f.chosen.saturating_add_signed(by).min(lines.saturating_sub(1));
        if let Some(f) = &mut self.forwarding {
            f.chosen = next;
            f.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn pick_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.forwarding else { return };
        let Some(rid) = self.targets(&f.search.read(cx).value()).get(f.chosen).map(|r| r.rid.clone()) else { return };
        self.pick_target(rid, window, cx);
    }

    /// Picks a chat, or takes it back.
    fn pick_target(&mut self, rid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.forwarding else { return };
        if let Some(at) = f.picked.iter().position(|p| *p == rid) {
            f.picked.remove(at);
        } else if f.picked.len() < FORWARD_MOST {
            f.picked.push(rid);
            // Ready for the next name.
            if !f.search.read(cx).value().is_empty() {
                f.search.update(cx, |s, cx| s.set_value("", window, cx));
                f.chosen = 0;
                f.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
        }
        f.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn send_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.forwarding.take_if(|f| !f.picked.is_empty()) else { return };
        let to = match f.picked.as_slice() {
            [one] => self.rooms.iter().chain(&self.hidden).find(|r| &r.rid == one).map_or_else(|| "one chat".to_owned(), |r| r.display.clone()),
            more => format!("{} chats", more.len()),
        };
        let body = f.note.read(cx).value().trim().to_owned();
        // Said first, so that a refusal takes its place.
        self.say(format!("Forwarded to {to}"));
        self.engine.send(Command::Forward { rids: f.picked, id: f.message.id, body });
        self.close_forward(window, cx);
    }

    pub(super) fn draw_forward(&self, f: &Forwarding, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let m = &f.message;
        let from = self.rooms.iter().chain(&self.hidden).find(|r| r.rid == m.rid);
        let mut line = content::one_line(m);
        if line.is_empty() {
            line = m.extra.quotes().map(|q| q.text.as_str()).collect::<Vec<_>>().join(" ");
        }
        // A quote carries its text to whoever reads it, but its files stay where they are.
        let files = from.filter(|r| r.kind != RoomKind::Channel && !m.extra.files.is_empty()).map(|r| match r.kind {
            RoomKind::Direct => format!("Its files can only be opened by you and {}.", r.display),
            _ => format!("Its files can only be opened by people in {}.", r.display),
        });
        let quoted = v_flex().id("forward-message").test_support().pl_3().gap_0p5().border_l_2().border_color(border)
            .child(h_flex().gap_2().text_xs().child(div().min_w_0().truncate().font_semibold().child(m.sender.clone())).child(div().flex_none().text_color(muted).child(short(m.ts))))
            .child(div().text_sm().line_clamp(3).child(line));
        let chips = f.picked.iter().filter_map(|rid| self.rooms.iter().chain(&self.hidden).find(|r| &r.rid == rid)).map(|r| {
            let rid = r.rid.clone();
            h_flex().id(SharedString::from(format!("picked-{}", r.name))).h(unit(24.)).max_w_full().pl_2().pr_0p5().gap_1p5().rounded_full().bg(t.muted).text_xs()
                .child(div().min_w_0().truncate().child(r.display.clone()))
                .child(Button::new("unpick").ghost().xsmall().icon(IconName::Close).accessibility_label("Take this one off")
                    .on_click(cx.listener(move |this, _, window, cx| this.pick_target(rid.clone(), window, cx))))
                .test_support()
        });
        let lines = self.targets(&f.search.read(cx).value()).len();
        let list = if lines == 0 {
            div().id("no-targets").h(unit(LINE * LINES)).px_2().py_1().text_sm().text_color(muted).child("No chat matches").test_support().into_any_element()
        } else {
            uniform_list("forward-to", lines, cx.processor(|this, range: Range<usize>, _, cx| this.target_lines(range, cx)))
                .track_scroll(&f.scroll).h(unit(LINE * LINES)).flex_shrink_1().min_h(unit(LINE * 2.)).into_any_element()
        };
        let full = f.picked.len() == FORWARD_MOST;
        let panel = v_flex().id("forward-box").w(unit(WIDTH)).max_w(relative(0.95)).max_h(relative(0.95)).p_4().gap_3().bg(t.popover).text_color(t.popover_foreground)
            .border_1().border_color(border).rounded_lg().shadow_lg()
            .child(h_flex().flex_none().justify_between().child(div().font_semibold().child("Forward message"))
                .child(Button::new("close-forward").ghost().xsmall().icon(IconName::Close).accessibility_label("Don't forward it").on_click(cx.listener(|this, _, window, cx| this.close_forward(window, cx)))))
            .child(quoted.flex_none())
            .when(!f.picked.is_empty(), |d| d.child(h_flex().flex_none().flex_wrap().gap_1().children(chips)))
            .child(div().flex_none().key_context("ForwardSearch").child(Input::new(&f.search).id("forward-search").small().aria_label("Find a chat or person")
                .prefix(Icon::new(IconName::Search).small().text_color(muted))))
            .child(list)
            .when(full, |d| d.child(div().flex_none().text_xs().text_color(muted).child(format!("At most {FORWARD_MOST} chats at once."))))
            .child(div().flex_none().child(Textarea::new(&f.note).accessibility_id("forward-note").aria_label("Add a message")))
            .children(files.map(|files| div().id("forward-files").flex_none().text_xs().text_color(muted).child(files).test_support()))
            .child(h_flex().flex_none().gap_2()
                .child(div().flex_1().min_w_0().text_xs().text_color(muted).child("Enter: pick   Ctrl+Enter: forward"))
                .child(Button::new("cancel-forward").small().label("Cancel").on_click(cx.listener(|this, _, window, cx| this.close_forward(window, cx))))
                .child(Button::new("send-forward").small().primary().label("Forward").disabled(f.picked.is_empty()).on_click(cx.listener(|this, _, window, cx| this.send_forward(window, cx)))));
        div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(hsla(0., 0., 0., 0.45)).child(panel.test_support()).into_any_element()
    }

    fn target_lines(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(f) = &self.forwarding else { return vec![] };
        let targets = self.targets(&f.search.read(cx).value());
        range.filter_map(|i| targets.get(i).map(|r| (i, *r))).map(|(i, r)| {
            let t = cx.theme();
            let (rid, picked) = (r.rid.clone(), f.picked.contains(&r.rid));
            h_flex().id(SharedString::from(format!("forward-to-{}", r.name))).role(Role::Button).aria_label(r.display.clone()).h(unit(LINE)).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
                .when(i == f.chosen, |d| d.bg(t.list_active)).when(i != f.chosen, |d| d.hover(|d| d.bg(t.list_hover)))
                .child(self.dot(r, cx))
                .child(div().flex_1().min_w_0().truncate().child(r.display.clone()))
                .when(picked, |d| d.child(Icon::new(IconName::Check).small().text_color(t.link)))
                .on_click(cx.listener(move |this, _, window, cx| this.pick_target(rid.clone(), window, cx)))
                .test_support().into_any_element()
        }).collect()
    }
}
