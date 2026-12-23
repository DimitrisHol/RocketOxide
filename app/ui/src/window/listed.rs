//! What the list of actions asks the window to do.

use super::*;
use crate::themes::PickTheme;
use crate::zoom::{Bigger, NormalSize, Smaller};
use crate::actions::{EditLast, FavouriteChat, HideChat, LogOut, SendFile, ShowActions, WriteMessage};

impl ChatWindow {
    pub(super) fn listed(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ShowActions, window, cx| {
                // The theme list goes first: it closes when the keyboard leaves it, so nothing could give it back.
                this.themes.update(cx, |t, cx| t.cancel(window, cx));
                this.make_way(window, cx);
                this.actions.update(cx, |a, cx| a.toggle(this.read_only, window, cx));
            }))
            .on_action(cx.listener(|this, _: &PickTheme, window, cx| {
                this.make_way(window, cx);
                cx.propagate(); // the theme list opens itself
            }))
            .on_action(cx.listener(|this, _: &EditLast, window, cx| {
                let place = this.writing_place(window, cx);
                if this.here().editing.is_some() || !this.step_edit(place, -1, window, cx) {
                    this.focus_place(place, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &WriteMessage, window, cx| this.focus_place(this.writing_place(window, cx), window, cx)))
            .on_action(cx.listener(|this, _: &SendFile, window, cx| this.choose_files(this.writing_place(window, cx), window, cx)))
            .on_action(cx.listener(|this, _: &ToggleList, _, cx| this.toggle_list(cx)))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| this.show_settings(window, cx)))
            .on_action(cx.listener(|this, _: &UnreadFirst, _, cx| this.turn_unread_first(cx)))
            .on_action(cx.listener(|this, _: &ByType, _, cx| this.turn_by_type(cx)))
            .on_action(cx.listener(|this, _: &Split, window, cx| this.split(window, cx)))
            .on_action(cx.listener(|this, _: &ClosePane, _, cx| this.close_pane(this.at, cx)))
            .on_action(cx.listener(|this, _: &LeftPane, window, cx| this.step_pane(-1, window, cx)))
            .on_action(cx.listener(|this, _: &RightPane, window, cx| this.step_pane(1, window, cx)))
            .on_action(cx.listener(|this, _: &HideChat, window, cx| if let Some(rid) = this.here().open.clone() { this.hide(rid, window, cx) }))
            .on_action(cx.listener(|this, _: &FavouriteChat, _, _| if let Some(r) = this.rooms.iter().find(|r| Some(&r.rid) == this.here().open.as_ref()) {
                this.engine.send(Command::Favourite { rid: r.rid.clone(), on: !r.favourite });
            }))
            .on_action(cx.listener(|this, _: &DescribeChat, window, cx| if let Some(rid) = this.here().open.clone() { this.describe_chat(&rid, window, cx) }))
            .on_action(cx.listener(|this, _: &MuteChat, _, _| this.turn_mute()))
            .on_action(cx.listener(|this, _: &ChatAlerts, window, cx| if let Some(rid) = this.here().open.clone() { this.show_alerts(&rid, window, cx) }))
            .on_action(cx.listener(|this, _: &Bigger, _, cx| this.zoom(Some(1), cx)))
            .on_action(cx.listener(|this, _: &Smaller, _, cx| this.zoom(Some(-1), cx)))
            .on_action(cx.listener(|this, _: &NormalSize, _, cx| this.zoom(None, cx)))
            .on_action(cx.listener(|this, _: &LogOut, window, cx| this.log_out(window, cx)))
    }

    /// Only one of the lists over the window is open at a time.
    fn make_way(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.searching {
            self.end_search(window, cx);
        }
    }

    /// The message box that has the keyboard, or else the one of the chat.
    fn writing_place(&self, window: &Window, cx: &App) -> Place {
        let in_thread = self.here().thread.as_ref().is_some_and(|t| !self.beside(window) || t.composer.focus_handle(cx).is_focused(window));
        if in_thread { Place::Thread } else { Place::Chat }
    }

    pub(super) fn focus_place(&self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.here().thread, place) {
            (Some(t), Place::Thread) if !self.read_only => t.composer.update(cx, |c, cx| c.focus(window, cx)),
            _ => self.focus_chat(window, cx),
        }
    }
}
