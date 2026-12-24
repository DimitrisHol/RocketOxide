//! The selector for emoji, to write with or to react with.

use super::*;
use gpui_kit::component::input::{MoveDown, MoveLeft, MoveRight, MoveUp, TextareaState};
use gpui_kit::component::scroll::Scrollbar;
use rocketoxide_core::emoji::{self, Emoji};

actions!(rocketoxide, [ShowEmoji]);

pub fn keys() -> [KeyBinding; 1] {
    [KeyBinding::new("ctrl-e", ShowEmoji, None)]
}

pub struct Picker {
    to: To,
    input: Entity<InputState>,
    shown: Grid,
    /// The one that Enter takes, by its place among the cells.
    marked: usize,
    scroll: VirtualListScrollHandle,
    often: Vec<&'static Emoji>,
    _subscriptions: [Subscription; 2],
}

enum To {
    /// A reaction to this message, chosen where the user asked for it.
    React { id: String, at: Point<Pixels> },
    /// Into this text, above the button beside it.
    Write(Entity<TextareaState>),
}

const PER_ROW: usize = 9;
const CELL: f32 = 36.;
const TITLE: f32 = 28.;
/// Ends in the middle of a row, which shows that there is more below.
const HEIGHT: f32 = 290.;
/// What the window needs for everything around the emoji.
const AROUND_THEM: f32 = 260.;
/// The setting that counts what was picked.
const USED: &str = "emoji_used";
/// For "Often used" and then for each of the groups.
const TABS: [&str; 9] = ["clock", "smile", "paw-print", "utensils", "volleyball", "car", "lightbulb", "shapes", "flag"];

/// The emoji in rows, under their titles.
#[derive(Default)]
struct Grid {
    cells: Vec<&'static Emoji>,
    rows: Vec<Line>,
}

enum Line {
    Title(&'static str),
    Cells(Range<usize>),
}

impl Grid {
    /// What was found has no title.
    fn add(&mut self, title: Option<&'static str>, emoji: impl IntoIterator<Item = &'static Emoji>) {
        self.rows.extend(title.map(Line::Title));
        let from = self.cells.len();
        self.cells.extend(emoji);
        self.rows.extend((from..self.cells.len()).step_by(PER_ROW).map(|i| Line::Cells(i..self.cells.len().min(i + PER_ROW))));
    }

    fn new(typed: &str, often: &[&'static Emoji]) -> Self {
        let mut grid = Self::default();
        if typed.trim().is_empty() {
            grid.add(Some("Often used"), often.iter().copied());
            for (group, title) in emoji::GROUPS.into_iter().enumerate() {
                grid.add(Some(title), emoji::all().iter().filter(|e| e.group == group && !e.new));
            }
        } else {
            grid.add(None, emoji::search(typed).into_iter().filter(|e| !e.new));
        }
        grid
    }

    fn row_of(&self, cell: usize) -> usize {
        self.rows.iter().position(|r| matches!(r, Line::Cells(c) if c.contains(&cell))).unwrap_or(0)
    }

    /// Where an arrow key leads: along all of them, or to the same column of the row above or below.
    fn step(&self, from: usize, across: isize, down: isize) -> usize {
        if down == 0 {
            return from.saturating_add_signed(across).min(self.cells.len().saturating_sub(1));
        }
        let row = self.row_of(from);
        let Some(Line::Cells(now)) = self.rows.get(row) else { return from };
        let cells = |r: &Line| match r { Line::Cells(c) => Some(c.clone()), Line::Title(_) => None };
        let next = if down < 0 { self.rows[..row].iter().rev().find_map(cells) } else { self.rows[row + 1..].iter().find_map(cells) };
        next.map_or(from, |next| (next.start + (from - now.start)).min(next.end - 1))
    }

    fn height(row: &Line) -> f32 {
        match row { Line::Title(_) => TITLE, Line::Cells(_) => CELL }
    }

    /// Where each title begins.
    fn titles(&self) -> Vec<(usize, f32)> {
        let mut top = 0.;
        self.rows.iter().enumerate().filter_map(|(i, r)| {
            let at = top;
            top += Self::height(r);
            matches!(r, Line::Title(_)).then_some((i, at))
        }).collect()
    }
}

impl ChatWindow {
    /// To react to a message.
    pub(super) fn pick(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_picker(To::React { id, at: window.mouse_position() }, window, cx);
    }

