//! The list of everything that can be done, with its shortcuts: searched by name or by shortcut, and run from there.

use crate::icons::icon;
use crate::themes::{self, CancelThemes, FavouriteTheme, NextTheme, PickTheme, PreviousTheme};
use crate::window::{ByType, ChatAlerts, ClosePane, CloseSearch, DescribeChat, Down, FindInChat, FocusSearch, LeftGif, LeftPane, MarkUnread, Minimize, MuteChat, Newer, NextChat, NextResult, Older, PreviousChat, PreviousResult, RightGif, RightPane, self, ShowEmoji, ShowMembers, ShowSettings, Split, Take, Timing, ToggleList, UnreadFirst, Up};
use crate::zoom::{self, Bigger, NormalSize, Smaller, unit};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rocketoxide_core::store::fold;
use std::ops::Range;
use std::time::{Duration, Instant};

actions!(rocketoxide, [ShowActions, EditLast, WriteMessage, SendFile, HideChat, FavouriteChat, LogOut]);

/// Every key binding of the app. One made anywhere else would not be checked against the list below.
pub fn keys() -> Vec<KeyBinding> {
    let mut all = vec![KeyBinding::new("ctrl-shift-p", ShowActions, None)];
    all.extend(window::keys());
    all.extend(themes::keys());
    all.extend(zoom::keys());
    all
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(keys());
}

// ---- what is listed

struct Entry {
    group: &'static str,
    name: &'static str,
    /// Other words that find it.
    also: &'static str,
    /// Where its shortcut works, if not everywhere.
    place: &'static str,
    /// The shortcut shown is whatever is bound to this.
    bound: Box<dyn Action>,
    /// What choosing it does.
    run: Box<dyn Action>,
    /// Left out in read-only mode.
    writes: bool,
}

fn entry(group: &'static str, name: &'static str, action: impl Action + Clone) -> Entry {
    Entry { group, name, also: "", place: "", bound: Box::new(action.clone()), run: Box::new(action), writes: false }
}

impl Entry {
    fn also(mut self, words: &'static str) -> Self {
        self.also = words;
        self
    }

    fn at(mut self, place: &'static str) -> Self {
        self.place = place;
        self
    }

    /// For a key that only makes sense in its place: what choosing the line does instead.
    fn does(mut self, action: impl Action) -> Self {
        self.run = Box::new(action);
        self
    }

    fn writes(mut self) -> Self {
        self.writes = true;
        self
    }
}

