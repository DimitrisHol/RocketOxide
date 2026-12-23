//! Who is in a chat with several people: a panel on its right, in the place of a thread.

use super::*;
use super::menu::Subject;
use rocketoxide_core::model::Right;

actions!(members, [ShowMembers]);

pub(super) fn keys() -> [KeyBinding; 1] {
    [KeyBinding::new("ctrl-u", ShowMembers, None)]
}

/// The members of one chat, as far as the server has told.
pub(super) struct Members {
    asked: Instant,
    /// Nothing until the first answer.
    people: Option<Vec<Person>>,
    total: usize,
    /// By user id, for those who have one.
    roles: HashMap<String, Vec<ChatRole>>,
    /// Somebody's roles have changed since it was asked for.
    old: bool,
    /// The answer is on its way.
    coming: bool,
    error: Option<SharedString>,
}

enum Line {
    Title(String),
    Person(Person, Status),
}

const WIDTH: f32 = 260.;
const TITLE: f32 = 32.;
const PERSON: f32 = 34.;
/// Opening the panel again asks the server again only after this long.
const FRESH: Duration = Duration::from_secs(60);

/// What a role is called, and the menu's words for giving it and for taking it away.
fn words(role: ChatRole) -> (&'static str, &'static str, &'static str, &'static str, Right) {
    match role {
        ChatRole::Owner => ("Owner", "Make owner", "Remove as owner", "crown", Right::SetOwner),
        ChatRole::Moderator => ("Moderator", "Make moderator", "Remove as moderator", "shield", Right::SetModerator),
        ChatRole::Leader => ("Leader", "Make leader", "Remove as leader", "flag", Right::SetLeader),
    }
}

/// Whoever is here first, and each part by name.
fn lines(people: &[Person], status: impl Fn(&Person) -> Status) -> Vec<Line> {
    let mut all: Vec<_> = people.iter().map(|p| (p.clone(), status(p))).collect();
    all.sort_by_cached_key(|(p, _)| (fold(&p.name), p.username.clone()));
    let (gone, here): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, s)| *s == Status::Offline);
    [("Online", here), ("Offline", gone)].into_iter().filter(|(_, part)| !part.is_empty())
        .flat_map(|(name, part)| std::iter::once(Line::Title(format!("{name} ({})", part.len()))).chain(part.into_iter().map(|(p, s)| Line::Person(p, s)))).collect()
}

