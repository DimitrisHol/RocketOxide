//! The settings page: how pop-ups look, with a button to try them, and how the chat list is arranged.

use super::*;
use crate::banners;

actions!(options, [ShowSettings]);

pub(super) fn keys() -> [KeyBinding; 1] {
    [KeyBinding::new("ctrl-,", ShowSettings, None)]
}

/// The setting that turns previews of links off.
const PREVIEWS: &str = "previews";

pub(super) fn previews(cx: &App) -> bool {
    Settings::get(PREVIEWS, cx) != Some("no")
}

/// Stands in the pop-ups while the user has written nothing else.
const EXAMPLE: &str = "Lunch at one? The usual place.";
/// How large the pop-ups are here, compared with the real ones.
const SMALLER: f32 = 0.78;

pub(super) struct Page {
    text: Entity<InputState>,
    _typing: Subscription,
}

impl ChatWindow {
    /// Opens the page, or closes it.
    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_settings(cx) {
            self.focus_chat(window, cx);
        } else {
            let text = cx.new(|cx| InputState::new(window, cx).placeholder(EXAMPLE));
            text.update(cx, |t, cx| t.focus(window, cx));
            let _typing = cx.subscribe(&text, |this, _, e: &InputEvent, cx| match e {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.try_pop_up(cx),
                _ => {}
            });
            self.page = Some(Page { text, _typing });
        }
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.page.take().is_some();
        if open {
            self.remove_pop_up(popups::TEST, cx);
        }
        open
    }

    fn preview_switch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const NAME: &str = "Show previews of links and GIFs";
        let turn = |cx: &mut Context<Self>| {
            Settings::set(PREVIEWS, if previews(cx) { "no" } else { "yes" }, cx);
            cx.notify();
        };
        h_flex().h(unit(30.)).gap_2().text_sm()
            .child(div().id("switch-previews-name").flex_1().cursor_pointer().child(NAME).on_click(cx.listener(move |_, _, _, cx| turn(cx))))
            .child(Switch::new("switch-previews").small().checked(previews(cx)).accessibility_label(NAME).accessibility_id("switch-previews").on_click(cx.listener(move |_, _, _, cx| turn(cx))))
    }

    fn myself(&self) -> (String, String) {
        let username = self.session.clone().unwrap_or_default().to_string();
        let name = self.store.name_of(&username).ok().flatten().unwrap_or_else(|| username.clone());
        (username, name)
    }

    fn example(&self, cx: &App) -> SharedString {
        self.page.as_ref().map(|p| p.text.read(cx).value()).filter(|t| !t.trim().is_empty()).unwrap_or(EXAMPLE.into())
    }

    /// Shows a pop-up as if the user had written to themself.
    fn try_pop_up(&mut self, cx: &mut Context<Self>) {
        let from = self.myself();
        self.make_pop_up(Notification { rid: popups::TEST.into(), title: from.1.clone(), text: self.example(cx).to_string(), from: Some(from) }, cx);
    }

    pub(super) fn draw_settings(&self, page: &Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.theme();
        let (muted, border) = (t.muted_foreground, t.border);
        let title = |text: &'static str| div().text_xs().font_semibold().text_color(muted).child(text);
        let ((username, name), text, now) = (self.myself(), self.example(cx), banners::chosen(cx));
        let designs = banners::DESIGNS.map(|(key, label)| {
            let picture = div().relative().size_full()
                .child(avatars::person(&username, &name, 56. * SMALLER, cx))
                .child(img(looks::path(cx)).absolute().right(px(-2.)).bottom(px(-2.)).size(px(25. * SMALLER)));
            v_flex().id(SharedString::from(format!("design-{key}"))).role(Role::RadioButton).aria_label(label).gap_1().cursor_pointer()
                .child(div().p(px(2.)).border_2().rounded(px(6.)).border_color(if key == now { t.primary } else { t.transparent })
                    .child(banners::card(key, name.clone().into(), text.clone(), picture, SMALLER, cx)))
                .child(div().px_1().text_xs().text_color(if key == now { t.foreground } else { muted }).child(label))
                .on_click(cx.listener(move |_, _, _, cx| {
                    banners::choose(key, cx);
                    cx.notify();
                })).test_support()
        });
        let themes = self.themes.clone();
        div().absolute().inset_0().occlude().flex().items_center().justify_center().p_4().bg(hsla(0., 0., 0., 0.45)).child(
            v_flex().id("settings-page").max_h_full().overflow_y_scroll().p_5().gap_3().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(border).rounded_lg().shadow_lg()
                .on_mouse_down_out(cx.listener(|this, _, window, cx| if this.close_settings(cx) { this.focus_chat(window, cx); cx.notify(); }))
                .child(h_flex().justify_between().child(div().font_semibold().child("Settings"))
                    .child(Button::new("close-settings").ghost().xsmall().icon(IconName::Close).accessibility_label("Close the settings").on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx)))))
                .child(title("Notifications"))
                .child(h_flex().gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&page.text).small().aria_label("Message to test with")))
                    .child(Button::new("test-pop-up").small().primary().label("Test").on_click(cx.listener(|this, _, _, cx| this.try_pop_up(cx)))))
                .child(div().w(px((banners::WIDE * SMALLER + 8.) * 2. + 12.)).flex().flex_wrap().gap(px(12.)).children(designs))
                .child(div().h(px(1.)).flex_none().bg(border))
                .child(title("Chat list")).child(self.list_switches(cx))
                .child(div().h(px(1.)).flex_none().bg(border))
                .child(title("Messages")).child(self.preview_switch(cx))
                .child(div().h(px(1.)).flex_none().bg(border))
                .child(h_flex().justify_between().child(title("Theme and app icon"))
                    .child(Button::new("settings-theme").small().label("Choose…").on_click(cx.listener(move |this, _, window, cx| {
                        this.close_settings(cx);
                        themes.update(cx, |p, cx| p.open(window, cx));
                        cx.notify();
                    })))).test_support())
    }
}
