//! The settings page: what the user is told about, how pop-ups look, with a button to try them, and how the window looks.

use super::*;
use crate::{banners, fonts};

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

/// The part of the page that shows. The app remembers it until it is closed.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Told,
    PopUps,
    Look,
}

const TABS: [(Tab, &str, &str); 3] = [(Tab::Told, "tab-notifications", "Notifications"), (Tab::PopUps, "tab-pop-ups", "Pop-ups"), (Tab::Look, "tab-look", "Look")];

pub(super) struct Page {
    text: Entity<InputState>,
    /// The words to be told about, and how they stood there before the user changed them.
    words: Entity<InputState>,
    were: SharedString,
    _typing: [Subscription; 2],
}

impl ChatWindow {
    /// Opens the page, or closes it.
    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_settings(cx) {
            self.focus_chat(window, cx);
        } else {
            let text = cx.new(|cx| InputState::new(window, cx).placeholder(EXAMPLE));
            self.focus.focus(window, cx);
            let typing = cx.subscribe(&text, |this, _, e: &InputEvent, cx| match e {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.try_pop_up(cx),
                _ => {}
            });
            let were = SharedString::from(self.words.join(", "));
            let words = cx.new(|cx| InputState::new(window, cx).placeholder("Words or phrases, with commas between").default_value(were.clone()));
            let words_typing = cx.subscribe(&words, |this, words, e: &InputEvent, cx| if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let typed = words.read(cx).value();
                this.save_words(&typed);
            });
            self.page = Some(Page { text, words, were, _typing: [typing, words_typing] });
            if !self.read_only {
                self.engine.send(Command::Preferences); // they may have been changed elsewhere
            }
        }
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.page.take() else { return false };
        self.remove_pop_up(popups::TEST, cx);
        let typed = page.words.read(cx).value();
        if typed != page.were {
            self.save_words(&typed);
        }
        true
    }

    /// Other words are known now. Those the user is typing stay.
    pub(super) fn show_words(&mut self, cx: &mut Context<Self>) {
        let new = SharedString::from(self.words.join(", "));
        let Some(page) = self.page.as_mut().filter(|p| p.were != new) else { return };
        let untouched = page.words.read(cx).value() == page.were;
        page.were = new.clone();
        if untouched {
            let (window, words) = (self.window, page.words.clone());
            cx.defer(move |cx| { window.update(cx, |_, window, cx| words.update(cx, |w, cx| w.set_value(new, window, cx))).ok(); });
        }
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

    /// What the user is told about.
    fn draw_told(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let small = |text: &'static str| div().text_xs().text_color(muted).child(text);
        v_flex().gap_4()
            .child(v_flex().gap_1().child(title("Tell me about", cx)).child(self.draw_preferences(cx))
                .child(small("For all chats. Right-click a chat to mute it, or to choose something else for it.")))
            .child(v_flex().gap_1().child(title("Highlighted words", cx))
                .child(Input::new(&page.words).small().disabled(self.read_only).aria_label("Highlighted words"))
                .child(small("You are told when someone writes one of these, and they are marked in messages.")))
            .child(small("Your server keeps all of this, so it also counts on your phone and in other apps."))
    }

    fn draw_look(&self, cx: &mut Context<Self>) -> Div {
        let themes = self.themes.clone();
        v_flex().gap_4()
            .child(v_flex().gap_1().child(title("Chat list", cx)).child(self.list_switches(cx)))
            .child(v_flex().gap_1().child(title("Messages", cx)).child(self.preview_switch(cx)))
            .child(v_flex().gap_2().child(title("Font", cx)).child(fonts::section(cx)))
            .child(h_flex().justify_between().child(title("Theme and app icon", cx))
                .child(Button::new("settings-theme").small().label("Choose…").on_click(cx.listener(move |this, _, window, cx| {
                    this.close_settings(cx);
                    themes.update(cx, |p, cx| p.open(window, cx));
                    cx.notify();
                }))))
    }

    fn draw_pop_ups(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let muted = t.muted_foreground;
        let ((username, name), text, picked) = (self.myself(), self.example(cx), banners::picked(cx));
        let (tick, on_tick) = (t.primary, t.primary_foreground);
        let designs = banners::DESIGNS.map(|(key, label)| {
            let picture = div().relative().size_full()
                .child(avatars::person(&username, &name, 56. * SMALLER, cx))
                .child(img(looks::path(cx)).absolute().right(px(-2.)).bottom(px(-2.)).size(px(25. * SMALLER)));
            let on = picked.contains(&key);
            let mark = div().absolute().top(px(8.)).right(px(8.)).size(px(18.)).rounded_full().flex().items_center().justify_center()
                .bg(tick).child(Icon::new(IconName::Check).size(px(12.)).text_color(on_tick));
            v_flex().id(SharedString::from(format!("design-{key}"))).role(Role::CheckBox).aria_label(label)
                .aria_toggled(if on { Toggled::True } else { Toggled::False }).gap_1().cursor_pointer()
                .child(div().relative().p(px(2.)).border_2().rounded(px(6.)).border_color(if on { t.primary } else { t.transparent })
                    .child(banners::card(key, name.clone().into(), text.clone(), picture, SMALLER, cx))
                    .children(on.then_some(mark)))
                .child(div().px_1().text_xs().text_color(if on { t.foreground } else { muted }).child(label))
                .on_click(cx.listener(move |_, _, _, cx| {
                    banners::toggle(key, cx);
                    cx.notify();
                })).test_support()
        });
        v_flex().gap_3()
            .child(h_flex().gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(&page.text).small().aria_label("Message to test with")))
                .child(Button::new("test-pop-up").small().primary().label("Test").on_click(cx.listener(|this, _, _, cx| this.try_pop_up(cx)))))
            .child(div().text_xs().text_color(muted).child("Pick several and they take turns."))
            .child(div().flex().flex_wrap().gap(px(12.)).children(designs))
    }

    pub(super) fn draw_settings(&self, page: &Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let part = match self.tab {
            Tab::Told => self.draw_told(page, cx),
            Tab::PopUps => self.draw_pop_ups(page, cx),
            Tab::Look => self.draw_look(cx),
        };
        let t = cx.theme();
        let tabs = h_flex().gap_4().border_b_1().border_color(t.border).children(TABS.map(|(tab, id, name)| {
            let on = tab == self.tab;
            div().id(id).role(Role::Tab).aria_label(name).aria_selected(on).pb_1().text_sm().cursor_pointer().border_b_2()
                .border_color(if on { t.primary } else { t.transparent }).text_color(if on { t.foreground } else { t.muted_foreground }).child(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                })).test_support()
        }));
        div().absolute().inset_0().occlude().flex().items_center().justify_center().p_4().bg(hsla(0., 0., 0., 0.45)).child(
            // As high as its highest part, so that it stays where it is from one to the other.
            v_flex().id("settings-page").w(px((banners::WIDE * SMALLER + 8.) * 2. + 12. + 42.)).h(px(540.)).max_h_full().overflow_y_scroll().p_5().gap_3().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                // Not for a press on the title bar: minimising or moving the window leaves the page as it is.
                .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, window, cx| if e.position.y > px(titlebar::HIGH) && this.close_settings(cx) { this.focus_chat(window, cx); cx.notify(); }))
                .child(h_flex().justify_between().child(div().font_semibold().child("Settings"))
                    .child(Button::new("close-settings").ghost().xsmall().icon(IconName::Close).accessibility_label("Close the settings").on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx)))))
                .child(tabs).child(part).test_support())
    }
}

fn title(text: &'static str, cx: &App) -> Div {
    div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(text)
}