impl ChatWindow {
    /// Opens the panel, or closes it.
    pub(super) fn show_members(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_members() {
            let Some(room) = self.here().open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid)) else { return };
            if room.kind == RoomKind::Direct {
                self.say("Only channels, groups and teams have a list of members.".into());
                return cx.notify();
            }
            let rid = room.rid.clone();
            self.need_rights();
            self.close_thread();
            self.close_kept();
            self.here_mut().members = Some(VirtualListScrollHandle::new());
            self.ask_for_members(rid);
        }
        self.focus_chat(window, cx);
        cx.notify();
    }

    fn ask_for_members(&mut self, rid: String) {
        if self.members.get(&rid).is_some_and(|m| m.coming || m.error.is_none() && !m.old && m.asked.elapsed() < FRESH) {
            return;
        }
        let m = self.members.entry(rid.clone()).or_insert_with(|| Members { asked: Instant::now(), people: None, total: 0, roles: HashMap::new(), old: false, coming: false, error: None });
        (m.asked, m.old, m.coming, m.error) = (Instant::now(), false, true, None);
        self.engine.send(Command::Members(rid));
    }

    pub(super) fn members_came(&mut self, rid: String, result: Result<Roster, String>) {
        let Some(m) = self.members.get_mut(&rid) else { return };
        m.coming = false;
        match result {
            Ok(all) => {
                for (p, status) in &all.people {
                    self.statuses.entry(p.uid.clone()).or_insert(*status); // what came live is newer
                }
                (m.people, m.total, m.roles, m.error) = (Some(all.people.into_iter().map(|(p, _)| p).collect()), all.total, all.roles.into_iter().collect(), None);
                if m.old {
                    self.roles_changed(rid);
                }
            }
            Err(why) => m.error = Some(why.into()),
        }
    }

    /// What is known of the roles is old. An open list asks again at once, a closed one when it opens.
    pub(super) fn roles_changed(&mut self, rid: String) {
        let Some(m) = self.members.get_mut(&rid) else { return };
        m.old = true;
        if self.panes.iter().any(|p| p.members.is_some() && p.open.as_ref() == Some(&rid)) {
            self.ask_for_members(rid);
        }
    }

    pub(super) fn role_changed(&mut self, rid: &str, uid: String, role: ChatRole, on: bool) {
        let Some(m) = self.members.get_mut(rid) else { return };
        let roles = m.roles.entry(uid).or_default();
        roles.retain(|r| *r != role);
        if on {
            roles.push(role);
        }
    }

    fn has_role(&self, rid: &str, uid: &str, role: ChatRole) -> bool {
        self.members.get(rid).and_then(|m| m.roles.get(uid)).is_some_and(|all| all.contains(&role))
    }

    /// Gives and takes away roles, for those who may.
    pub(super) fn member_menu(&mut self, rid: &str, uid: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.rooms.iter().find(|r| r.rid == rid).filter(|_| !self.read_only) else { return };
        let items: Vec<_> = ChatRole::ALL.into_iter().filter(|role| self.may(words(*role).4, room)).map(|role| {
            let (has, (_, give, take, symbol, _)) = (self.has_role(rid, uid, role), words(role));
            let (this, rid, uid) = (cx.weak_entity(), rid.to_owned(), uid.to_owned());
            PopupMenuItem::new(if has { take } else { give }).icon(icon(symbol)).on_click(move |_, window, cx| {
                this.update(cx, |this, cx| this.set_role(rid.clone(), uid.clone(), role, !has, window, cx)).ok();
            })
        }).collect();
        if !items.is_empty() {
            self.show_menu(at, items, window, cx);
        }
        if self.rights.is_none() {
            self.need_rights();
            self.unsure = Some((Subject::Member { rid: rid.to_owned(), uid: uid.to_owned() }, at));
        }
    }

    fn set_role(&mut self, rid: String, uid: String, role: ChatRole, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Without it they can't give it back to themselves.
        if !on && uid == self.me && role != ChatRole::Leader {
            self.leaving_role = Some((rid, role));
            self.focus.focus(window, cx);
            return cx.notify();
        }
        self.engine.send(Command::Role { rid, uid, role, on });
    }

    pub(super) fn draw_leave_role(&self, rid: &str, role: ChatRole, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (rid, word) = (rid.to_owned(), words(role).0.to_lowercase());
        let name = self.rooms.iter().find(|r| r.rid == rid).map_or_else(String::new, |r| r.display.clone());
        div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(hsla(0., 0., 0., 0.45)).child(
            v_flex().id("leave-role").w(unit(420.)).p_5().gap_3().bg(t.popover).text_color(t.popover_foreground).border_1().border_color(t.border).rounded_lg().shadow_lg()
                .child(div().font_semibold().child(format!("Remove yourself as {word}?")))
                .child(div().text_sm().truncate().text_color(t.muted_foreground).child(name))
                .child(div().text_sm().child("You can't get it back by yourself."))
                .child(h_flex().justify_end().gap_2()
                    .child(Button::new("keep-role").small().label("Keep it").on_click(cx.listener(|this, _, window, cx| { this.leaving_role = None; this.focus_chat(window, cx); cx.notify(); })))
                    .child(Button::new("remove-role").small().danger().label("Remove").on_click(cx.listener(move |this, _, window, cx| {
                        this.leaving_role = None;
                        this.engine.send(Command::Role { rid: rid.clone(), uid: this.me.clone(), role, on: false });
                        this.focus_chat(window, cx);
                        cx.notify();
                    }))))
                .test_support())
    }

    pub(super) fn close_members(&mut self) -> bool {
        self.here_mut().members.take().is_some()
    }

    /// Opens the direct chat with someone, on the right side with Shift.
    fn write_to(&mut self, username: String, keys: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        let chat = |all: &[Room]| all.iter().find(|r| r.kind == RoomKind::Direct && r.name == username).map(|r| r.rid.clone());
        if let Some(rid) = chat(&self.rooms) {
            self.click_chat(rid, keys, window, cx);
        } else if let Some(rid) = chat(&self.hidden) {
            self.go_to(rid, None, window, cx);
        } else {
            self.engine.send(Command::Direct(username));
        }
        self.show_in_list();
    }

    fn draw_member(&self, rid: &str, line: &Line, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let (p, status) = match line {
            Line::Title(text) => return div().h(unit(TITLE)).w_full().px_4().flex().items_end().pb_1().text_xs().font_semibold().text_color(t.muted_foreground).child(text.clone()).into_any_element(),
            Line::Person(p, status) => (p, *status),
        };
        let (me, username) = (self.session.as_deref() == Some(p.username.as_str()), p.username.clone());
        let role = self.members.get(rid).and_then(|m| m.roles.get(&p.uid)).and_then(|all| all.iter().min()).map(|r| words(*r).0);
        let small = |text: &'static str| div().flex_none().text_xs().text_color(t.muted_foreground).child(text);
        let row = h_flex().id(SharedString::from(format!("member-{username}"))).h(unit(PERSON)).w_full().px_2().gap_2().rounded_md().text_sm()
            .when(status == Status::Offline, |d| d.opacity(0.6))
            .child(avatars::person(&p.username, &p.name, 24., cx)).child(avatars::dot(status, cx))
            .child(div().min_w_0().truncate().child(p.name.clone())).when(me, |d| d.child(small("you")))
            .children(role.map(|r| small(r).id(SharedString::from(format!("role-{username}"))).aria_label(r).test_support()));
        let (chat, uid) = (rid.to_owned(), p.uid.clone());
        let row = row.on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, window, cx| this.member_menu(&chat, &uid, e.position, window, cx)));
        let row = if me { row.test_support().into_any_element() } else {
            let about = SharedString::from(format!("Write to {}", p.name));
            row.cursor_pointer().hover(|d| d.bg(t.list_hover)).tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| this.write_to(username.clone(), e.modifiers(), window, cx))).test_support().into_any_element()
        };
        div().id(i).w_full().px_2().child(row).into_any_element()
    }

    pub(super) fn draw_members(&self, i: usize, scroll: &VirtualListScrollHandle, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let room = self.panes[i].open.as_ref().and_then(|rid| self.rooms.iter().find(|r| &r.rid == rid))?;
        let (beside, scale, known) = (self.beside(window), zoom::scale(window), self.members.get(&room.rid));
        let list = self.list_button(i, cx).filter(|_| !beside);
        let t = cx.theme();
        let note = |text: SharedString| div().px_4().py_3().text_sm().text_color(t.muted_foreground).child(text);
        let body = match known {
            Some(Members { people: Some(people), total, .. }) => {
                let all = Rc::new(lines(people, |p| self.statuses.get(&p.uid).copied().unwrap_or_default()));
                let sizes = all.iter().map(|l| size(px(0.), px(scale * match l { Line::Title(_) => TITLE, Line::Person(..) => PERSON }))).collect();
                let rid = room.rid.clone();
                let more = (*total > people.len()).then(|| note(format!("The first {} of {total}", people.len()).into()).flex_none());
                v_flex().size_full()
                    .child(div().flex_1().min_h_0().child(v_virtual_list(cx.entity(), ("members", i), Rc::new(sizes), move |this, range, _, cx| range.map(|i| this.draw_member(&rid, &all[i], i, cx)).collect::<Vec<_>>()).track_scroll(scroll).size_full()))
                    .children(more)
            }
            Some(Members { error: Some(why), .. }) => note(why.clone()),
            _ => note("Loading…".into()),
        };
        // Without its chat beside it, the panel has to say where it is.
        let title = match known { Some(m) if m.people.is_some() => format!("Members ({})", m.total), _ => "Members".into() };
        let title = if beside { title } else { format!("{title} of {}", room.display) };
        Some(v_flex().id("members-panel").h_full().min_w_0().map(|d| if beside { d.flex_none().w(unit(WIDTH)).border_l_1().border_color(t.border) } else { d.flex_1() })
            .child(h_flex().relative().flex_none().h(unit(44.)).px_4().gap_2().border_b_1().border_color(t.border)
                .when(!beside && self.is_split() && i == self.at, |d| d.child(panes::active_line(t.link))).children(list)
                .child(div().min_w_0().font_semibold().truncate().child(title)).child(div().flex_1())
                .child(Button::new("close-members").ghost().small().icon(IconName::Close).tooltip("Close the members (Esc)")
                    .on_click(cx.listener(move |this, _, window, cx| { this.go_to_pane(i, window, cx); this.close_members(); this.focus_chat(window, cx); cx.notify(); }))))
            .child(div().flex_1().min_h_0().child(body)).test_support().into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, Person, Status, lines};
    use core::prelude::v1::test;

    #[test]
    fn whoever_is_here_comes_first_and_then_by_name() {
        let people = ["zoe", "Bo", "éva", "al"].map(|n| Person { username: n.to_lowercase(), name: n.into(), uid: n.into() });
        let status = |p: &Person| match p.name.as_str() { "zoe" => Status::Busy, "éva" => Status::Online, _ => Status::Offline };
        let shown = |all: Vec<Line>| all.into_iter().map(|l| match l { Line::Title(t) => t, Line::Person(p, _) => p.name }).collect::<Vec<_>>();
        assert_eq!(shown(lines(&people, status)), ["Online (2)", "éva", "zoe", "Offline (2)", "al", "Bo"]);
        assert_eq!(shown(lines(&people[..1], status)), ["Online (1)", "zoe"], "no title over nobody");
    }
}