/// A new action is one line here, under its group. Its key goes where the others of its part are bound, not here.
fn table() -> Vec<Entry> {
    let (send, new_line) = (Enter { secondary: false, shift: false }, Enter { secondary: false, shift: true });
    let aside = new_line.clone();
    vec![
        entry("Chats", "Search chats and messages", FocusSearch).also("find"),
        entry("Chats", "Previous chat", PreviousChat),
        entry("Chats", "Next chat", NextChat),
        entry("Chats", "Mark this chat as unread", MarkUnread).writes(),
        entry("Chats", "Add this chat to the favourites, or remove it", FavouriteChat).also("star favorite pin").writes(),
        entry("Chats", "Hide this chat", HideChat).also("remove close").writes(),
        entry("Chats", "Mute this chat, or unmute it", MuteChat).also("notifications silence quiet bell").writes(),
        entry("Chats", "Notifications of this chat", ChatAlerts).also("alerts mentions sound phone email bell").writes(),
        entry("Chats", "Topic and announcement", DescribeChat).also("about subject header channel group team"),
        entry("Chats", "Search in this chat", FindInChat).also("find messages"),
        entry("Chats", "Show or hide who is in this chat", ShowMembers).also("members people users list group channel team"),
        entry("Chats", "Previous search result", PreviousResult).at("in search").does(FocusSearch),
        entry("Chats", "Next search result", NextResult).at("in search").does(FocusSearch),
        entry("Two chats", "Open another chat beside this one", Split).also("split screen side vertical second"),
        entry("Two chats", "Open the search result beside this chat", aside).at("in search").does(FocusSearch).also("split screen side"),
        entry("Two chats", "Go to the chat on the left", LeftPane).also("split side switch focus"),
        entry("Two chats", "Go to the chat on the right", RightPane).also("split side switch focus"),
        entry("Two chats", "Close this side", ClosePane).also("split screen remove"),
        entry("Messages", "Newer message found", Newer).at("in the search of a chat").does(FindInChat),
        entry("Messages", "Older message found", Older).at("in the search of a chat").does(FindInChat),
        entry("Messages", "Edit your last message, or the one before", Up).at("at the start of a message box").does(EditLast).also("change correct previous").writes(),
        entry("Messages", "Edit the message after it", Down).at("at the end of one you edit").does(EditLast).also("change correct next").writes(),
        entry("Messages", "Send a file", SendFile).also("attach upload picture").writes(),
        entry("Writing", "Choose an emoji", ShowEmoji).also("smiley picker selector reaction").writes(),
        entry("Writing", "Send the message", send).at("in a message box").does(WriteMessage).writes(),
        entry("Writing", "New line", new_line).at("in a message box").does(WriteMessage).writes(),
        entry("Writing", "Complete a name or an emoji", Take).at("after @ or : and some letters").does(WriteMessage).also("mention smiley").writes(),
        entry("Writing", "Previous suggestion", Up).at("in the list of names or emoji").does(WriteMessage).writes(),
        entry("Writing", "Next suggestion", Down).at("in the list of names or emoji").does(WriteMessage).writes(),
        entry("Writing", "Previous GIF", LeftGif).at("among those of /giphy").does(WriteMessage).also("giphy").writes(),
        entry("Writing", "Next GIF", RightGif).at("among those of /giphy").does(WriteMessage).also("giphy").writes(),
        entry("Window", "Show or hide the chat list", ToggleList).also("sidebar side bar panel toggle"),
        entry("Window", "Unread chats at the top, or in their place", UnreadFirst).also("chat list sort order filter arrange"),
        entry("Window", "Group the chats by type, or show them in one list", ByType).also("chat list sort order filter arrange teams channels recent"),
        entry("Window", "Settings", ShowSettings).also("options preferences notifications pop-ups pop ups design test"),
        entry("Window", "Minimise the window", Minimize).also("minimize hide taskbar"),
        entry("Window", "Show the shortcuts", ShowActions).also("help keys actions"),
        entry("Window", "Bigger text", Bigger).also("font size zoom in increase larger"),
        entry("Window", "Smaller text", Smaller).also("font size zoom out decrease"),
        entry("Window", "Normal text size", NormalSize).also("font zoom reset default"),
        entry("Window", "Choose a theme", PickTheme).also("colour color dark light appearance"),
        entry("Window", "Choose the app icon", PickTheme).also("logo picture taskbar appearance"),
        entry("Window", "Previous theme", PreviousTheme).at("in the theme list").does(PickTheme),
        entry("Window", "Next theme", NextTheme).at("in the theme list").does(PickTheme),
        entry("Window", "Mark a theme as favourite", FavouriteTheme).at("in the theme list").does(PickTheme).also("star favorite"),
        entry("Window", "Close the theme list", CancelThemes).at("in the theme list").does(PickTheme),
        entry("Window", "Close, or stop quoting or editing", CloseSearch).also("escape cancel back"),
        entry("Window", "Log out", LogOut).also("sign out"),
    ]
}

/// The shortcuts of an action as they are written on screen, such as "Ctrl+K".
fn shortcuts(keymap: &Keymap, action: &dyn Action) -> Vec<SharedString> {
    let mut all: Vec<SharedString> = Vec::new();
    for key in keymap.bindings_for_action(action).filter_map(|b| b.keystrokes().first()) {
        let shown = SharedString::from(Kbd::format(&Keystroke { modifiers: *key.modifiers(), key: key.key().into(), key_char: None }));
        if !all.contains(&shown) {
            all.push(shown);
        }
    }
    all
}

// ---- finding