    fn open_picker(&mut self, to: To, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find an emoji"));
        input.update(cx, |i, cx| i.focus(window, cx));
        let typed = cx.subscribe_in(&input, window, |this, i, e: &InputEvent, window, cx| match e {
            InputEvent::Change => if let Some(p) = &mut this.picker {
                p.shown = Grid::new(&i.read(cx).value(), &p.often);
                p.marked = 0;
                p.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            },
            InputEvent::PressEnter { shift, .. } => if let Some(e) = this.picker.as_ref().and_then(|p| p.shown.cells.get(p.marked)) {
                this.picked(e.name, *shift, window, cx);
            },
            _ => {}
        });
        // The keyboard went elsewhere.
        let left = cx.on_blur(&input.focus_handle(cx), window, |this, window, cx| if window.is_window_active() {
            this.picker = None;
            cx.notify();
        });
        let often = emoji::often(Settings::get(USED, cx).unwrap_or_default());
        self.picker = Some(Picker { to, input, shown: Grid::new("", &often), marked: 0, scroll: VirtualListScrollHandle::new(), often, _subscriptions: [typed, left] });
        cx.notify();
    }

    /// The button beside a message box, or its shortcut: opens the selector for that box, or closes it.
    pub(super) fn write_emoji(&mut self, text: Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) {
        // Its place is where its button was drawn, so a box that isn't on screen gets none.
        if self.read_only || !self.smileys.borrow().contains_key(&text.entity_id()) {
            return;
        }
        self.here_mut().names = None;
        self.open_picker(To::Write(text), window, cx);
    }

    pub(super) fn toggle_emoji(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Not from under something that lies over the chat.
        let covered = self.searching || self.page.is_some() || self.viewing.is_some() || self.deleting.is_some() || self.forwarding.is_some() || self.about.is_some() || self.alerting.is_some() || self.leaving_role.is_some();
        if self.close_picker(window, cx) || covered {
            return;
        }
        let p = self.here();
        let thread = p.thread.as_ref().filter(|t| t.composer.focus_handle(cx).is_focused(window) || !self.beside(window));
        let text = match thread {
            Some(t) => t.composer.clone(),
            None if p.open.is_some() && (!p.has_panel() || self.beside(window)) => p.composer.clone(),
            None => return,
        };
        self.write_emoji(text, window, cx);
    }

    /// Is it open for this box.
    pub(super) fn picking_for(&self, text: EntityId) -> bool {
        self.picker.as_ref().is_some_and(|p| matches!(&p.to, To::Write(t) if t.entity_id() == text))
    }

    /// Closes it, and gives the keyboard back to where it came from. The cursor there hasn't moved.
    pub(super) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.picker.take() else { return false };
        match p.to {
            To::Write(text) => text.update(cx, |t, cx| t.focus(window, cx)),
            To::React { .. } => self.focus_chat(window, cx),
        }
        cx.notify();
        true
    }

    /// Counts it for "Often used".
    pub(super) fn count_emoji(name: &str, cx: &mut App) {
        let used = emoji::pick(Settings::get(USED, cx).unwrap_or_default(), name);
        Settings::set(USED, &used, cx);
    }

    fn picked(&mut self, name: &str, stay: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.picker else { return };
        Self::count_emoji(name, cx);
        match &p.to {
            To::React { id, .. } => self.engine.send(Command::React { id: id.clone(), emoji: format!(":{name}:"), on: true }),
            To::Write(text) => {
                text.clone().update(cx, |t, cx| {
                    let (before, next) = (t.value()[..t.selected_range().start].chars().next_back(), t.value()[t.selected_range().end..].chars().next());
                    // Without a space on both sides it stays a word between colons.
                    let space = |c: Option<char>, end| if c.map_or(end, |c| !c.is_whitespace()) { " " } else { "" };
                    t.replace(format!("{}:{name}:{}", space(before, false), space(next, true)), window, cx);
                    // Past the space that was there, so that the next one doesn't stick to this one.
                    if next == Some(' ') {
                        let at = t.cursor() + 1;
                        t.set_selected_range(at..at, cx);
                    }
                });
                if stay {
                    return cx.notify();
                }
            }
        }
        self.close_picker(window, cx);
    }

