//! /giphy: the GIFs the server offers for some words, in a row above the message box, and the chosen one is sent.

use super::*;
use crate::files::Look;
use crate::previews;
use rocketoxide_core::model::Gif;
use rocketoxide_core::web;

actions!(gifs, [LeftGif, RightGif]);

/// The height of the GIFs in the row, and the narrowest and widest one.
const HIGH: f32 = 96.;
const WIDE: (f32, f32) = (48., 220.);
/// Until a picture is there to say how wide it is.
const UNKNOWN: f32 = 128.;

pub(super) fn keys() -> [KeyBinding; 2] {
    let here = Some("Gifs > Input");
    [KeyBinding::new("left", LeftGif, here), KeyBinding::new("right", RightGif, here)]
}

/// The row of one side, for its chat or its thread.
pub(super) struct Gifs {
    place: Place,
    rid: String,
    thread: Option<String>,
    words: String,
    state: State,
    chosen: usize,
    scroll: ScrollHandle,
}

enum State {
    Looking,
    Found { gifs: Vec<Gif>, sending: bool, failed: Option<SharedString> },
    Nothing(SharedString),
}

/// What is searched for, if this text is the command.
fn words(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("/giphy")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

impl ChatWindow {
    /// The chat of a side, or the thread there with its chat.
    fn gif_target(&self, i: usize, place: Place) -> Option<(String, Option<String>, Entity<TextareaState>)> {
        let p = &self.panes[i];
        match place {
            Place::Chat => Some((p.open.clone()?, None, p.composer.clone())),
            Place::Thread => p.thread.as_ref().map(|t| (t.rid.clone(), Some(t.id.clone()), t.composer.clone())),
        }
    }

    /// The row, while the chat and the text are still the ones it was made for.
    fn row(&self, i: usize, place: Place, cx: &App) -> Option<&Gifs> {
        let g = self.panes[i].gifs.as_ref().filter(|g| g.place == place)?;
        let (rid, thread, input) = self.gif_target(i, place)?;
        (rid == g.rid && thread == g.thread && words(&input.read(cx).value()) == Some(&g.words)).then_some(g)
    }

    /// The row goes when the text no longer asks for it.
    pub(super) fn gifs_outdated(&mut self, i: usize, place: Place, text: &str) {
        self.panes[i].gifs.take_if(|g| g.place == place && words(text) != Some(&g.words));
    }

    /// Enter or the send button, with this text. Whether it was for /giphy.
    pub(super) fn enter_gifs(&mut self, place: Place, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(words) = words(text).map(str::to_owned) else { return false };
        let i = self.at;
        match self.row(i, place, cx).map(|g| (&g.state, g.chosen)) {
            Some((State::Looking, _)) => {}
            Some((State::Found { .. }, chosen)) => self.send_gif(i, chosen, cx),
            _ => self.find_gifs(i, place, words, cx),
        }
        true
    }

    fn find_gifs(&mut self, i: usize, place: Place, words: String, cx: &mut Context<Self>) {
        let Some((rid, thread, _)) = self.gif_target(i, place) else { return };
        if self.giphy == Some(false) {
            self.say("This server has no /giphy.".into());
        } else {
            self.engine.send(Command::FindGifs { rid: rid.clone(), words: words.clone() });
            self.panes[i].gifs = Some(Gifs { place, rid, thread, words, state: State::Looking, chosen: 0, scroll: ScrollHandle::new() });
            self.panes[i].names = None;
        }
        cx.notify();
    }

    fn send_gif(&mut self, i: usize, chosen: usize, cx: &mut Context<Self>) {
        let Some(g) = &mut self.panes[i].gifs else { return };
        let State::Found { gifs, sending, failed } = &mut g.state else { return };
        let Some(gif) = gifs.get(chosen).filter(|_| !*sending) else { return };
        (g.chosen, *sending, *failed) = (chosen, true, None);
        self.engine.send(Command::SendGif { rid: g.rid.clone(), thread: g.thread.clone(), words: g.words.clone(), gif: gif.clone() });
        cx.notify();
    }

    pub(super) fn gifs_came(&mut self, rid: &str, asked: &str, result: Result<Vec<Gif>, String>) {
        for g in self.panes.iter_mut().filter_map(|p| p.gifs.as_mut()) {
            if g.rid == rid && g.words == asked && matches!(g.state, State::Looking) {
                g.state = match &result {
                    Ok(gifs) if gifs.is_empty() => State::Nothing(if asked.is_empty() { "No GIFs found.".into() } else { format!("No GIFs found for “{asked}”.").into() }),
                    Ok(gifs) => State::Found { gifs: gifs.clone(), sending: false, failed: None },
                    Err(why) => State::Nothing(why.clone().into()),
                };
            }
        }
    }

    pub(super) fn gif_sent(&mut self, rid: &str, thread: Option<&str>, asked: &str, result: Result<(), String>, window: &mut Window, cx: &mut Context<Self>) {
        let ours = |g: &Gifs| g.rid == rid && g.thread.as_deref() == thread && g.words == asked;
        if let Err(why) = result {
            let mut said = false;
            for g in self.panes.iter_mut().filter_map(|p| p.gifs.as_mut()).filter(|g| ours(g)) {
                if let State::Found { sending, failed, .. } = &mut g.state {
                    (*sending, *failed, said) = (false, Some(format!("Not sent. {why}").into()), true);
                }
            }
            if !said {
                self.say(format!("The GIF was not sent. {why}"));
            }
            return;
        }
        // The command has done its work, wherever its text is by now.
        let done = |text: &str| words(text) == Some(asked);
        for i in 0..self.panes.len() {
            self.panes[i].gifs.take_if(|g| ours(g));
            let place = if thread.is_some() { Place::Thread } else { Place::Chat };
            if let Some((_, _, input)) = self.gif_target(i, place).filter(|(r, t, input)| r == rid && t.as_deref() == thread && done(&input.read(cx).value())) {
                input.update(cx, |c, cx| c.set_value("", window, cx));
                let p = &self.panes[i];
                match &p.thread {
                    Some(t) if thread.is_some() => t.scroller.update(cx, |s, cx| s.scroll_to_end(cx)),
                    _ => p.scroller.update(cx, |s, cx| s.scroll_to_end(cx)),
                }
            }
        }
        let id = thread.unwrap_or(rid);
        if self.drafts.get(id).is_some_and(|d| done(d)) {
            self.keep_text(id.to_owned(), String::new());
        }
        cx.notify();
    }

    /// Esc: back to the text.
    pub(super) fn close_gifs(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = [Place::Chat, Place::Thread].into_iter().any(|place| self.row(self.at, place, cx).is_some());
        if shown {
            self.here_mut().gifs = None;
        }
        shown
    }

    fn step_gif(&mut self, i: usize, by: isize, cx: &mut Context<Self>) {
        let Some(g) = &mut self.panes[i].gifs else { return };
        let State::Found { gifs, .. } = &g.state else { return };
        g.chosen = (g.chosen as isize + by).rem_euclid(gifs.len() as isize) as usize;
        g.scroll.scroll_to_item(g.chosen);
        cx.notify();
    }

    /// Whether Left and Right choose a GIF, and don't move the cursor.
    pub(super) fn chooses_gifs(&self, i: usize, place: Place, cx: &App) -> bool {
        self.row(i, place, cx).is_some_and(|g| matches!(g.state, State::Found { .. }))
    }

    /// The row's keys, for the message box.
    pub(super) fn gif_keys(&self, d: Stateful<Div>, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        d.on_action(cx.listener(move |this, _: &LeftGif, _, cx| this.step_gif(i, -1, cx)))
            .on_action(cx.listener(move |this, _: &RightGif, _, cx| this.step_gif(i, 1, cx)))
    }

    pub(super) fn draw_gifs(&self, i: usize, place: Place, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = self.row(i, place, cx)?;
        let t = cx.theme();
        let (muted, border, primary, back, danger) = (t.muted_foreground, t.border, t.primary, t.muted, t.danger);
        let title = if g.words.is_empty() { "GIFs from Giphy".to_owned() } else { format!("GIFs for “{}”", g.words) };
        let hint = match &g.state {
            State::Found { sending: true, .. } => "Sending…",
            State::Found { .. } => "← → to choose, Enter to send, Esc to go back",
            State::Looking => "Esc to go back",
            State::Nothing(_) => "Enter to try again, Esc to go back",
        };
        let failed = match &g.state { State::Found { failed, .. } => failed.clone(), _ => None };
        // As high in every state, so that the chat above doesn't jump.
        let body = div().w_full().h(unit(HIGH + 4.)).flex().items_center();
        let body = match &g.state {
            State::Looking => body.justify_center().text_sm().text_color(muted).child(div().id("gifs-looking").child("Looking for GIFs…").test_support()).into_any_element(),
            State::Nothing(why) => body.justify_center().px_3().text_center().text_sm().child(div().id("gifs-nothing").min_w_0().role(Role::Status).aria_label(why.clone()).child(why.clone()).test_support()).into_any_element(),
            State::Found { gifs, sending, .. } => {
                let tiles = gifs.iter().enumerate().map(|(n, gif)| {
                    let chosen = n == g.chosen;
                    let (mut wide, mut file) = (UNKNOWN, None);
                    let look = avatars::vault(cx).and_then(|v| web::id(&v, &gif.url)).map(|id| self.files.borrow_mut().kept(id, &gif.url));
                    let lost = matches!(look, None | Some(Look::Failed(_)));
                    if let Some(Look::Here(r)) = look {
                        if let Some((w, h)) = self.pictures.read(cx).size(&r) {
                            wide = (w * HIGH / h).clamp(WIDE.0, WIDE.1);
                        }
                        file = Some(r);
                    }
                    div().id(("gif", n)).flex_none().w(unit(wide + 4.)).h(unit(HIGH + 4.)).p(px(1.)).rounded_lg().border_2().cursor_pointer()
                        .border_color(if chosen { primary } else { transparent_black() }).when(*sending && !chosen, |d| d.opacity(0.45))
                        .child(match file {
                            Some(r) => previews::moving(r, self.pictures.clone(), self.active, true).size_full().into_any_element(),
                            None => div().size_full().rounded_md().bg(back).flex().items_center().justify_center().text_xs().text_color(muted).when(lost, |d| d.child("No picture")).into_any_element(),
                        })
                        .on_mouse_move(cx.listener(move |this, _, _, cx| if let Some(g) = this.panes[i].gifs.as_mut().filter(|g| g.chosen != n && !matches!(g.state, State::Found { sending: true, .. })) {
                            g.chosen = n;
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.go_to_pane(i, window, cx);
                            this.send_gif(i, n, cx);
                            this.focus_place(place, window, cx);
                        }))
                        .test_support()
                }).collect::<Vec<_>>();
                body.child(h_flex().id("gif-row").w_full().overflow_x_scroll().track_scroll(&g.scroll).gap_1().children(tiles)).into_any_element()
            }
        };
        Some(v_flex().id("gifs").mb_1().p_1p5().gap_1().rounded_lg().border_1().border_color(border).overflow_hidden()
            .child(h_flex().w_full().pl_1().gap_2().text_xs()
                .child(div().min_w_0().font_semibold().truncate().child(title))
                .child(div().flex_1().min_w_0().truncate().text_color(muted).child(hint))
                .child(Button::new("no-gifs").ghost().xsmall().icon(IconName::Close).tooltip("Back to the text (Esc)").on_click(cx.listener(move |this, _, window, cx| {
                    this.panes[i].gifs = None;
                    this.go_to_pane(i, window, cx);
                    this.focus_place(place, window, cx);
                    cx.notify();
                }))))
            // On a line of its own, so that it is read in full however narrow the side.
            .children(failed.map(|why| div().px_1().text_xs().text_color(danger).child(why)))
            .child(body)
            .test_support().into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::words;
    use core::prelude::v1::test;

    #[test]
    fn the_command_and_its_words() {
        assert_eq!((words("/giphy"), words("/giphy "), words("/giphy cats"), words("/giphy  two words ")), (Some(""), Some(""), Some("cats"), Some("two words")));
        assert_eq!((words("/giphycats"), words(" /giphy cats"), words("giphy cats"), words("/gip")), (None, None, None, None));
    }
}
