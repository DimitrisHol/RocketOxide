//! The chat list: hiding it, so that the chats get its room, and in what order it shows them.

use super::*;

actions!(list, [ToggleList, UnreadFirst, ByType]);

pub(super) fn keys() -> [KeyBinding; 1] {
    [KeyBinding::new("ctrl-b", ToggleList, None)]
}

pub(super) const WIDTH: f32 = 300.;

/// What the parts of a chat's line know it by, to see the mouse over it.
pub(super) const LINE: &str = "chat-line";

const UNREAD_FIRST: &str = "unread_first";
const BY_TYPE: &str = "group_by_type";

pub(super) fn unread_first(cx: &App) -> bool {
    Settings::get(UNREAD_FIRST, cx) == Some("yes")
}

pub(super) fn by_type(cx: &App) -> bool {
    Settings::get(BY_TYPE, cx) != Some("no")
}

/// Has something the user hasn't seen.
pub(super) fn is_new(r: &Room) -> bool {
    r.unread > 0 || r.alert
}

/// The parts of the list with their chats, as places in `rooms`, which has the newest first. By type they are the ones of
/// the official client, and a chat is only in the first one it fits. A list in one piece needs no name.
pub(super) fn groups(rooms: &[Room], by_type: bool, unread_first: bool) -> Vec<(Option<&'static str>, Vec<usize>)> {
    let name = |r: &Room| match r {
        r if unread_first && is_new(r) => "Unread",
        _ if !by_type => "Chats",
        r if r.favourite => "Favourites",
        r if r.team => "Teams",
        r if r.kind != RoomKind::Direct => "Channels",
        _ => "Direct messages",
    };
    let mut all: Vec<_> = ["Unread", "Favourites", "Teams", "Channels", "Direct messages", "Chats"].map(|n| (Some(n), vec![])).into();
    for (i, r) in rooms.iter().enumerate() {
        all.iter_mut().find(|(n, _)| *n == Some(name(r))).expect("all names are there").1.push(i);
    }
    all.retain(|(_, chats)| !chats.is_empty());
    if let [(name @ Some("Chats"), _)] = all.as_mut_slice() {
        *name = None;
    }
    all
}