    fn mark(&mut self, across: isize, down: isize, cx: &mut Context<Self>) {
        cx.stop_propagation(); // or the cursor in the search field moves too
        let Some(p) = &mut self.picker else { return };
        p.marked = p.shown.step(p.marked, across, down);
        let row = p.shown.row_of(p.marked);
        // Going up, its title comes into view with it.
        let titled = down < 0 && row > 0 && matches!(p.shown.rows[row - 1], Line::Title(_));
        p.scroll.scroll_to_item(if titled { row - 1 } else { row }, ScrollStrategy::Top);
        cx.notify();
    }

    fn to_group(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.picker else { return };
        if !p.input.read(cx).value().is_empty() {
            p.input.update(cx, |i, cx| i.set_value("", window, cx));
            p.shown = Grid::new("", &p.often);
        }
        let Some((row, top)) = p.shown.titles().get(tab).copied() else { return };
        if let Some(Line::Cells(cells)) = p.shown.rows.get(row + 1) {
            p.marked = cells.start;
        }
        p.scroll.set_offset(point(px(0.), px(-top * zoom::scale(window))));
        cx.notify();
    }

    fn emoji_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = &self.picker else { return vec![] };
        let t = cx.theme();
        let (marked, muted) = (t.list_active, t.muted_foreground);
        range.filter_map(|r| Some(match p.shown.rows.get(r)? {
            Line::Title(title) => div().h(unit(TITLE)).w_full().px_1().pb_1().flex().items_end().text_xs().font_semibold().text_color(muted).child(*title).into_any_element(),
            Line::Cells(cells) => h_flex().id(("emoji-row", r)).h(unit(CELL)).w_full().children(cells.clone().map(|i| {
                let e = p.shown.cells[i];
                div().id(e.name).size(unit(CELL)).flex_none().flex().items_center().justify_center().rounded_md().text_xl().cursor_pointer()
                    .when(i == p.marked, |d| d.bg(marked))
                    .child(e.shown).test_support()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| if let Some(p) = this.picker.as_mut().filter(|p| p.marked != i) {
                        p.marked = i;
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, click: &ClickEvent, window, cx| this.picked(e.name, click.modifiers().shift, window, cx)))
            })).into_any_element(),
        })).collect()
    }

    pub(super) fn draw_picker(&self, p: &Picker, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = zoom::scale(window);
        let t = cx.theme();
        let (muted, faint, ink) = (t.muted, t.muted_foreground, t.foreground);
        let height = unit(HEIGHT.min(f32::from(window.viewport_size().height) / scale - AROUND_THEM).max(TITLE + 2. * CELL));
        let (at, corner) = match &p.to {
            To::React { at, .. } => (*at, Anchor::TopRight),
            To::Write(text) => (self.smileys.borrow().get(&text.entity_id()).map(|b| point(b.right(), b.top())).unwrap_or_default(), Anchor::BottomRight),
        };
        // The title that is at the top, or has passed it.
        let top = -f32::from(p.scroll.offset().y) / scale + 1.;
        let here = p.input.read(cx).value().is_empty().then(|| p.shown.titles().iter().rposition(|(_, at)| *at <= top)).flatten();
        let tabs = h_flex().w_full().children(TABS.iter().enumerate().map(|(i, name)| {
            let title = if i == 0 { "Often used" } else { emoji::GROUPS[i - 1] };
            div().id(SharedString::from(format!("emoji-tab-{i}"))).role(Role::Button).aria_label(title).flex_1().h(unit(28.)).flex().items_center().justify_center().rounded_md().cursor_pointer()
                .text_color(if here == Some(i) { ink } else { faint }).when(here == Some(i), |d| d.bg(muted)).hover(move |d| d.text_color(ink))
                .child(icon(name).small()).test_support()
                .tooltip(move |window, cx| Tooltip::new(title).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| this.to_group(i, window, cx)))
        }));
        let grid = if p.shown.cells.is_empty() {
            div().id("no-emoji").size_full().px_1().py_2().text_sm().text_color(faint).child("Nothing found.").test_support().into_any_element()
        } else {
            let sizes = p.shown.rows.iter().map(|r| size(px(0.), px(Grid::height(r) * scale))).collect();
            v_virtual_list(cx.entity(), "emoji-grid", Rc::new(sizes), |this, range, _, cx| this.emoji_rows(range, cx)).track_scroll(&p.scroll).into_any_element()
        };
        let marked = p.shown.cells.get(p.marked);
        let foot = h_flex().h(unit(32.)).pt_1().px_1().gap_2().border_t_1().border_color(t.border)
            .children(marked.map(|e| div().flex_none().text_lg().child(e.shown)))
            .child(div().id("emoji-name").flex_1().min_w_0().truncate().text_sm().children(marked.map(|e| format!(":{}:", e.name))).test_support())
            .when(matches!(p.to, To::Write(_)), |d| d.child(div().flex_none().text_xs().text_color(faint).child("Shift picks several")));
        let panel = v_flex().id("emoji-picker").occlude().w(unit(PER_ROW as f32 * CELL + 24.)).p_2().gap_1p5().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| this.mark(-1, 0, cx)))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| this.mark(1, 0, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.mark(0, -1, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.mark(0, 1, cx)))
            // Not while a menu of the search field is open.
            .on_mouse_down_out(cx.listener(|this, _, window, cx| if this.picker.as_ref().is_some_and(|p| p.input.focus_handle(cx).is_focused(window)) {
                this.picker = None;
                cx.notify();
            }))
            .child(Input::new(&p.input).small().accessibility_id("emoji-search").aria_label("Find an emoji"))
            .child(tabs)
            .child(div().relative().w_full().h(height).child(grid).child(div().absolute().top_0().bottom_0().right(px(-6.)).w(px(12.)).child(Scrollbar::vertical(&p.scroll))))
            .child(foot);
        deferred(anchored().position(at).anchor(corner).snap_to_window_with_margin(px(8.)).child(panel.test_support())).with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn arrows_go_through_rows_and_past_titles() {
        let some = |n: usize| emoji::all().iter().take(n);
        let mut grid = Grid::default();
        grid.add(Some("One"), some(12)); // a row of 9 and one of 3
        grid.add(Some("Two"), some(9));
        assert_eq!((grid.cells.len(), grid.rows.len()), (21, 5));
        assert_eq!([grid.step(0, -1, 0), grid.step(0, 1, 0), grid.step(11, 1, 0), grid.step(20, 1, 0)], [0, 1, 12, 20]);
        assert_eq!([grid.step(1, 0, 1), grid.step(8, 0, 1)], [10, 11], "a short row takes its last");
        assert_eq!([grid.step(10, 0, 1), grid.step(13, 0, -1), grid.step(20, 0, -1)], [13, 10, 11], "past a title");
        assert_eq!([grid.step(3, 0, -1), grid.step(19, 0, 1)], [3, 19], "there is nothing further");
        assert_eq!(grid.titles(), [(0, 0.), (3, TITLE + 2. * CELL)]);
        assert_eq!(Grid::default().step(0, 0, 1), 0);
    }

    #[test]
    fn every_emoji_that_can_be_drawn_is_offered() {
        let grid = Grid::new("", &emoji::often(""));
        assert_eq!(grid.titles().len(), TABS.len());
        assert_eq!(grid.cells.len(), emoji::often("").len() + emoji::all().iter().filter(|e| !e.new).count());
        assert!(Grid::new("tada", &[]).titles().is_empty() && Grid::new("no such thing", &[]).rows.is_empty());
    }
}