/// The keys of what was typed, if it reads as a shortcut: "ctrl f", "Ctrl+F" and "CTRL - F" are the same.
fn as_keys(typed: &str) -> Option<Vec<String>> {
    let parts: Vec<String> = typed.to_lowercase().split(|c: char| c.is_whitespace() || c == '+' || c == '-').filter(|p| !p.is_empty())
        .map(|p| match p { "control" => "ctrl", "escape" => "esc", "return" => "enter", p => p }.to_owned()).collect();
    // Anything else, a single letter for one, is meant as a name.
    matches!(parts.first()?.as_str(), "ctrl" | "alt" | "shift" | "esc" | "enter" | "tab" | "up" | "down").then_some(parts)
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Fit {
    /// The typed shortcut itself.
    Exact,
    /// Begins that way, or has every typed word in its name.
    Partly,
}

fn fits(typed: &str, name: &str, also: &str, shortcuts: &[SharedString]) -> Option<Fit> {
    let keys = as_keys(typed);
    let by_key = shortcuts.iter().filter_map(|s| {
        let has: Vec<String> = s.to_lowercase().split('+').map(str::to_owned).collect();
        let (last, before) = keys.as_ref()?.split_last()?;
        let begins = has.len() > before.len() && has[..before.len()] == *before && has[before.len()].starts_with(last.as_str());
        begins.then(|| if has.len() == before.len() + 1 && has[before.len()] == *last { Fit::Exact } else { Fit::Partly })
    }).min();
    let words = fold(&format!("{name} {also}"));
    by_key.or_else(|| fold(typed).split_whitespace().all(|w| words.contains(w)).then_some(Fit::Partly))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Line {
    Title(&'static str),
    /// Its place in the table.
    Action(usize),
}

/// Under titles while nothing is typed. Otherwise what fits, an exact shortcut first.
fn lines(typed: &str, table: &[Entry], keys: &[Vec<SharedString>], read_only: bool) -> Vec<Line> {
    let possible = table.iter().enumerate().filter(|(_, e)| !(read_only && e.writes));
    if typed.trim().is_empty() {
        let mut out: Vec<Line> = Vec::new();
        let mut group = "";
        for (i, e) in possible {
            if e.group != group {
                group = e.group;
                out.push(Line::Title(group));
            }
            out.push(Line::Action(i));
        }
        return out;
    }
    let mut found: Vec<(Fit, usize)> = possible.filter_map(|(i, e)| Some((fits(typed.trim(), e.name, e.also, &keys[i])?, i))).collect();
    found.sort();
    found.into_iter().map(|(_, i)| Line::Action(i)).collect()
}

/// While the list is open these still edit the typed text, so they don't go into it as a shortcut.
fn edits_text(key: &Keystroke) -> bool {
    let m = key.modifiers;
    !m.alt && !m.platform && (m.control && matches!(key.key.as_str(), "a" | "c" | "v" | "x" | "y" | "z")
        || matches!(key.key.as_str(), "left" | "right" | "up" | "down" | "home" | "end" | "backspace" | "delete"))
}

// ---- the list

struct Open {
    /// The shortcuts of each entry of the table, read from the key bindings when the list opened.
    keys: Vec<Vec<SharedString>>,
    shown: Vec<Line>,
    /// The line the keys have reached.
    chosen: usize,
    read_only: bool,
    focus_before: Option<FocusHandle>,
}

/// Draws nothing until it is opened, and then lies over the whole window.
pub struct List {
    table: Vec<Entry>,
    open: Option<Open>,
    filter: Entity<InputState>,
    scroll: UniformListScrollHandle,
    /// Taken by the window, which knows when the picture is finished.
    pub timing: Option<Timing>,
    _subscriptions: [Subscription; 3],
}

const LINE: f32 = 30.;

impl List {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Type a name or a shortcut"));
        let typed = cx.subscribe_in(&filter, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::Change => this.narrow(Instant::now(), cx),
            InputEvent::PressEnter { shift: false, .. } => this.run(window, cx),
            _ => {}
        });
        // The keyboard went elsewhere.
        let left = cx.on_blur(&filter.focus_handle(cx), window, |this, window, cx| {
            if window.is_window_active() && this.open.take().is_some() {
                cx.notify();
            }
        });
        // Before any binding, so that a shortcut can be asked about without being run.
        let me = cx.weak_entity();
        let pressed = cx.intercept_keystrokes(move |e, window, cx| {
            me.update(cx, |this, cx| this.pressed(&e.keystroke, window, cx)).ok();
        });
        Self { table: table(), open: None, filter, scroll: UniformListScrollHandle::new(), timing: None, _subscriptions: [typed, left, pressed] }
    }

    pub fn toggle(&mut self, read_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_some() {
            return self.close(window, cx);
        }
        let started = Instant::now();
        let keys: Vec<_> = {
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            self.table.iter().map(|e| shortcuts(&keymap, &*e.bound)).collect()
        };
        let shown = lines("", &self.table, &keys, read_only);
        self.open = Some(Open { keys, chosen: first(&shown), shown, read_only, focus_before: window.focused(cx) });
        self.filter.update(cx, |f, cx| {
            f.set_value("", window, cx);
            f.focus(window, cx);
        });
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.timing = Some(Timing { what: "actions-open", started, database: Duration::ZERO, work: started.elapsed() });
        cx.notify();
    }

    fn narrow(&mut self, started: Instant, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        open.shown = lines(&self.filter.read(cx).value(), &self.table, &open.keys, open.read_only);
        open.chosen = first(&open.shown);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.timing = Some(Timing { what: "actions-type", started, database: Duration::ZERO, work: started.elapsed() });
        cx.notify();
    }

    fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.filter.update(cx, |f, cx| f.set_value(text, window, cx));
        self.narrow(started, cx);
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let mut next = open.chosen;
        while let Some(line) = next.checked_add_signed(by).and_then(|i| { next = i; open.shown.get(i) }) {
            if matches!(line, Line::Action(_)) {
                open.chosen = next;
                // At the first action its title comes into view too.
                self.scroll.scroll_to_item(if first(&open.shown) == next { 0 } else { next }, ScrollStrategy::Center);
                return cx.notify();
            }
        }
    }

    fn pressed(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() || !self.filter.focus_handle(cx).is_focused(window) {
            return;
        }
        let m = key.modifiers;
        if !(m.control || m.alt || m.shift || m.platform) {
            match key.key.as_str() {
                "escape" if self.filter.read(cx).value().is_empty() => self.close(window, cx),
                "escape" => self.set_text(String::new(), window, cx),
                "up" => self.step(-1, cx),
                "down" => self.step(1, cx),
                "tab" => self.set_text(Kbd::format(key), window, cx),
                _ => return,
            }
            return cx.stop_propagation();
        }
        let closes = cx.key_bindings().borrow().bindings_for_action(&ShowActions).any(|b| b.match_keystrokes(std::slice::from_ref(key)) == Some(false));
        // Shift alone types capitals. AltGr, which Windows reports as Ctrl+Alt, types characters.
        let typing = !(m.control || m.alt || m.platform) && key.key != "enter" && key.key != "tab"
            || m.control && m.alt && key.key_char.as_ref().is_some_and(|c| !c.chars().any(char::is_control));
        if closes || typing || edits_text(key) || m.alt && key.key == "f4" {
            return;
        }
        self.set_text(Kbd::format(key), window, cx);
        cx.stop_propagation();
    }

    /// Closes first, so that the action goes to whatever had the keyboard before.
    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let Some(Line::Action(i)) = open.shown.get(open.chosen).copied() else { return };
        self.close(window, cx);
        window.dispatch_action(self.table[i].run.boxed_clone(), cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.open.take().and_then(|o| o.focus_before) {
            Some(before) => before.focus(window, cx),
            None => window.blur(cx),
        }
        cx.notify();
    }

    fn draw_line(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let Some((open, line)) = self.open.as_ref().and_then(|o| Some((o, *o.shown.get(i)?))) else { return div().into_any_element() };
        let n = match line {
            Line::Action(n) => n,
            Line::Title(title) => return div().relative().h(unit(LINE)).w_full().px_4().flex().items_end().pb_1()
                .when(i > 0, |d| d.child(div().absolute().top(px(5.)).left_2().right_2().h(px(1.)).bg(t.border)))
                .child(div().text_xs().font_semibold().text_color(t.muted_foreground).child(title)).into_any_element(),
        };
        let e = &self.table[n];
        let cap = |key: &str| div().h(unit(18.)).min_w(unit(20.)).px_1().flex().items_center().justify_center().rounded_sm()
            .border_1().border_color(t.border).bg(t.background).text_xs().child(key.to_owned());
        let slug: String = e.name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        let row = h_flex().id(SharedString::from(format!("action-{slug}"))).role(Role::Button).aria_label(e.name)
            .h(unit(LINE)).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
            .when(i == open.chosen, |d| d.bg(t.list_active)).when(i != open.chosen, |d| d.hover(|d| d.bg(t.list_hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(open) = &mut this.open {
                    open.chosen = i;
                }
                this.run(window, cx);
            }))
            .child(h_flex().flex_1().min_w_0().gap_2().overflow_hidden()
                .child(div().flex_none().child(e.name))
                .child(div().min_w_0().truncate().text_xs().text_color(t.muted_foreground).child(e.place)))
            .children(open.keys[n].iter().map(|s| h_flex().flex_none().gap_0p5().children(s.split('+').map(cap))));
        div().w_full().px_2().child(row.test_support()).into_any_element()
    }
}

