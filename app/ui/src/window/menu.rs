//! The menus of a right click. They belong to the window and not to the line that was clicked: that line moves when
//! a message arrives, and the toolkit's own menus close then.

use super::*;
use gpui_kit::component::menu::PopupMenu;

pub(super) struct Menu {
    view: Entity<PopupMenu>,
    at: Point<Pixels>,
    /// What had the keyboard, and gets it back.
    before: Option<FocusHandle>,
    _closed: Subscription,
}

type Do = fn(&mut ChatWindow, String, &mut Window, &mut Context<ChatWindow>);

impl ChatWindow {
    fn show_menu(&mut self, at: Point<Pixels>, items: Vec<PopupMenuItem>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        // Once the click is over, because it can move the keyboard too.
        window.defer(cx, move |window, cx| {
            this.update(cx, |this, cx| {
                let before = this.menu.take().map_or_else(|| window.focused(cx), |m| m.before);
                let back = before.clone();
                let view = PopupMenu::build(window, cx, move |menu, _, _| {
                    let menu = items.into_iter().fold(menu, PopupMenu::item);
                    match back { Some(f) => menu.action_context(f), None => menu }
                });
                view.focus_handle(cx).focus(window, cx);
                let closed = cx.subscribe(&view, |this, view, _: &DismissEvent, cx| if this.menu.as_ref().is_some_and(|m| m.view == view) {
                    this.menu = None;
                    cx.notify();
                });
                this.menu = Some(Menu { view, at, before, _closed: closed });
                cx.notify();
            }).ok();
        });
    }

    fn item(&self, label: &'static str, icon: impl Into<Icon>, id: &str, what: Do, cx: &Context<Self>) -> PopupMenuItem {
        let (this, id) = (cx.weak_entity(), id.to_owned());
        PopupMenuItem::new(label).icon(icon).on_click(move |_, window, cx| { this.update(cx, |this, cx| what(this, id.clone(), window, cx)).ok(); })
    }

    pub(super) fn chat_menu(&mut self, rid: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.rooms.iter().find(|r| r.rid == rid) else { return };
        let read: (_, _, Do) = if r.unread > 0 || r.alert {
            ("Mark as read", Icon::new(IconName::Check), |this, rid, _, _| this.engine.send(Command::Read(rid)))
        } else {
            ("Mark as unread", icon("message-square-dot"), |this, rid, _, cx| this.mark_unread(rid, None, cx))
        };
        let favourite: (_, _, Do) = if r.favourite {
            ("Remove from favourites", IconName::StarOff, |this, rid, _, _| this.engine.send(Command::Favourite { rid, on: false }))
        } else {
            ("Add to favourites", IconName::Star, |this, rid, _, _| this.engine.send(Command::Favourite { rid, on: true }))
        };
        let items = vec![
            self.item("Open to the side", icon("columns-2"), rid, |this, rid, window, cx| {
                this.aside(&rid, window, cx);
                this.open_chat(rid, None, window, cx);
            }, cx),
            self.item(read.0, read.1, rid, read.2, cx),
            self.item(favourite.0, favourite.1, rid, favourite.2, cx),
            self.item("Hide", IconName::EyeOff, rid, |this, rid, window, cx| this.hide(rid, window, cx), cx),
        ];
        self.show_menu(at, items, window, cx);
    }

    pub(super) fn message_menu(&mut self, id: &str, place: Place, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.store.message(id).ok().flatten();
        let wordless = message.as_ref().is_none_or(|m| m.body.trim().is_empty());
        let as_text: Do = match place {
            Place::Chat => |this, id, window, cx| this.quote_text(&id, Place::Chat, window, cx),
            Place::Thread => |this, id, window, cx| this.quote_text(&id, Place::Thread, window, cx),
        };
        let mut items = vec![
            self.item("Quote", icon("reply"), id, |this, id, window, cx| this.act(Act::Quote(id.into()), window, cx), cx),
            self.item("Quote as text", icon("text-quote"), id, as_text, cx).disabled(wordless),
            self.item("React", icon("smile-plus"), id, |this, id, window, cx| this.pick(id, window, cx), cx),
        ];
        if let Some(m) = message.filter(|_| !self.read_only) {
            let star = self.stars(&m.rid);
            let (label, mark, what): (_, _, Do) = match (star, m.is_kept(star, &self.me)) {
                (false, false) => ("Pin", "pin", |this, id, _, _| this.keep(&id, true)),
                (false, true) => ("Unpin", "pin-off", |this, id, _, _| this.keep(&id, false)),
                (true, false) => ("Star", "bookmark", |this, id, _, _| this.keep(&id, true)),
                (true, true) => ("Unstar", "bookmark-x", |this, id, _, _| this.keep(&id, false)),
            };
            items.push(self.item(label, icon(mark), id, what, cx));
        }
        self.show_menu(at, items, window, cx);
    }

    pub(super) fn draw_menu(&self) -> Option<impl IntoElement> {
        self.menu.as_ref().map(|m| deferred(anchored().position(m.at).anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(m.view.clone())).with_priority(1))
    }
}
