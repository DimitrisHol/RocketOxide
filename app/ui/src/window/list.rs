//! Hiding the chat list, so that the chats get its room. It is there again on the next start.

use super::*;

actions!(list, [ToggleList]);

pub(super) fn keys() -> [KeyBinding; 1] {
    [KeyBinding::new("ctrl-b", ToggleList, None)]
}

pub(super) const WIDTH: f32 = 300.;

impl ChatWindow {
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

    /// In the first chat on screen, where it stays whether the list is there or not.
    pub(super) fn list_button(&self, pane: usize, cx: &mut Context<Self>) -> Option<Button> {
        let first = (0..self.panes.len()).find(|i| self.on_screen(*i)) == Some(pane);
        first.then(|| Button::new("list").ghost().small().icon(IconName::PanelLeft)
            .tooltip(if self.list_shown() { "Hide the chat list (Ctrl+B)" } else { "Show the chat list (Ctrl+B)" })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_list(cx))))
    }
}
