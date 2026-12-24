//! Turns stored messages into the lines shown on screen, and draws them.

use crate::avatars;
use crate::content::{self, Content, Tools};
use crate::format::{clock, day, same_day};
use crate::icons::icon;
use crate::zoom::unit;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, button::{Button, ButtonVariants as _}, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rocketoxide_core::markup::Target;
use rocketoxide_core::model::{Card, Extra, File, Message};
use rocketoxide_core::store::{Coverage, Outgoing};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, PartialEq)]
pub enum Row {
    Day(SharedString),
    /// Messages in between are not stored yet.
    Gap,
    /// Something that happened, such as someone joining. The text goes on after the name of who did it.
    Notice { id: SharedString, user: SharedString, who: SharedString, text: SharedString, time: SharedString },
    /// An answer in a thread, as one line in the chat it belongs to.
    Reply { id: SharedString, thread: SharedString, sender: SharedString, text: SharedString, time: SharedString },
    Message { id: SharedString, sender: SharedString, time: SharedString, content: Rc<Content>, first: bool, mine: bool, sending: Sending, user: SharedString },
}

impl Row {
    /// Other words are to be marked in it now.
    pub fn mark_again(&mut self) {
        if let Row::Message { content, .. } = self {
            *content = Rc::new(content.afresh());
        }
    }

    pub fn id(&self) -> Option<&SharedString> {
        match self {
            Row::Day(_) | Row::Gap => None,
            Row::Notice { id, .. } | Row::Reply { id, .. } | Row::Message { id, .. } => Some(id),
        }
    }
}

/// Our own messages show up before the server has them.
#[derive(Clone, PartialEq)]
pub enum Sending {
    Done,
    OnItsWay,
    Failed(SharedString),
}

/// What can be done with one message.
pub enum Act {
    Retry(SharedString),
    Discard(SharedString),
    UnreadFrom(SharedString),
    Open(Target),
    /// Go to a message, wherever it is.
    Jump(SharedString),
    Thread(SharedString),
    Quote(SharedString),
    /// What a right click offers.
    Menu { id: SharedString, place: Place, at: Point<Pixels> },
    Edit(SharedString, Place),
    Delete(SharedString),
    /// Choose an emoji to react with.
    Pick(SharedString),
    /// Pass it on to other chats.
    Forward(SharedString),
    React { id: SharedString, emoji: String, on: bool },
    View(File),
    Download(File),
    ShowInFolder(PathBuf),
}

pub type OnAct = Rc<dyn Fn(Act, &mut Window, &mut App)>;

/// Messages by one person this close together share one name line.
const TOGETHER: i64 = 5 * 60 * 1000;

/// What the lines are for: a chat, where answers in threads are only hinted at, or one thread.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Chat,
    Thread,
}

/// `me` is the user's own username, and `outbox` their messages that the server has not confirmed. `forwarded` are messages
/// of other chats that some of those quote, each with where it is from. `author` finds the username and the name of who
/// wrote a quoted message.
pub fn build(messages: &[Message], coverage: Option<Coverage>, me: &str, outbox: &[Outgoing], forwarded: &[(Message, String)], place: Place, author: &dyn Fn(&Card) -> (String, String)) -> Vec<Row> {
    let mut rows = Vec::with_capacity(messages.len() + 16);
    let mut last: Option<&Message> = None;
    let my_name = messages.iter().rev().find(|m| m.username == me).map_or(me, |m| &m.sender);
    let newest = messages.last().map_or(0, |m| m.ts);
    let mine: Vec<(Message, Sending)> = outbox.iter().map(|o| (Message {
        id: o.id.clone(), rid: o.rid.clone(), ts: o.made.max(newest), username: me.to_owned(), sender: my_name.to_owned(), body: o.body.clone(),
        updated_at: o.made, thread: o.thread.clone(), extra: Extra { cards: quote(messages, forwarded, o).into_iter().collect(), ..Extra::default() }, ..Message::default()
    }, o.error.as_ref().map_or(Sending::OnItsWay, |e| Sending::Failed(e.clone().into())))).collect();
    for (m, sending) in messages.iter().map(|m| (m, &Sending::Done)).chain(mine.iter().map(|(m, s)| (m, s))) {
        let new_day = last.is_none_or(|l| !same_day(l.ts, m.ts));
        let gap = last.is_some_and(|l| coverage.is_some_and(|c| c.has_older && l.ts < c.from && m.ts >= c.from));
        if gap {
            rows.push(Row::Gap);
        }
        if new_day {
            rows.push(Row::Day(day(m.ts).into()));
        }
        let (id, time) = (SharedString::from(m.id.clone()), SharedString::from(clock(m.ts)));
        rows.push(match m.notice() {
            Some(text) => {
                let (who, text) = text.strip_prefix(&m.sender).map_or(("", text.as_str()), |rest| (&m.sender, rest));
                Row::Notice { id, time, user: m.username.clone().into(), who: who.to_owned().into(), text: text.to_owned().into() }
            }
            None if place == Place::Chat && m.thread.is_some() => Row::Reply {
                id, time, thread: m.thread.clone().unwrap_or_default().into(), sender: m.sender.clone().into(), text: content::one_line(m).into(),
            },
            None => Row::Message {
                id, time, sender: m.sender.clone().into(), content: Rc::new(Content::new(m, author)),
                mine: m.username == me, sending: sending.clone(), user: m.username.clone().into(),
                first: new_day || gap || m.extra.quotes().next().is_some() || last.is_none_or(|l| l.system.is_some() || (place == Place::Chat && l.thread.is_some()) || l.username != m.username || m.ts - l.ts > TOGETHER),
            },
        });
        last = Some(m);
    }
    rows
}

