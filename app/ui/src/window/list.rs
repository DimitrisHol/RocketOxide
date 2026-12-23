//! Hiding the chat list, so that the chats get its room. It comes back by itself for a search.

use super::*;

actions!(list, [ToggleList]);

pub(super) fn keys() -> [KeyBinding; 1] {
    [KeyBinding::new("ctrl-b", ToggleList, None)]
}

const SETTING: &str = "chat_list";
pub(super) const WIDTH: f32 = 300.;

/// Whether it was hidden when the app was last used.
pub(super) fn was_hidden(cx: &App) -> bool {
    Settings::get(SETTING, cx) == Some("hidden")
}

impl ChatWindow {
    pub(super) fn list_shown(&self) -> bool {
        // The question before logging out is asked there too.
        !self.list_hidden || self.peek || self.leaving
    }

    pub(super) fn list_width(&self, window: &Window) -> f32 {
        if self.list_shown() { WIDTH * zoom::scale(window) } else { 0. }
    }

    pub(super) fn toggle_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hide = self.list_shown();
        (self.list_hidden, self.peek, self.leaving) = (hide, false, false);
        Settings::set(SETTING, if hide { "hidden" } else { "shown" }, cx);
        if hide && (self.found.is_some() || self.search.focus_handle(cx).is_focused(window)) {
            self.end_search(window, cx);
        }
        self.show_in_list();
        cx.notify();
    }

    /// Puts the keyboard in the search box, which is in the list.
    pub(super) fn go_to_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.peek = self.list_hidden;
        self.search.update(cx, |f, cx| f.focus(window, cx));
        cx.notify();
    }

    /// In the first chat on screen, where it stays whether the list is there or not.
    pub(super) fn list_button(&self, pane: usize, cx: &mut Context<Self>) -> Option<Button> {
        let first = (0..self.panes.len()).find(|i| self.on_screen(*i)) == Some(pane);
        first.then(|| Button::new("list").ghost().small().icon(IconName::PanelLeft)
            .tooltip(if self.list_shown() { "Hide the chat list (Ctrl+B)" } else { "Show the chat list (Ctrl+B)" })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_list(window, cx))))
    }
}
