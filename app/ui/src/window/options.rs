//! The settings page: what the user is told about, how pop-ups look, with a button to try them, and how the window looks.

use super::*;
use crate::{banners, fonts};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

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
const VERSION: &str = concat!("Version ", env!("CARGO_PKG_VERSION"), ", build ", env!("BUILT_FROM"));
/// Set once the user has been told that several designs can be picked.
const EXPLAINED: &str = "pop_ups_explained";
/// Room for two pop-ups side by side, with the space around them.
const PART: f32 = (banners::WIDE * SMALLER + 8.) * 2. + 12. + 42.;

/// The part of the page that shows. The app remembers it until it is closed.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Told,
    PopUps,
    Look,
}

const TABS: [(Tab, &str, &str); 3] = [(Tab::Told, "tab-notifications", "Notifications"), (Tab::PopUps, "tab-pop-ups", "Pop-ups"), (Tab::Look, "tab-look", "Look")];

fn sign(tab: Tab) -> Icon {
    match tab {
        Tab::Told => icon("bell"),
        Tab::PopUps => icon("picture-in-picture-2"),
        Tab::Look => icon("palette"),
    }
}

pub(super) struct Page {
    text: Entity<InputState>,
    /// The words to be told about, and how they stood there before the user changed them.
    words: Entity<InputState>,
    were: SharedString,
    /// The text size, as a number.
    size: Entity<InputState>,
    scroll: ScrollHandle,
    /// Takes the keyboard from a field when the page is clicked beside it.
    beside: FocusHandle,
    /// The user was just asked to pick two designs, and is counted along.
    counting: bool,
    /// On "Made by DD". The third one sets off the fireworks.
    clicks: u8,
    _typing: [Subscription; 3],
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
            let size = cx.new(|cx| InputState::new(window, cx).default_value(zoom::saved(cx).to_string()));
            let size_typing = cx.subscribe_in(&size, window, |this, _, e: &InputEvent, window, cx| if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.take_size(0., window, cx);
            });
            self.page = Some(Page { text, words, were, size, scroll: ScrollHandle::new(), beside: cx.focus_handle(), counting: false, clicks: 0, _typing: [typing, words_typing, size_typing] });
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
        if let Some(size) = zoom::number(&page.size.read(cx).value()).filter(|s| *s != zoom::saved(cx)) {
            zoom::set(size, cx);
            self.remeasure(cx);
        }
        true
    }

    /// The text has the size in the field now, `by` sizes further. What is no number leaves it as it was.
    fn take_size(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.page.as_ref().map(|p| p.size.clone()) else { return };
        let before = zoom::saved(cx);
        let size = zoom::number(&field.read(cx).value()).unwrap_or(before) + by;
        if size != before {
            zoom::set(size, cx);
            self.remeasure(cx);
        }
        let now = zoom::saved(cx).to_string();
        field.update(cx, |f, cx| f.set_value(now, window, cx));
    }

    /// The size was changed with the keys, so the field follows.
    pub(super) fn show_size(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.page.as_ref().map(|p| p.size.clone()) else { return };
        let (window, now) = (self.window, zoom::saved(cx).to_string());
        cx.defer(move |cx| { window.update(cx, |_, window, cx| field.update(cx, |f, cx| f.set_value(now, window, cx))).ok(); });
    }

    fn text_size(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let now = zoom::saved(cx);
        let step = |id: &'static str, sign: IconName, name: &'static str, by: f32, end: f32, cx: &mut Context<Self>| Button::new(id).small().outline().icon(sign)
            .accessibility_label(name).disabled(now == end).on_click(cx.listener(move |this, _, window, cx| this.take_size(by, window, cx)));
        h_flex().justify_between().child(title("Text size", cx))
            .child(h_flex().gap_1()
                .child(step("text-smaller", IconName::Minus, "Smaller text", -1., zoom::SMALLEST, cx))
                .child(div().w(unit(52.)).child(Input::new(&page.size).id("text-size").small().aria_label("Text size")))
                .child(step("text-bigger", IconName::Plus, "Bigger text", 1., zoom::LARGEST, cx)))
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

    fn draw_look(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let themes = self.themes.clone();
        v_flex().gap_4()
            .child(v_flex().gap_1().child(title("Chat list", cx)).child(self.list_switches(cx)))
            .child(v_flex().gap_1().child(title("Messages", cx)).child(self.preview_switch(cx)))
            .child(self.text_size(page, cx))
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
        let explain = Settings::get(EXPLAINED, cx).is_none();
        let line = match picked.len() {
            1 if page.counting => "Pick two: 1 chosen".into(),
            1 => SharedString::from("Pick several and they take turns."),
            n => format!("{n} chosen. They take turns.").into(),
        };
        // The pop-ups here keep their size whatever the size of the text, and so does who is in them.
        let face = 56. * SMALLER * 16. / f32::from(t.font_size);
        let designs = banners::DESIGNS.map(|(key, label)| {
            let picture = div().relative().size_full()
                .child(avatars::person(&username, &name, face, cx))
                .child(img(looks::path(cx)).absolute().right(px(-2.)).bottom(px(-2.)).size(px(25. * SMALLER)));
            let on = picked.contains(&key);
            // Empty when it isn't picked, so that it shows that it can be. The card is dark in every theme.
            let mark = div().absolute().top(px(8.)).right(px(8.)).size(px(18.)).rounded_full().flex().items_center().justify_center()
                .border_2().map(|d| if on { d.bg(tick).border_color(white()).child(Icon::new(IconName::Check).size(px(12.)).text_color(on_tick)) } else { d.border_color(rgb(0x8a8a8a)) });
            v_flex().id(SharedString::from(format!("design-{key}"))).role(Role::CheckBox).aria_label(label)
                .aria_toggled(if on { Toggled::True } else { Toggled::False }).gap_1().when(!explain, |d| d.cursor_pointer())
                .child(div().relative().p(px(2.)).border_2().rounded(px(6.)).border_color(if on { t.primary } else { t.transparent })
                    .child(banners::card(key, name.clone().into(), text.clone(), picture, SMALLER, cx))
                    .child(mark))
                .child(div().px_1().text_xs().text_color(if on { t.foreground } else { muted }).child(label))
                .when(!explain, |d| d.on_click(cx.listener(move |_, _, _, cx| {
                    banners::toggle(key, cx);
                    cx.notify();
                }))).test_support()
        });
        v_flex().gap_3()
            .child(h_flex().gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(&page.text).small().aria_label("Message to test with")))
                .child(Button::new("test-pop-up").small().primary().label("Test").on_click(cx.listener(|this, _, _, cx| this.try_pop_up(cx)))))
            .child(div().id("pop-ups-line").role(Role::Label).aria_label(line.clone()).text_xs().text_color(muted).when(explain, |d| d.invisible()).child(line).test_support())
            .child(div().relative()
                .child(div().flex().flex_wrap().gap(px(12.)).when(explain, |d| d.opacity(0.3)).children(designs))
                .children(explain.then(|| self.explain_pop_ups(cx))))
    }

    /// Lies over the designs the first time, so that it is read before one is clicked.
    fn explain_pop_ups(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.theme();
        // Near the top, where it is in sight also when the page is too small for all of them.
        div().absolute().inset_0().occlude().flex().items_start().justify_center().pt_8().child(
            v_flex().id("pop-ups-intro").max_w(unit(340.)).p_4().gap_3().items_center().text_center().text_sm()
                .bg(t.popover).border_1().border_color(t.input).rounded_lg().shadow_lg()
                .child("You can pick several designs. They take turns.")
                .child(Button::new("pick-two").small().primary().label("Pick two").on_click(cx.listener(|this, _, _, cx| {
                    Settings::set(EXPLAINED, "yes", cx);
                    if let Some(page) = &mut this.page {
                        page.counting = true;
                    }
                    cx.notify();
                })))
                .test_support())
    }

    pub(super) fn draw_settings(&self, page: &Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let part = match self.tab {
            Tab::Told => self.draw_told(page, cx),
            Tab::PopUps => self.draw_pop_ups(page, cx),
            Tab::Look => self.draw_look(page, cx),
        };
        let t = cx.theme();
        let tabs = v_flex().w(unit(170.)).flex_none().p_2().gap_1().bg(t.sidebar).border_r_1().border_color(t.border).rounded_bl_lg().children(TABS.map(|(tab, id, name)| {
            let on = tab == self.tab;
            h_flex().id(id).role(Role::Tab).aria_label(name).aria_selected(on).h(unit(32.)).px_2().gap_2().rounded_md().text_sm().cursor_pointer()
                .when(on, |d| d.bg(t.list_active)).when(!on, |d| d.text_color(t.muted_foreground).hover(|d| d.bg(t.list_hover)))
                .child(sign(tab).size(unit(16.))).child(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    if let Some(page) = &this.page {
                        page.scroll.set_offset(Point::default());
                    }
                    cx.notify();
                })).test_support()
        })).child(div().flex_1()).child(v_flex().px_2().pb_1().text_xs().text_color(t.muted_foreground)
            .child(v_flex().id("version").role(Role::Label).aria_label(VERSION)
                .child(concat!("Version ", env!("CARGO_PKG_VERSION"))).when(!env!("BUILT_FROM").is_empty(), |d| d.child(concat!("Build ", env!("BUILT_FROM")))).test_support())
            .child(div().id("made-by").role(Role::Label).aria_label("Made by DD").child("Made by DD").on_click(cx.listener(|this, _, _, cx| if let Some(page) = &mut this.page {
                page.clicks += 1;
                if page.clicks == 3 {
                    page.clicks = 0;
                    this.fireworks.update(cx, |f, cx| f.start(cx));
                }
            })).test_support()));
        // Only this scrolls, and the bar is always there when there is more than fits.
        let content = div().relative().w(px(PART)).min_w_0().h_full()
            .child(div().id("settings-content").size_full().overflow_y_scroll().track_scroll(&page.scroll).p_5().child(part).test_support())
            .child(div().absolute().inset_0().child(Scrollbar::vertical(&page.scroll).mode(ScrollbarMode::Always)));
        div().absolute().inset_0().occlude().flex().items_center().justify_center().p_4().bg(hsla(0., 0., 0., 0.45)).child(
            // One height for every part, so that nothing jumps from one to the other.
            v_flex().id("settings-page").track_focus(&page.beside).max_w_full().h(px(700.)).max_h_full().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                // Not for a press on the title bar: minimising or moving the window leaves the page as it is.
                .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, window, cx| if e.position.y > px(titlebar::HIGH) && this.close_settings(cx) { this.focus_chat(window, cx); cx.notify(); }))
                .child(h_flex().flex_none().justify_between().px_5().py_3().border_b_1().border_color(t.border).child(div().font_semibold().child("Settings"))
                    .child(Button::new("close-settings").ghost().xsmall().icon(IconName::Close).accessibility_label("Close the settings").on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx)))))
                .child(h_flex().flex_1().min_h_0().items_stretch().child(tabs).child(content))
                .test_support())
    }
}

fn title(text: &'static str, cx: &App) -> Div {
    div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(text)
}
