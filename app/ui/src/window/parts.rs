//! The two large parts of the window, the list of chats and the messages, are only drawn when something in them changed.
//! A letter typed, a blinking cursor or the mouse somewhere else leaves them as they were drawn last.
//! Whatever the window tells about itself (`cx.notify()` on it) draws all of them.

use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum What {
    /// The list of chats, with what is above and below it.
    List,
    /// The messages of a side, or those of its thread.
    Messages(usize, Place),
}

pub(super) struct Part {
    window: WeakEntity<ChatWindow>,
    what: What,
}

impl Render for Part {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let what = self.what;
        let drawn = self.window.update(cx, |this, cx| {
            let part = match what {
                What::List => this.draw_side(cx).into_any_element(),
                What::Messages(i, place) if i < this.panes.len() => this.draw_messages(i, place, cx),
                _ => return None,
            };
            Some(div().size_full().child(part).child(this.after_drawing(cx)))
        });
        drawn.ok().flatten().unwrap_or_else(div)
    }
}

pub(super) type Parts = Vec<(What, Entity<Part>)>;

pub(super) fn all(pictures: &Entity<files::Kept>, cx: &mut Context<ChatWindow>) -> Parts {
    let messages = (0..panes::MOST).flat_map(|i| [What::Messages(i, Place::Chat), What::Messages(i, Place::Thread)]);
    let parts: Parts = std::iter::once(What::List).chain(messages).map(|what| {
        let window = cx.weak_entity();
        (what, cx.new(|_| Part { window, what }))
    }).collect();
    cx.observe_self(|this, cx| this.redraw(|_| true, cx)).detach();
    cx.observe(pictures, |this, _, cx| this.redraw(|what| what != What::List, cx)).detach();
    parts
}

impl ChatWindow {
    /// Its place and size come from `style`, and nothing in it changes them.
    pub(super) fn part(&self, what: What, style: StyleRefinement) -> Option<AnyElement> {
        self.parts.iter().find(|(w, _)| *w == what).map(|(_, part)| part.clone().cached(style).into_any_element())
    }

    fn redraw(&self, which: impl Fn(What) -> bool, cx: &mut Context<Self>) {
        for (_, part) in self.parts.iter().filter(|(what, _)| which(*what)) {
            part.update(cx, |_, cx| cx.notify());
        }
    }

    /// For messages. Going to one of them only tells the scroller, so that has to draw them too.
    pub(super) fn new_scroller(count: usize, cx: &mut Context<Self>) -> Entity<MessageScrollerState> {
        let scroller = cx.new(|cx| MessageScrollerState::new(count, cx).with_alignment(ListAlignment::Bottom));
        cx.observe(&scroller, |this, _, cx| this.redraw(|what| what != What::List, cx)).detach();
        scroller
    }

    /// Goes after everything else that is drawn, so that by then every picture and photo there has been looked for.
    pub(super) fn after_drawing(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (engine, this) = (self.engine.clone(), cx.weak_entity());
        canvas(|_, _, _| (), move |_, _, _, cx| cx.defer(move |cx| {
            avatars::drawn(engine, cx);
            this.update(cx, |this, cx| this.want_pictures(cx)).ok();
        })).absolute().size_0()
    }
}
