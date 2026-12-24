//! What a channel, a group or a team says about itself: the announcement under its top bar, the topic in it, and the
//! box that shows both and changes them. And what the user may do there.

use super::*;
use rocketoxide_core::model::{Detail, Right};

actions!(about, [DescribeChat]);

pub(super) struct About {
    rid: String,
    topic: Entity<TextareaState>,
    announcement: Entity<TextareaState>,
    /// The two texts as the fields had them when it opened, so that only what was changed is sent.
    was: [String; 2],
    _typed: [Subscription; 2],
}

const WIDTH: f32 = 480.;

impl ChatWindow {
    /// False until the server has said what is allowed.
    pub(super) fn may(&self, right: Right, room: &Room) -> bool {
        self.rights.as_ref().is_some_and(|r| r.may(right, &room.roles))
    }

    /// Asks the server what is allowed, the first time that matters. The engine asks only once per login.
    pub(super) fn need_rights(&self) {
        if self.rights.is_none() && !self.read_only {
            self.engine.send(Command::Rights);
        }
    }

    pub(super) fn may_describe(&self, room: &Room) -> bool {
        !self.read_only && self.may(Right::EditRoom, room)
    }

    /// Opens the box about a chat.
    pub(super) fn describe_chat(&mut self, rid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.rooms.iter().find(|r| r.rid == rid) else { return };
        if room.kind == RoomKind::Direct {
            self.say("Only channels, groups and teams have a topic and an announcement.".into());
            return cx.notify();
        }
        self.need_rights();
        let mut field = |text: &str, hint: &'static str| {
            let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true).placeholder(hint));
            state.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
            let typed = cx.subscribe_in(&state, window, |this, _, e: &InputEvent, window, cx| if matches!(e, InputEvent::PressEnter { shift: false, .. }) {
                this.save_about(window, cx);
            });
            (state, typed)
        };
        let ((topic, a), (announcement, b)) = (field(&room.topic, "What this chat is about"), field(&room.announcement, "Shown to everyone at the top of the chat"));
        let was = [&topic, &announcement].map(|f| f.read(cx).value().to_string());
        let may = self.may_describe(room);
        self.about = Some(About { rid: rid.to_owned(), topic: topic.clone(), announcement, was, _typed: [a, b] });
        if may {
            topic.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn save_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.about.as_ref().and_then(|a| self.rooms.iter().find(|r| r.rid == a.rid)).is_some_and(|r| self.may_describe(r)) {
            return;
        }
        let Some(a) = self.about.take() else { return };
        for ((what, field), was) in [(Detail::Topic, a.topic), (Detail::Announcement, a.announcement)].into_iter().zip(a.was) {
            let text = field.read(cx).value().to_string();
            if text.trim() != was.trim() {
                self.engine.send(Command::Describe { rid: a.rid.clone(), what, text: text.trim().to_owned() });
            }
        }
        self.focus_chat(window, cx);
        cx.notify();
    }

    fn close_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.about = None;
        self.focus_chat(window, cx);
        cx.notify();
    }

    /// For links in what is said about a chat. A click on one is not also a click on the text around it.
    fn link_tools(&self, i: usize, cx: &mut Context<Self>) -> Tools {
        let tools = self.tools(i, Place::Chat, cx);
        let (act, this) = (tools.act.clone(), cx.weak_entity());
        Tools {
            act: Rc::new(move |what, window, cx| {
                cx.stop_propagation();
                this.update(cx, |this, _| this.about = None).ok();
                act(what, window, cx);
            }),
            ..tools
        }
    }

    pub(super) fn draw_announcement(&self, i: usize, room: &Room, cx: &mut Context<Self>) -> Option<AnyElement> {
        if room.kind == RoomKind::Direct || room.announcement.trim().is_empty() {
            return None;
        }
        let tools = self.link_tools(i, cx);
        let (t, rid) = (cx.theme(), room.rid.clone());
        Some(h_flex().id("announcement").flex_none().w_full().h(unit(30.)).px_5().justify_center().text_sm().bg(t.link.opacity(0.1)).border_b_1().border_color(t.border)
            .child(div().id("announcement-text").min_w_0().truncate().cursor_pointer().child(content::line(&room.announcement, &tools, cx))
                // Letting go after selecting a part of it is not a click.
                .on_click(cx.listener(move |this, _, window, cx| if !TextSelection::has_selection(window, cx) { this.describe_chat(&rid, window, cx) }))
                .test_support())
            .test_support().into_any_element())
    }

    /// The topic after the chat's name. It gets the room the name leaves.
    pub(super) fn draw_topic(&self, room: &Room, cx: &mut Context<Self>) -> Div {
        let space = div().flex_1().min_w_0().flex();
        if room.kind == RoomKind::Direct || room.topic.trim().is_empty() {
            return space;
        }
        let (t, rid, all) = (cx.theme(), room.rid.clone(), SharedString::from(room.topic.clone()));
        space.child(div().id("topic").min_w_0().truncate().text_xs().text_color(t.muted_foreground).cursor_pointer().hover(|d| d.text_color(t.foreground))
            .child(room.topic.split_whitespace().collect::<Vec<_>>().join(" "))
            .tooltip(move |window, cx| {
                let all = all.clone();
                Tooltip::element(move |_, _| div().max_w(unit(420.)).child(all.clone())).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| this.describe_chat(&rid, window, cx)))
            .test_support())
    }

    pub(super) fn draw_about(&self, a: &About, cx: &mut Context<Self>) -> Option<AnyElement> {
        let room = self.rooms.iter().find(|r| r.rid == a.rid)?;
        let (may, tools) = (self.may_describe(room), self.link_tools(self.at, cx));
        let t = cx.theme();
        let part = |name: &'static str, field: &Entity<TextareaState>, text: &str| {
            let body = if may {
                Textarea::new(field).accessibility_id(name).aria_label(name).into_any_element()
            } else if text.trim().is_empty() {
                div().text_sm().text_color(t.muted_foreground).child("None").into_any_element()
            } else {
                v_flex().id(name).text_sm().max_h(unit(180.)).overflow_y_scroll().children(content::text(text, &tools, cx)).test_support().into_any_element()
            };
            v_flex().gap_1().child(div().text_xs().font_semibold().text_color(t.muted_foreground).child(name)).child(body)
        };
        let buttons = if may {
            h_flex().justify_end().gap_2()
                .child(Button::new("cancel-about").small().label("Cancel").on_click(cx.listener(|this, _, window, cx| this.close_about(window, cx))))
                .child(Button::new("save-about").small().primary().label("Save").on_click(cx.listener(|this, _, window, cx| this.save_about(window, cx))))
        } else {
            h_flex().justify_end().child(Button::new("cancel-about").small().label("Close").on_click(cx.listener(|this, _, window, cx| this.close_about(window, cx))))
        };
        Some(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(hsla(0., 0., 0., 0.45)).child(
            v_flex().id("about").w(unit(WIDTH)).max_w_full().p_5().gap_3().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                .child(div().font_semibold().truncate().child(room.display.clone()))
                .child(part("Topic", &a.topic, &room.topic))
                .child(part("Announcement", &a.announcement, &room.announcement))
                .child(buttons)
                .test_support(),
        ).into_any_element())
    }
}
