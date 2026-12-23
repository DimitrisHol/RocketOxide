//! The pinned messages of a channel, group or team, or the starred ones of a direct chat: a panel on its right, in the
//! place of a thread.

use super::*;
use crate::format::when;
use rocketoxide_core::model::Right;

/// The list of one chat, as far as the server has told. Changes that arrive later are put into it.
pub(super) struct Kept {
    asked: Instant,
    /// Nothing until the first answer. The newest first.
    messages: Option<Vec<Message>>,
    total: usize,
    error: Option<SharedString>,
}

const WIDTH: f32 = 300.;
/// Opening the panel again asks the server again only after this long.
const FRESH: Duration = Duration::from_secs(60);

/// Puts a message into the list, or takes it out, as it says of itself.
fn put(all: &mut Vec<Message>, m: &Message, star: bool, uid: &str) {
    all.retain(|x| x.id != m.id);
    if m.is_kept(star, uid) {
        let at = all.partition_point(|x| x.ts > m.ts);
        all.insert(at, m.clone());
    }
}

impl ChatWindow {
    /// Whether this chat's list is of starred messages and not of pinned ones.
    pub(super) fn stars(&self, rid: &str) -> bool {
        self.rooms.iter().any(|r| r.rid == rid && r.kind == RoomKind::Direct)
    }

    /// Whether the user may pin and unpin there. Stars are everyone's own.
    pub(super) fn may_keep(&self, rid: &str) -> bool {
        !self.read_only && self.rooms.iter().find(|r| r.rid == rid).is_some_and(|r| r.kind == RoomKind::Direct || self.may(Right::PinMessage, r))
    }