fn first(shown: &[Line]) -> usize {
    shown.iter().position(|l| matches!(l, Line::Action(_))).unwrap_or(0)
}

impl Render for List {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = &self.open else { return div().absolute() };
        let t = cx.theme();
        // The same height whatever is typed, so that the box stays where it is.
        let all = lines("", &self.table, &open.keys, open.read_only).len();
        let height = (all as f32 * LINE * zoom::scale(window)).min(f32::from(window.viewport_size().height) - 180. * zoom::scale(window)).max(LINE);
        let list = if open.shown.is_empty() {
            div().id("no-action").h(px(height)).px_4().py_2().text_sm().text_color(t.muted_foreground).child("No action matches").test_support().into_any_element()
        } else {
            uniform_list("actions", open.shown.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.draw_line(i, cx)).collect::<Vec<_>>()))
                .track_scroll(&self.scroll).h(px(height)).into_any_element()
        };
        let panel = v_flex().id("shortcut-list").w(unit(520.)).py_2().gap_1().rounded_lg().border_1().border_color(t.input).shadow_lg()
            .bg(t.sidebar).text_color(t.foreground).occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(div().px_2().child(Input::new(&self.filter).id("action-filter").small().aria_label("Search actions")))
            .child(list)
            .child(div().px_4().text_xs().text_color(t.muted_foreground).child("Enter: do it   Esc: close   Or press a shortcut to see what it does"));
        div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().occlude().child(panel.test_support())
    }
}