/// The quote as the server will add it, so that nothing moves once it has.
fn quote(messages: &[Message], forwarded: &[(Message, String)], o: &Outgoing) -> Option<Card> {
    let here = messages.iter().map(|m| (m, ""));
    let (m, from) = here.chain(forwarded.iter().map(|(m, from)| (m, from.as_str()))).find(|(m, _)| Some(&m.id) == o.quote.as_ref())?;
    Some(Card { quoted: Some(m.id.clone()), author: m.username.clone(), text: m.all_text(), from: from.to_owned(), ..Card::default() })
}

/// The part that differs: which old rows to replace, and with how many new ones.
pub fn difference(old: &[Row], new: &[Row]) -> Option<(std::ops::Range<usize>, usize)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    (start + end < old.len() || start + end < new.len()).then(|| (start..old.len() - end, new.len() - end - start))
}

/// Which row belongs at the top of the view after `replaced` rows changed, and how far into it, when the list would lose the place.
/// The list keeps the number of the row. With older messages coming in under the first date that is the date again, and as
/// reaching the top loads more, the whole history would follow by itself.
pub fn hold(old: &[Row], new: &[Row], replaced: &std::ops::Range<usize>, top: ListOffset) -> Option<ListOffset> {
    if top.item_ix >= replaced.end {
        return None; // the list moves along with these
    }
    let (was, id) = old.iter().enumerate().skip(top.item_ix).find_map(|(i, r)| Some((i, r.id()?)))?;
    let is = new.iter().position(|r| r.id() == Some(id))?;
    (is != was || replaced.contains(&top.item_ix))
        .then(|| ListOffset { item_ix: is, offset_in_item: if was == top.item_ix { top.offset_in_item } else { px(0.) } })
}

/// The text of a message as someone would quote it by hand.
pub fn as_quote(text: &str) -> String {
    format!("> \"{}\"\n", text.trim().replace("\r\n", "\n").replace('\n', "\n> "))
}

/// A button of the bar that shows on a message under the mouse. As high as a message of one line allows, and wider, to be easy to hit.
fn tool(id: &'static str, icon: Icon, tip: &'static str) -> Button {
    Button::new(id).ghost().with_size(px(22.)).w(unit(32.)).h(unit(25.)).icon(icon).tooltip(tip)
}

