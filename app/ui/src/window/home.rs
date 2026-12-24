//! What there is to open: the chats of late under an empty search, and the page shown while no chat is open.

use super::*;
use std::cmp::Reverse;

/// Under an empty search.
const RECENT: usize = 10;
/// In each group of the page.
const MOST: usize = 8;

impl ChatWindow {
    /// The chats the user talked in last: where they wrote, or where someone wrote to them alone. Then the others.
    pub(super) fn recent(&self) -> Vec<&Room> {
        let mut talked: Vec<(i64, &Room)> = self.rooms.iter().map(|r| {
            let wrote = self.wrote.get(&r.rid).copied().unwrap_or(0);
            (if r.kind == RoomKind::Direct { wrote.max(r.last_ts) } else { wrote }, r)
        }).collect();
        talked.sort_by_key(|(at, _)| Reverse(*at)); // the others stay as they are, with the newest first
        talked.into_iter().map(|(_, r)| r).collect()
    }

    /// Before anything is typed, the search offers these.
    pub(super) fn show_recent(&mut self, cx: &mut Context<Self>) {
        self.search_serial.fetch_add(1, Ordering::Relaxed); // what was typed before is no longer wanted
        // One that is open already is not worth a line.
        let chats: Vec<search::Found> = self.recent().into_iter().filter(|r| self.pane_with(&r.rid).is_none()).take(RECENT).cloned().map(search::Found::Chat).collect();
        self.found = (!chats.is_empty()).then(|| chats);
        self.chosen = 0;
        self.found_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn at_home(&self) -> bool {
        !self.is_split() && self.here().open.is_none() && !self.rooms.is_empty()
    }

    /// Every chat is in one group only, the first it belongs to. With how many more there are.
    fn home(&self) -> Vec<(&'static str, Vec<&Room>, usize)> {
        let groups = [
            ("Favourites", self.rooms.iter().filter(|r| r.favourite).collect()),
            ("Unread", self.rooms.iter().filter(|r| !r.favourite && r.stands_out()).collect()),
            ("Recent", self.recent().into_iter().filter(|r| !r.favourite && !r.stands_out()).take(MOST).collect()),
        ];
        groups.into_iter().filter(|(_, chats): &(_, Vec<&Room>)| !chats.is_empty()).map(|(name, mut chats)| {
            let more = chats.len().saturating_sub(MOST);
            chats.truncate(MOST);
            (name, chats, more)
        }).collect()
    }

    /// Up, Down and Enter work there, and typing starts a search. False when the key means nothing.
    pub(super) fn home_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (key, m) = (&e.keystroke, &e.keystroke.modifiers);
        if !self.at_home() || !self.focus.is_focused(window) || self.viewing.is_some() || m.control || m.alt || m.platform {
            return false;
        }
        match key.key.as_str() {
            "up" => self.step_home(-1, cx),
            "down" => self.step_home(1, cx),
            "enter" => {
                let Some(rid) = self.home_at.clone().filter(|at| self.rooms.iter().any(|r| r.rid == *at)) else { return false };
                self.open_chat(rid, None, window, cx);
                self.show_in_list();
            }
            _ => {
                let Some(text) = key.key_char.clone().filter(|c| !c.trim().is_empty() && !c.chars().any(char::is_control)) else { return false };
                self.go_to_search(window, cx);
                self.search.update(cx, |f, cx| f.insert(text, window, cx));
            }
        }
        true
    }

    fn step_home(&mut self, by: isize, cx: &mut Context<Self>) {
        // Each chat with its line on the page, where the names of the groups have one too.
        let mut line = 0;
        let mut chats: Vec<(String, usize)> = vec![];
        for (_, group, more) in self.home() {
            line += 1;
            chats.extend(group.iter().enumerate().map(|(i, r)| (r.rid.clone(), line + i)));
            line += group.len() + usize::from(more > 0);
        }
        let at = self.home_at.as_ref().and_then(|at| chats.iter().position(|(rid, _)| rid == at));
        let next = at.map_or(0, |i| (i as isize + by).clamp(0, chats.len() as isize - 1) as usize);
        if let Some((rid, line)) = chats.into_iter().nth(next) {
            self.home_scroll.scroll_to_item(line);
            self.home_at = Some(rid);
            cx.notify();
        }
    }

    pub(super) fn draw_home(&self, note: Option<SharedString>, undo: Option<Entity<undo::Countdown>>, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let line = || div().flex_none().w_full().max_w(unit(440.)).mx_auto();
        let mut lines: Vec<AnyElement> = vec![];
        for (name, chats, more) in self.home() {
            lines.push(line().px_4().pt_5().pb_1().text_xs().font_semibold().text_color(muted).child(name).into_any_element());
            lines.extend(chats.into_iter().map(|r| line().child(self.chat_row(r, true, cx)).into_any_element()));
            if more > 0 {
                lines.push(line().px_4().py_1().text_xs().text_color(muted).child(format!("and {more} more in the chat list")).into_any_element());
            }
        }
        v_flex().flex_1().min_h_0().w_full()
            .child(v_flex().id("home").flex_1().min_h_0().w_full().px_5().pt_4().pb_5().overflow_y_scroll().track_scroll(&self.home_scroll).children(lines).test_support())
            .child(h_flex().flex_none().w_full().justify_center().gap_2().px_5().pb_3().text_xs().text_color(muted).child(div().min_w_0().child(note.unwrap_or("Type to search, or pick a chat with the arrow keys and Enter.".into()))).children(undo))
            .into_any_element()
    }
}