    /// Opens the panel, or closes it.
    pub(super) fn show_kept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_kept() {
            let Some(rid) = self.here().open.clone() else { return };
            if !self.stars(&rid) {
                self.need_rights();
            }
            self.close_thread();
            self.close_members();
            self.here_mut().kept = Some(ScrollHandle::new());
            self.ask_for_kept(rid);
        }
        self.focus_chat(window, cx);
        cx.notify();
    }

    fn ask_for_kept(&mut self, rid: String) {
        if self.kept.get(&rid).is_some_and(|k| k.error.is_none() && k.asked.elapsed() < FRESH) {
            return;
        }
        let k = self.kept.entry(rid.clone()).or_insert_with(|| Kept { asked: Instant::now(), messages: None, total: 0, error: None });
        (k.asked, k.error) = (Instant::now(), None);
        self.engine.send(Command::Kept(rid));
    }

    pub(super) fn kept_came(&mut self, rid: String, result: Result<(Vec<Message>, usize), String>) {
        let Some(k) = self.kept.get_mut(&rid) else { return };
        match result {
            Ok((mut all, total)) => {
                all.sort_by_key(|m| std::cmp::Reverse(m.ts));
                (k.messages, k.total, k.error) = (Some(all), total, None);
            }
            Err(why) => k.error = Some(why.into()),
        }
    }

    pub(super) fn kept_changed(&mut self, m: &Message) {
        let star = self.stars(&m.rid);
        let Some(k) = self.kept.get_mut(&m.rid) else { return };
        let Some(all) = &mut k.messages else { return };
        let before = all.len();
        put(all, m, star, &self.me);
        k.total = (k.total + all.len()).saturating_sub(before);
    }

    pub(super) fn kept_gone(&mut self, id: &str) {
        for k in self.kept.values_mut() {
            let Some(all) = &mut k.messages else { continue };
            let before = all.len();
            all.retain(|m| m.id != id);
            k.total = k.total.saturating_sub(before - all.len());
        }
    }

    /// Something is in the list that is not stored here, so only the server can say what. Asked now if the list is
    /// on screen, and else when it is opened.
    pub(super) fn kept_stale(&mut self, rid: String) {
        self.kept.remove(&rid);
        if self.pane_with(&rid).is_some_and(|i| self.panes[i].kept.is_some()) {
            self.ask_for_kept(rid);
        }
    }

    pub(super) fn close_kept(&mut self) -> bool {
        self.here_mut().kept.take().is_some()
    }

    /// Pins a message or stars it, or takes that back.
    pub(super) fn keep(&mut self, id: &str, on: bool) {
        let listed = || self.kept.values().flat_map(|k| k.messages.iter().flatten()).find(|m| m.id == id).cloned();
        if let Some(m) = self.store.message(id).ok().flatten().or_else(listed) {
            self.engine.send(Command::Keep { message: Box::new(m), on });
        }
    }

    /// Goes to a message of the list, which may be too old to be stored here.
    fn visit(&mut self, m: Message, window: &mut Window, cx: &mut Context<Self>) {
        if !self.beside(window) {
            self.close_kept(); // it would cover the message
        }
        if self.store.message(&m.id).ok().flatten().is_some() {
            self.act(Act::Jump(m.id.into()), window, cx);
        } else {
            self.engine.send(Command::Remember(Box::new(m)));
        }
        cx.notify();
    }

    /// The message that was asked to be shown is stored now.
    pub(super) fn remembered(&mut self, id: String, cx: &mut Context<Self>) {
        let (window, this) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.act(Act::Jump(id.into()), window, cx)).ok()).ok();
        });
    }

    fn draw_kept_line(&self, i: usize, m: &Message, star: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let text = content::one_line(m);
        let text = if text.is_empty() { "A message without text".to_owned() } else { text };
        let (id, to) = (m.id.clone(), m.clone());
        let (remove, tip) = if star { ("bookmark-x", "Remove the star") } else { ("pin-off", "Unpin") };
        h_flex().id(SharedString::from(format!("kept-{}", m.id))).w_full().flex_none().px_4().py_2().gap_2().items_start().border_b_1().border_color(t.border)
            .cursor_pointer().hover(|d| d.bg(t.list_hover))
            .on_click(cx.listener(move |this, _, window, cx| { this.go_to_pane(i, window, cx); this.visit(to.clone(), window, cx); }))
            .child(div().flex_none().pt_0p5().child(avatars::person(&m.username, &m.sender, 24., cx)))
            .child(v_flex().flex_1().min_w_0()
                .child(h_flex().h(unit(24.)).gap_2()
                    .child(div().min_w_0().truncate().text_sm().font_semibold().child(m.sender.clone()))
                    .child(div().flex_none().text_xs().text_color(t.muted_foreground).child(when(m.ts)))
                    .child(div().flex_1())
                    .when(self.may_keep(&m.rid), |d| d.child(Button::new(SharedString::from(format!("unkeep-{}", m.id))).ghost().xsmall().icon(icon(remove)).tooltip(tip)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation(); // or the line would open the message
                            this.keep(&id, false);
                        })))))
                .child(div().w_full().text_sm().line_clamp(4).text_ellipsis().child(text)))
            .test_support().into_any_element()
    }

    pub(super) fn draw_kept(&self, i: usize, scroll: &ScrollHandle, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let room = self.panes[i].open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid))?;
        let (beside, star, known) = (self.beside(window), room.kind == RoomKind::Direct, self.kept.get(&room.rid));
        let list = self.list_button(i, cx).filter(|_| !beside);
        let lines: Vec<_> = known.and_then(|k| k.messages.as_ref()).into_iter().flatten().map(|m| self.draw_kept_line(i, m, star, cx)).collect();
        let t = cx.theme();
        let note = |text: SharedString| div().id("kept-note").role(Role::Status).aria_label(text.clone()).flex_none().px_4().py_3().text_sm().text_color(t.muted_foreground).child(text).test_support();
        let body = match known {
            Some(Kept { messages: Some(all), total, .. }) if all.is_empty() && *total == 0 => vec![note(if star {
                "No starred messages yet. To add one, right-click a message and choose Star."
            } else if self.may_keep(&room.rid) {
                "No pinned messages yet. To add one, right-click a message and choose Pin."
            } else {
                "No pinned messages yet."
            }.into()).into_any_element()],
            Some(Kept { messages: Some(all), total, .. }) => {
                let more = (*total > all.len()).then(|| note(format!("The newest {} of {total}", all.len()).into()).into_any_element());
                lines.into_iter().chain(more).collect()
            }
            Some(Kept { error: Some(why), .. }) => vec![note(why.clone()).into_any_element()],
            _ => vec![note("Loading…".into()).into_any_element()],
        };
        let name = if star { "Starred messages" } else { "Pinned messages" };
        // Without its chat beside it, the panel has to say where it is.
        let title = if beside { name.to_owned() } else { format!("{name} of {}", room.display) };
        Some(v_flex().id("kept-panel").h_full().min_w_0().map(|d| if beside { d.flex_none().w(unit(WIDTH)).border_l_1().border_color(t.border) } else { d.flex_1() })
            .child(h_flex().relative().flex_none().h(unit(44.)).px_4().gap_2().border_b_1().border_color(t.border)
                .when(!beside && self.is_split() && i == self.at, |d| d.child(panes::active_line(t.link))).children(list)
                .child(div().min_w_0().font_semibold().truncate().child(title)).child(div().flex_1())
                .child(Button::new("close-kept").ghost().small().icon(IconName::Close).tooltip("Close the list (Esc)")
                    .on_click(cx.listener(move |this, _, window, cx| { this.go_to_pane(i, window, cx); this.close_kept(); this.focus_chat(window, cx); cx.notify(); }))))
            .child(v_flex().id("kept-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(scroll).children(body))
            .test_support().into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{Message, put};
    use core::prelude::v1::test;

    #[test]
    fn the_list_follows_what_a_message_says_of_itself() {
        let message = |id: &str, ts: i64, pinned: bool| {
            let mut m = Message { id: id.into(), ts, ..Message::default() };
            m.extra.pinned = pinned;
            m
        };
        let ids = |all: &[Message]| all.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let mut all = vec![message("c", 3, true), message("a", 1, true)];
        put(&mut all, &message("b", 2, true), false, "me");
        put(&mut all, &message("d", 4, true), false, "me");
        assert_eq!(ids(&all), ["d", "c", "b", "a"], "the newest first");
        put(&mut all, &message("c", 3, false), false, "me");
        put(&mut all, &message("x", 9, false), false, "me");
        assert_eq!(ids(&all), ["d", "b", "a"]);
        put(&mut all, &message("b", 2, true), true, "me");
        assert_eq!(ids(&all), ["d", "a"], "a pin is no star");
    }
}