pub fn draw(row: &Row, marked: bool, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let muted = t.muted_foreground;
    match row {
        Row::Day(d) => h_flex().px_5().pt_4().pb_1().gap_3().text_xs().font_semibold().text_color(muted)
            .child(div().flex_1().h(px(1.)).bg(t.border)).child(d.clone()).child(div().flex_1().h(px(1.)).bg(t.border)).into_any_element(),
        Row::Gap => div().px_5().py_2().text_xs().text_color(muted).child("Some messages here are not stored on this PC yet.").into_any_element(),
        Row::Notice { id, user, who, text, time } => {
            let name = HighlightStyle { color: Some(t.foreground), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
            h_flex().id(id.clone()).px_5().py_1().gap_3().items_start().text_sm().text_color(muted)
                .child(div().w(unit(36.)).flex_none().flex().justify_end().children((!who.is_empty()).then(|| avatars::person(user, who, 20., cx))))
                .child(div().min_w_0().child(StyledText::new(format!("{who}{text}")).with_highlights([(0..who.len(), name)])))
                .child(div().flex_none().text_xs().line_height(unit(20.)).child(time.clone())).test_support().into_any_element()
        }
        Row::Reply { id, thread, sender, text, time } => {
            let (act, thread) = (tools.act.clone(), thread.clone());
            h_flex().id(id.clone()).test_support().px_5().py_0p5().gap_3().cursor_pointer().when(marked, |d| d.bg(t.warning.opacity(0.18))).hover(|d| d.bg(t.muted.opacity(0.5)))
                .on_click(move |_, window, cx| act(Act::Thread(thread.clone()), window, cx))
                .child(div().w(unit(36.)).flex_none().flex().justify_end().text_color(muted).child(icon("corner-down-right").xsmall()))
                .child(h_flex().flex_1().min_w_0().gap_2().text_xs().text_color(muted).child(div().flex_none().font_semibold().child(sender.clone()))
                    .child(div().min_w_0().truncate().child(text.clone())).child(div().flex_none().child(time.clone())))
                .into_any_element()
        }
        Row::Message { id, sender, time, content, first, mine, sending, user } => {
            let side = div().w(unit(36.)).flex_none();
            let copied = content.body.clone();
            let on = |what: fn(SharedString) -> Act| {
                let (act, id) = (tools.act.clone(), id.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| act(what(id.clone()), window, cx)
            };
            // Beside the time, or beside the text of a message that shows no time.
            let edited = || content.edited.then(|| div().id("edited").flex_none().text_xs().text_color(muted).child("(Edited)").test_support());
            let is_kept = if tools.stars { content.extra.starred.iter().any(|s| *s == *tools.uid) } else { content.extra.pinned };
            let kept = || is_kept.then(|| div().id("kept-mark").flex_none().child(icon(if tools.stars { "bookmark" } else { "pin" }).xsmall().text_color(muted)).test_support());
            let marked_so = content.edited || is_kept;
            let line = v_flex().id(id.clone()).test_support().group("message").relative().px_5().py(px(2.)).when(*first, |d| d.pt_2())
                .when(marked, |d| d.bg(t.warning.opacity(0.18))).hover(|d| d.bg(t.muted.opacity(0.5)))
                .children(content::quotes(content, tools, cx))
                .child(h_flex().items_start().gap_3().child(if *first {
                    side.child(avatars::person(user, sender, 32., cx))
                } else {
                    side.pt(unit(3.)).text_right().text_size(unit(10.)).text_color(muted).invisible().group_hover("message", |d| d.visible()).child(time.clone())
                })
                .child(v_flex().flex_1().min_w_0()
                    .when(*first, |d| d.child(h_flex().gap_2().child(div().font_semibold().text_sm().child(sender.clone())).child(div().text_xs().text_color(muted).child(time.clone())).children(edited()).children(kept())))
                    .child(h_flex().items_start().gap_2().child(content::draw(content, tools, cx).min_w_0().when(*first || !marked_so, |d| d.flex_1()).when(*sending != Sending::Done, |d| d.text_color(muted)))
                        .children(edited().filter(|_| !*first).map(|d| d.pt(unit(3.))))
                        .children(kept().filter(|_| !*first).map(|d| d.pt(unit(3.)))))
                    .when_some(match sending { Sending::Failed(why) => Some(why.clone()), _ => None }, |d, why| d.child(
                        h_flex().gap_2().text_xs().text_color(t.danger).child(why)
                            .child(Button::new("retry").xsmall().label("Try again").on_click(on(Act::Retry)))
                            .child(Button::new("discard").ghost().xsmall().label("Delete").on_click(on(Act::Discard)))))
                    .children(content::reactions(id, content, tools, cx)).children((tools.place == Place::Chat).then(|| content::replies(id, content, tools, cx)).flatten())))
                .child(h_flex().absolute().top_0().right_4().rounded_md().border_1().border_color(t.border).bg(t.background).invisible().group_hover("message", |d| d.visible())
                    .when(*sending == Sending::Done, |d| d.child(tool("react", icon("smile-plus"), "Add a reaction").on_click(on(Act::Pick))).when(tools.place == Place::Chat, |d| d.child(tool("answer", icon("message-square-text"), "Reply in a thread").on_click(on(Act::Thread))))
                        .child(tool("quote", icon("reply"), "Quote in a reply").on_click(on(Act::Quote)))
                        .when(tools.forwards && content.body != "[encrypted message]", |d| d.child(tool("forward", icon("forward"), "Forward").on_click(on(Act::Forward))))
                        .when(*mine, |d| { let (act, id, place) = (tools.act.clone(), id.clone(), tools.place); d
                            .child(tool("edit", icon("pencil"), "Edit").on_click(move |_, window, cx| act(Act::Edit(id.clone(), place), window, cx)))
                            .child(tool("delete", icon("trash"), "Delete").on_click(on(Act::Delete))) }))
                    .when(!*mine, |d| d.child(tool("unread-from", icon("message-square-dot"), "Mark as unread from here").on_click(on(Act::UnreadFrom))))
                    .child(tool("copy", Icon::new(IconName::Copy), "Copy text")
                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string())))));
            if *sending != Sending::Done {
                return line.into_any_element();
            }
            let (act, id, place) = (tools.act.clone(), id.clone(), tools.place);
            line.on_mouse_down(MouseButton::Right, move |e, window, cx| act(Act::Menu { id: id.clone(), place, at: e.position }, window, cx)).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    fn msg(id: &str, ts: i64, who: &str) -> Message {
        Message { id: id.into(), rid: "r".into(), ts, username: who.into(), sender: who.into(), body: id.into(), updated_at: ts, ..Message::default() }
    }

    fn author(c: &Card) -> (String, String) {
        (c.author.clone(), c.author.to_uppercase())
    }

    fn firsts(rows: &[Row]) -> Vec<bool> {
        rows.iter().filter_map(|r| match r { Row::Message { first, .. } => Some(*first), _ => None }).collect()
    }

    #[test]
    fn a_quote_in_text_covers_every_line() {
        assert_eq!(as_quote("hello\n"), "> \"hello\"\n");
        assert_eq!(as_quote("one\r\n\ntwo"), "> \"one\n> \n> two\"\n");
    }

    #[test]
    fn messages_group_by_person_and_time() {
        let t = 1_700_000_000_000;
        let rows = build(&[msg("a", t, "bo"), msg("b", t + 1000, "bo"), msg("c", t + 2000, "al"), msg("d", t + 2000 + TOGETHER + 1, "al")], None, "me", &[], &[], Place::Chat, &author);
        assert_eq!(firsts(&rows), [true, false, true, true]);
        assert!(matches!(rows[0], Row::Day(_)));
    }

    #[test]
    fn a_gap_is_shown_where_history_is_missing() {
        let t = 1_700_000_000_000;
        let c = Some(Coverage { from: t + 500, to: t + 9000, has_older: true });
        let rows = build(&[msg("a", t, "bo"), msg("b", t + 1000, "bo")], c, "me", &[], &[], Place::Chat, &author);
        assert_eq!(rows.iter().filter(|r| matches!(r, Row::Gap)).count(), 1);
        assert_eq!(firsts(&rows), [true, true]);
    }

    #[test]
    fn answers_in_threads_are_one_line_in_the_chat_and_whole_in_the_thread() {
        let t = 1_700_000_000_000;
        let all = [msg("a", t, "bo"), Message { thread: Some("a".into()), body: "first\n\nsecond".into(), ..msg("b", t + 1000, "bo") }, msg("c", t + 2000, "bo")];
        let chat = build(&all, None, "me", &[], &[], Place::Chat, &author);
        assert!(matches!(&chat[2], Row::Reply { thread, text, .. } if thread == "a" && text == "first second"));
        assert_eq!(firsts(&chat), [true, true]);
        assert_eq!(firsts(&build(&all, None, "me", &[], &[], Place::Thread, &author)), [true, false, false]);
    }

    #[test]
    fn a_quote_starts_anew_with_its_author_and_is_there_before_the_server_has_it() {
        let t = 1_700_000_000_000;
        let card = Card { quoted: Some("a".into()), author: "bo".into(), text: "a".into(), ..Card::default() };
        let all = [msg("a", t, "bo"), msg("b", t + 1000, "me"), Message { extra: Extra { cards: vec![card], ..Extra::default() }, ..msg("c", t + 2000, "me") }, msg("d", t + 3000, "me")];
        let sent = build(&all[..3], None, "me", &[], &[], Place::Chat, &author);
        assert_eq!(firsts(&build(&all, None, "me", &[], &[], Place::Chat, &author)), [true, true, true, false]);
        let Row::Message { content, .. } = &sent[3] else { panic!() };
        assert_eq!(content.quoted, [("bo".into(), "BO".into())]);
        let out = [Outgoing { id: "c".into(), rid: "r".into(), body: "c".into(), made: t + 2000, error: None, thread: None, quote: Some("a".into()) }];
        let waiting = build(&all[..2], None, "me", &out, &[], Place::Chat, &author);
        assert!(matches!(&waiting[3], Row::Message { content: c, first: true, .. } if c == content));
    }

    #[test]
    fn a_message_passed_on_from_another_chat_shows_what_it_quotes_before_the_server_has_it() {
        let t = 1_700_000_000_000;
        let out = [Outgoing { id: "c".into(), rid: "r".into(), body: String::new(), made: t, error: None, thread: None, quote: Some("x".into()) }];
        let rows = build(&[], None, "me", &out, &[(msg("x", t - 1, "bo"), "group/plans".into())], Place::Chat, &author);
        let Row::Message { content, .. } = &rows[1] else { panic!() };
        assert_eq!(content.extra.cards, [Card { quoted: Some("x".into()), author: "bo".into(), text: "x".into(), from: "group/plans".into(), ..Card::default() }]);
    }

    #[test]
    fn a_message_looks_the_same_once_it_is_confirmed() {
        let t = 1_700_000_000_000;
        let out = |error: Option<&str>| [Outgoing { id: "b".into(), rid: "r".into(), body: "b".into(), made: t + 1000, error: error.map(Into::into), thread: None, quote: None }];
        let waiting = build(&[msg("a", t, "me")], None, "me", &out(None), &[], Place::Chat, &author);
        let sent = build(&[msg("a", t, "me"), msg("b", t + 1000, "me")], None, "me", &[], &[], Place::Chat, &author);
        let done: Vec<Row> = waiting.iter().cloned().map(|r| match r { Row::Message { id, sender, time, content, first, mine, user, .. } => Row::Message { id, sender, time, content, first, mine, user, sending: Sending::Done }, r => r }).collect();
        assert!(waiting != sent && done == sent);
        let failed = build(&[], None, "me", &out(Some("offline")), &[], Place::Chat, &author);
        assert!(matches!(&failed[1], Row::Message { sending: Sending::Failed(why), sender, .. } if why == "offline" && sender == "me"));
    }

    #[test]
    fn older_messages_leave_the_view_where_it_is() {
        let t = 1_700_000_000_000;
        let all: Vec<Message> = (0..30).map(|i| msg(&format!("m{i}"), t + i * 1000, "bo")).collect();
        let (old, new) = (build(&all[20..], None, "me", &[], &[], Place::Chat, &author), build(&all, None, "me", &[], &[], Place::Chat, &author));
        let (replaced, _) = difference(&old, &new).unwrap();
        let place = |r: &[Row], id: &str| r.iter().position(|r| r.id().is_some_and(|i| i == id)).unwrap();
        let at = |item_ix, y: f32| ListOffset { item_ix, offset_in_item: px(y) };
        assert!(matches!((&old[0], &new[0]), (Row::Day(a), Row::Day(b)) if a == b), "the date stays the first row");
        assert_eq!(hold(&old, &new, &replaced, at(0, 5.)).map(|o| (o.item_ix, o.offset_in_item)), Some((place(&new, "m20"), px(0.))), "from the date to its first message");
        assert_eq!(hold(&old, &new, &replaced, at(1, 7.)).map(|o| (o.item_ix, o.offset_in_item)), Some((place(&new, "m20"), px(7.))), "in the middle of a message that is drawn anew");
        assert!(hold(&old, &new, &replaced, at(4, 0.)).is_none(), "the list keeps these itself");
        let newer = build(&all[20..29], None, "me", &[], &[], Place::Chat, &author);
        assert!(hold(&newer, &old, &difference(&newer, &old).unwrap().0, at(0, 0.)).is_none(), "a new message at the end moves nothing");
    }

    #[test]
    fn only_the_part_that_changed_is_replaced() {
        let r = |ids: &[&str]| ids.iter().map(|i| Row::Day(SharedString::from(i.to_string()))).collect::<Vec<_>>();
        let old = r(&["a", "b", "c"]);
        assert_eq!(difference(&old, &old), None);
        assert_eq!(difference(&old, &r(&["a", "b", "c", "d"])), Some((3..3, 1)));
        assert_eq!(difference(&old, &r(&["z", "a", "b", "c"])), Some((0..0, 1)));
        assert_eq!(difference(&old, &r(&["a", "x", "c"])), Some((1..2, 1)));
        assert_eq!(difference(&old, &r(&["a", "c"])), Some((1..2, 0)));
        assert_eq!(difference(&r(&["a", "a"]), &r(&["a"])), Some((1..2, 0)));
        assert_eq!(difference(&[], &old), Some((0..0, 3)));
    }
}