pub fn button(words: bool) -> Button {
    Button::new("shortcuts").ghost().xsmall().icon(icon("keyboard")).accessibility_label("Shortcuts")
        .when(words, |b| b.label("Shortcuts"))
        .tooltip_with_action(if words { "Everything you can do" } else { "Shortcuts: everything you can do" }, &ShowActions, None)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowActions), cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    fn keymap() -> Keymap {
        let mut map = Keymap::default();
        // The toolkit binds these two itself.
        map.add_bindings([KeyBinding::new("enter", Enter { secondary: false, shift: false }, Some("Input")), KeyBinding::new("shift-enter", Enter { secondary: false, shift: true }, Some("Input"))]);
        map.add_bindings(keys());
        map
    }

    fn found(typed: &str, read_only: bool) -> Vec<&'static str> {
        let (table, map) = (table(), keymap());
        let keys: Vec<_> = table.iter().map(|e| shortcuts(&map, &*e.bound)).collect();
        lines(typed, &table, &keys, read_only).into_iter().filter_map(|l| match l { Line::Action(i) => Some(table[i].name), Line::Title(_) => None }).collect()
    }

    #[test]
    fn every_binding_is_listed() {
        let table = table();
        let missing: Vec<_> = keys().iter().filter(|b| !table.iter().any(|e| e.bound.partial_eq(b.action()))).map(|b| b.action().name()).collect();
        assert!(missing.is_empty(), "add a line to the table for {missing:?}");
    }

    #[test]
    fn names_and_other_words_find_actions() {
        assert_eq!(found("choose a theme", false), ["Choose a theme"]);
        assert_eq!(found("  THEME choose ", false), ["Choose a theme"], "any order, any case");
        assert_eq!(found("star", false), ["Add this chat to the favourites, or remove it", "Mark a theme as favourite"]);
        assert!(!found("star", true).contains(&"Add this chat to the favourites, or remove it"));
        assert_eq!(found("colour", false), ["Choose a theme"]);
        assert_eq!(found("unread", false), ["Mark this chat as unread", "Unread chats at the top, or in their place"]);
        assert!(found("theme nothing", false).is_empty(), "every word has to fit");
        assert!(found("mark unread", true).is_empty() && found("send", true).is_empty(), "nothing that writes in read-only mode");
        assert!(found("log out", true) == ["Log out"]);
    }

    #[test]
    fn a_shortcut_can_be_spelled_in_many_ways() {
        let ctrl_f = ["Search in this chat", "Mark a theme as favourite"];
        for typed in ["ctrl f", "Ctrl+F", "ctrl + f", "CTRL-F", "control f", " ctrl+f "] {
            assert_eq!(found(typed, false), ctrl_f, "{typed}");
        }
        assert_eq!(found("shift+enter", false), ["Open the search result beside this chat", "New line"]);
        assert_eq!(found("alt up", false), ["Previous chat"]);
        let all_ctrl = ["Search chats and messages", "Hide this chat", "Search in this chat", "Show or hide who is in this chat", "Open another chat beside this one", "Close this side", "Choose an emoji", "Show or hide the chat list", "Settings", "Minimise the window", "Show the shortcuts", "Bigger text", "Smaller text", "Normal text size", "Choose a theme", "Choose the app icon", "Mark a theme as favourite"];
        assert_eq!(found("ctrl", false), all_ctrl);
        assert_eq!(found("Ctrl+", false), all_ctrl);
        assert_eq!(found("alt+", false), ["Previous chat", "Next chat", "Mark this chat as unread", "Go to the chat on the left", "Go to the chat on the right"]);
        assert_eq!(found("ctrl \\", false), ["Open another chat beside this one"]);
        assert_eq!(found("split", false).len(), 5);
        assert_eq!(found("ctrl+sh", false), ["Show the shortcuts"], "half a key");
        assert_eq!(found("esc", false), ["Close the theme list", "Close, or stop quoting or editing"]);
        assert!(found("ctrl q", false).is_empty());
        assert_eq!(as_keys("s"), None, "a letter alone is part of a name");
        assert_eq!(fits("ctrl s", "", "", &["Ctrl+S".into()]), Some(Fit::Exact));
        assert_eq!(fits("ctrl s", "", "", &["Ctrl+Shift+P".into()]), Some(Fit::Partly), "after the exact one");
    }

    #[test]
    fn the_shortcuts_come_from_the_bindings() {
        let map = keymap();
        assert_eq!(shortcuts(&map, &FocusSearch), ["Ctrl+K"]);
        assert_eq!(shortcuts(&map, &Take), ["Enter", "Tab"]);
        assert!(shortcuts(&map, &SendFile).is_empty());
        for e in table() {
            let none = ["Send a file", "Add this chat to the favourites, or remove it", "Mute this chat, or unmute it", "Notifications of this chat", "Unread chats at the top, or in their place", "Group the chats by type, or show them in one list", "Topic and announcement", "Log out"];
            assert!(!shortcuts(&map, &*e.bound).is_empty() || none.contains(&e.name), "{} has lost its shortcut", e.name);
        }
    }

    #[test]
    fn keys_for_editing_text_keep_working() {
        let edits = |k: &'static str| edits_text(&Keystroke::parse(k).unwrap());
        assert!(edits("ctrl-a") && edits("ctrl-v") && edits("ctrl-backspace") && edits("shift-left"));
        assert!(!edits("ctrl-f") && !edits("alt-up") && !edits("shift-enter") && !edits("ctrl-t"));
    }
}
