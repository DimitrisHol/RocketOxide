//! What the user is told about: muting a chat, the box with everything that can be set for one chat, and the settings
//! for all chats. The server keeps them and acts on them.

use super::*;
use rocketoxide_core::alerts::{Alerts, Preferences, When, words};

actions!(alerts, [MuteChat, ChatAlerts]);

/// The box about one chat. Nothing is sent before Save.
pub(super) struct Alerting {
    rid: String,
    now: Alerts,
}

const WIDTH: f32 = 440.;

type Choose = fn(&mut ChatWindow, When, &mut Context<ChatWindow>);

impl ChatWindow {
    pub(super) fn mute(&mut self, rid: &str, on: bool) {
        let Some(r) = self.rooms.iter().find(|r| r.rid == rid).filter(|_| !self.read_only) else { return };
        self.engine.send(Command::Alerts { rid: rid.to_owned(), alerts: Alerts { muted: on, ..r.alerts.clone() } });
    }

    pub(super) fn turn_mute(&mut self) {
        if let Some((rid, muted)) = self.rooms.iter().find(|r| Some(&r.rid) == self.here().open.as_ref()).map(|r| (r.rid.clone(), r.alerts.muted)) {
            self.mute(&rid, !muted);
        }
    }

    pub(super) fn show_alerts(&mut self, rid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.rooms.iter().find(|r| r.rid == rid).filter(|_| !self.read_only) else { return };
        self.alerting = Some(Alerting { rid: rid.to_owned(), now: r.alerts.clone() });
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn close_alerts(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = self.alerting.take().filter(|_| save) {
            self.engine.send(Command::Alerts { rid: a.rid, alerts: a.now });
        }
        self.focus_chat(window, cx);
        cx.notify();
    }

    fn set_alert(&mut self, cx: &mut Context<Self>, set: impl FnOnce(&mut Alerts)) {
        if let Some(a) = &mut self.alerting {
            set(&mut a.now);
            cx.notify();
        }
    }

    /// Pop-ups of this chat make no sound.
    pub(super) fn silent(&self, rid: &str) -> bool {
        let chat = self.rooms.iter().find(|r| r.rid == rid).map(|r| &r.alerts);
        chat.map_or(self.preferences.silent(), |a| if a.sound.is_empty() { self.preferences.silent() } else { a.silent() })
    }

    /// The server's answer, or the user's own change.
    pub(super) fn preferences_came(&mut self, cx: &mut Context<Self>) {
        let new = self.store.preferences().unwrap_or_default();
        if new.words != self.preferences.words {
            self.words = new.words.clone().into();
            for p in &mut self.panes {
                p.mark_again();
            }
        }
        self.preferences = new;
        self.show_words(cx);
        cx.notify();
    }

    fn prefer(&mut self, set: impl FnOnce(&mut Preferences)) {
        let mut new = self.preferences.clone();
        set(&mut new);
        self.engine.send(Command::Prefer(new));
    }

    /// The words as the user has typed them in the settings.
    pub(super) fn save_words(&mut self, typed: &str) {
        let new = words(typed);
        if !self.read_only && new != self.preferences.words {
            self.prefer(|p| p.words = new);
        }
    }

    /// A button that shows the choice and opens the others.
    fn when(&self, id: &'static str, name: &'static str, now: When, default: &'static str, offered: &'static [When], choose: Choose, cx: &mut Context<Self>) -> Div {
        let word = move |w: When| match w {
            When::Default => default,
            When::All => "All messages",
            When::Mentions => "Mentions",
            When::Nothing => "Nothing",
        };
        let this = cx.weak_entity();
        h_flex().h(unit(32.)).gap_2().text_sm().child(div().flex_1().child(name))
            .child(Button::new(id).small().outline().label(word(now)).dropdown_caret(true).disabled(self.read_only).accessibility_label(format!("{name}: {}", word(now)))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| offered.iter().fold(menu, |menu, &w| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(word(w)).checked(w == now).on_click(move |_, _, cx| { this.update(cx, |this, cx| choose(this, w, cx)).ok(); }))
                })))
    }

    fn switch(&self, id: &'static str, name: &'static str, about: &'static str, on: bool, turn: fn(&mut Self, bool, &mut Context<Self>), cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        h_flex().min_h(unit(32.)).gap_2().text_sm()
            .child(v_flex().flex_1().min_w_0().child(name).when(!about.is_empty(), |d| d.child(div().text_xs().text_color(muted).child(about))))
            .child(Switch::new(id).small().checked(on).disabled(self.read_only).accessibility_label(name).accessibility_id(id).on_click(cx.listener(move |this, _, _, cx| turn(this, !on, cx))))
    }

    /// The settings for all chats, for the settings page.
    pub(super) fn draw_preferences(&self, cx: &mut Context<Self>) -> Div {
        const EVERY: &[When] = &When::EVERY;
        // The server sends mail for mentions and direct messages, or none.
        const MAIL: &[When] = &[When::Default, When::Mentions, When::Nothing];
        let p = &self.preferences;
        v_flex()
            .child(self.when("prefer-pc", "On this PC", p.pc, "Server's default", EVERY, |this, w, _| this.prefer(|p| p.pc = w), cx))
            .child(self.when("prefer-phone", "On your phone", p.phone, "Server's default", EVERY, |this, w, _| this.prefer(|p| p.phone = w), cx))
            .child(self.when("prefer-mail", "By email", p.mail, "Server's default", MAIL, |this, w, _| this.prefer(|p| p.mail = w), cx))
            .child(self.switch("prefer-sound", "Sound", "", !p.silent(), |this, on, _| this.prefer(|p| p.set_silent(!on)), cx))
    }

    pub(super) fn draw_alerts(&self, a: &Alerting, cx: &mut Context<Self>) -> Option<AnyElement> {
        const EVERY: &[When] = &When::EVERY;
        let room = self.rooms.iter().find(|r| r.rid == a.rid)?;
        let (now, several) = (&a.now, room.kind != RoomKind::Direct);
        let on = !now.muted;
        let first = self.switch("alert-on", "Notifications from this chat", "Off mutes it everywhere: here, on your phone and by email", on, |this, on, cx| this.set_alert(cx, |a| a.muted = !on), cx);
        let rest = v_flex().when(!on, |d| d.opacity(0.5))
            .child(self.when("alert-pc", "On this PC", now.pc, "As for all chats", EVERY, |this, w, cx| this.set_alert(cx, |a| a.pc = w), cx))
            .child(self.when("alert-phone", "On your phone", now.phone, "As for all chats", EVERY, |this, w, cx| this.set_alert(cx, |a| a.phone = w), cx))
            .child(self.when("alert-mail", "By email", now.mail, "As for all chats", EVERY, |this, w, cx| this.set_alert(cx, |a| a.mail = w), cx))
            .child(self.switch("alert-sound", "Sound", "", !now.silent(), |this, on, cx| this.set_alert(cx, |a| a.set_silent(!on)), cx));
        let ignore = several.then(|| self.switch("alert-all", "Ignore @all and @here", "Only your own name counts as a mention", now.ignore_all, |this, on, cx| this.set_alert(cx, |a| a.ignore_all = on), cx));
        let unread = self.switch("alert-unread", "Show unread messages", "The number or the dot in the chat list", !now.hide_unread, |this, on, cx| this.set_alert(cx, |a| a.hide_unread = !on), cx);
        let mentions = now.hide_unread.then(|| self.switch("alert-mentions", "Still show mentions", "", !now.hide_mentions, |this, on, cx| this.set_alert(cx, |a| a.hide_mentions = !on), cx));
        let t = cx.theme();
        let line = || div().h(px(1.)).flex_none().bg(t.border);
        let buttons = h_flex().justify_end().gap_2()
            .child(Button::new("cancel-alerts").small().label("Cancel").on_click(cx.listener(|this, _, window, cx| this.close_alerts(false, window, cx))))
            .child(Button::new("save-alerts").small().primary().label("Save").on_click(cx.listener(|this, _, window, cx| this.close_alerts(true, window, cx))));
        Some(div().absolute().inset_0().occlude().flex().items_center().justify_center().p_4().bg(hsla(0., 0., 0., 0.45)).child(
            v_flex().id("alerts").w(unit(WIDTH)).max_w_full().max_h_full().overflow_y_scroll().p_5().gap_3().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                .child(div().font_semibold().truncate().child(format!("Notifications of {}", room.display)))
                .child(first).child(rest).children(ignore)
                .child(line())
                .child(unread).children(mentions)
                .child(buttons)
                .test_support(),
        ).into_any_element())
    }
}