impl ChatWindow {
    /// The end of a chat's line: how much is new, and while the mouse is there, a button for the menu of a right click, so
    /// that people find it. Its room is kept, so that nothing moves when it appears.
    pub(super) fn line_end(&self, r: &Room, news: Option<AnyElement>, cx: &mut Context<Self>) -> Div {
        let open = self.menu.is_some() && self.menu_chat.as_ref() == Some(&r.rid);
        let rid = r.rid.clone();
        let more = Button::new(SharedString::from(format!("more-{}", r.name))).ghost().xsmall().icon(IconName::Ellipsis)
            .accessibility_label(format!("More options for {}", r.display))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.chat_menu(&rid, e.position(), window, cx);
            }));
        h_flex().relative().flex_none().h_full().min_w(unit(22.)).justify_end()
            .child(div().map(|d| if open { d.invisible() } else { d.group_hover(LINE, |d| d.invisible()) }).children(news))
            .child(h_flex().absolute().top_0().bottom_0().right_0()
                .when(!open, |d| d.invisible().group_hover(LINE, |d| d.visible()))
                // Or a press on it could start dragging the chat.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(more))
    }

    pub(super) fn list_shown(&self) -> bool {
        // The question before logging out is asked there too.
        !self.list_hidden || self.leaving
    }

    pub(super) fn list_width(&self, window: &Window) -> f32 {
        if self.list_shown() { WIDTH * zoom::scale(window) } else { 0. }
    }

    pub(super) fn toggle_list(&mut self, cx: &mut Context<Self>) {
        (self.list_hidden, self.leaving) = (self.list_shown(), false);
        self.show_in_list();
        cx.notify();
    }

    pub(super) fn turn_unread_first(&mut self, cx: &mut Context<Self>) {
        self.arrange(UNREAD_FIRST, !unread_first(cx), cx);
    }

    pub(super) fn turn_by_type(&mut self, cx: &mut Context<Self>) {
        self.arrange(BY_TYPE, !by_type(cx), cx);
    }

    fn arrange(&mut self, what: &str, on: bool, cx: &mut Context<Self>) {
        Settings::set(what, if on { "yes" } else { "no" }, cx);
        self.group(cx);
        self.show_in_list();
        cx.notify();
    }

    /// Beside the search: what the list shows first.
    pub(super) fn list_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        // Stays open, so that the switches and the list behind it show what they do.
        Popover::new("list-options-menu").anchor(Anchor::TopLeft)
            .trigger(Button::new("list-options").ghost().small().icon(icon("list-filter")).tooltip("Arrange the chat list"))
            .content(move |_, _, cx| this.update(cx, |this, cx| div().w(unit(230.)).child(this.list_switches(cx))))
    }

    pub(super) fn list_switches(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let row = |id: &'static str, sign: &str, name: &'static str, on: bool, turn: fn(&mut Self, &mut Context<Self>)| h_flex().h(unit(30.)).gap_2().text_sm()
            .child(icon(sign).size(unit(16.)).text_color(muted))
            .child(div().id((id, 0usize)).flex_1().cursor_pointer().child(name).on_click(cx.listener(move |this, _, _, cx| turn(this, cx))))
            .child(Switch::new(id).small().checked(on).accessibility_label(name).accessibility_id(id).on_click(cx.listener(move |this, _, _, cx| turn(this, cx))));
        v_flex()
            .child(row("switch-unread-first", "arrow-up-to-line", "Unread chats at the top", unread_first(cx), Self::turn_unread_first))
            .child(row("switch-by-type", "layers", "Group by type", by_type(cx), Self::turn_by_type))
    }

    /// In the first chat on screen, where it stays whether the list is there or not.
    pub(super) fn list_button(&self, pane: usize, cx: &mut Context<Self>) -> Option<Button> {
        let first = (0..self.panes.len()).find(|i| self.on_screen(*i)) == Some(pane);
        first.then(|| Button::new("list").ghost().small().icon(IconName::PanelLeft)
            .tooltip(if self.list_shown() { "Hide the chat list (Ctrl+B)" } else { "Show the chat list (Ctrl+B)" })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_list(cx))))
    }
}

#[cfg(test)]
mod tests {
    use super::{Room, RoomKind, groups};
    use core::prelude::v1::test;

    fn room(kind: RoomKind, team: bool, favourite: bool, unread: i64) -> Room {
        Room { rid: String::new(), kind, name: String::new(), display: String::new(), topic: String::new(), announcement: String::new(), roles: vec![], other_uid: None, unread, mentions: 0, alert: false, last_ts: 0, coverage: None, team, favourite }
    }

    #[test]
    fn chats_are_grouped_as_the_user_wants() {
        use RoomKind::*;
        let all = [room(Direct, false, false, 0), room(Channel, false, false, 2), room(Group, true, false, 0), room(Direct, false, true, 1), room(Group, false, false, 0)];
        assert_eq!(groups(&all, true, false), [(Some("Favourites"), vec![3]), (Some("Teams"), vec![2]), (Some("Channels"), vec![1, 4]), (Some("Direct messages"), vec![0])]);
        assert_eq!(groups(&all, true, true), [(Some("Unread"), vec![1, 3]), (Some("Teams"), vec![2]), (Some("Channels"), vec![4]), (Some("Direct messages"), vec![0])]);
        assert_eq!(groups(&all, false, false), [(None, vec![0, 1, 2, 3, 4])]);
        assert_eq!(groups(&all, false, true), [(Some("Unread"), vec![1, 3]), (Some("Chats"), vec![0, 2, 4])]);
        assert_eq!(groups(&all[2..3], false, true), [(None, vec![0])], "nothing is unread");
    }
}
