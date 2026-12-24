//! Draws what is inside a message: formatted text, quotes, pictures and files.

use crate::avatars;
use crate::files::{Files, Kept, Look};
use crate::format::{clock, same_day, short, size};
use crate::icons::icon;
use crate::previews;
use crate::rows::{Act, OnAct, Place};
use crate::words::Words;
use crate::zoom::unit;
use gpui_kit::base::TextSelection;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, button::{Button, ButtonVariants as _}, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rocketoxide_core::files::Progress;
use rocketoxide_core::markup::{Block, Marker, Rich, Span, Style, Target, mark, parse};
use rocketoxide_core::model::{Card, Extra, File, Message, Picture};
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

/// The part of a message below the sender's name.
pub struct Content {
    pub body: SharedString,
    pub edited: bool,
    pub extra: Extra,
    /// The username and the name of everyone who is quoted, in the order of the quotes.
    pub quoted: Vec<(SharedString, SharedString)>,
    /// Read when it is first drawn, since most of a chat never comes into view.
    text: OnceCell<Vec<Block>>,
    cards: OnceCell<Vec<Vec<Block>>>,
}

impl PartialEq for Content {
    fn eq(&self, o: &Self) -> bool {
        (&self.body, self.edited, &self.extra, &self.quoted) == (&o.body, o.edited, &o.extra, &o.quoted)
    }
}

impl Content {
    /// The same, to be read again when it is drawn: the words to mark are others now.
    pub fn afresh(&self) -> Self {
        Self { body: self.body.clone(), edited: self.edited, extra: self.extra.clone(), quoted: self.quoted.clone(), text: OnceCell::new(), cards: OnceCell::new() }
    }

    /// `author` finds who wrote a quoted message.
    pub fn new(m: &Message, author: &dyn Fn(&Card) -> (String, String)) -> Self {
        let quoted = m.extra.quotes().map(author).map(|(user, name)| (user.into(), name.into())).collect();
        Self { body: m.body.clone().into(), edited: m.edited, extra: m.extra.clone(), quoted, text: OnceCell::new(), cards: OnceCell::new() }
    }
}

/// What every message needs to be drawn and clicked.
#[derive(Clone)]
pub struct Tools {
    pub act: OnAct,
    /// The user's own username, to highlight it.
    pub me: SharedString,
    pub uid: SharedString,
    /// Words the user wants to see marked.
    pub words: Rc<[String]>,
    /// A direct chat, where messages are marked with the user's star and not with a pin.
    pub stars: bool,
    pub files: Rc<RefCell<Files>>,
    pub pictures: Entity<Kept>,
    pub place: Place,
    /// The open chat as it stands in links, to tell what was forwarded from elsewhere.
    pub chat: SharedString,
    /// Messages can be passed on to other chats.
    pub forwards: bool,
    /// Links get previews, when the user has that switched on.
    pub previews: bool,
    /// The addresses of the server, whose links get none.
    pub own: Rc<Vec<String>>,
    /// The window is in front, so moving pictures move.
    pub animate: bool,
}

/// No picture in a chat is larger than this. The server's own previews are at most this large too.
const LARGEST: (f32, f32) = (480., 360.);

pub fn draw(c: &Content, tools: &Tools, cx: &App) -> Div {
    let mut n = 0;
    let marked = |text: &str| { let mut all = parse(text); mark(&mut all, &tools.words); all };
    let text = c.text.get_or_init(|| marked(&c.body));
    let cards = c.cards.get_or_init(|| c.extra.cards.iter().map(|c| marked(&c.text)).collect());
    v_flex().text_sm().gap_1()
        .children(if c.body.is_empty() { vec![] } else { blocks(text, &mut n, tools, cx) })
        .children(c.extra.cards.iter().zip(cards).filter(|(c, _)| c.quoted.is_none()).map(|(c, b)| card(c, b, &mut n, tools, cx)).collect::<Vec<_>>())
        .children(c.extra.cards.iter().zip(cards).filter(|(card, _)| card.quoted.is_some()).zip(&c.quoted).enumerate()
            .filter(|(_, ((card, _), _))| whole(c, card, tools))
            .map(|(i, ((card, text), (user, name)))| forwarded(i, card, text, user, name, &mut n, tools, cx)).collect::<Vec<_>>())
        .children(c.extra.files.iter().enumerate().map(|(i, f)| attached(i, f, tools, cx)))
        .children(if tools.previews { previews::draw(&c.extra.links, tools, cx) } else { vec![] })
}

/// Each piece of text needs a name of its own to be selected and clicked.
fn next(n: &mut usize) -> (&'static str, usize) {
    *n += 1;
    ("text", *n)
}

fn blocks(all: &[Block], n: &mut usize, tools: &Tools, cx: &App) -> Vec<AnyElement> {
    let t = cx.theme();
    all.iter().map(|b| match b {
        Block::Text(r) => rich(r, n, tools, cx),
        Block::Heading(level, r) => div().font_semibold().map(|d| match level { 1 => d.text_xl(), 2 => d.text_lg(), _ => d.text_base() }).child(rich(r, n, tools, cx)).into_any_element(),
        Block::Code { text, .. } => div().w_full().px_3().py_2().rounded_md().border_1().border_color(t.border).bg(t.muted.opacity(0.5))
            .font_family(t.mono_font_family.clone()).text_xs().child(Words::plain(next(n), text.clone())).into_any_element(),
        Block::Quote(inner) => v_flex().pl_3().border_l_2().border_color(t.border).text_color(t.muted_foreground).gap_1().children(blocks(inner, n, tools, cx)).into_any_element(),
        Block::List(items) => v_flex().children(items.iter().map(|i| h_flex().items_start().gap_2()
            .child(div().flex_none().min_w(px(16.)).text_right().text_color(t.muted_foreground).map(|d| match i.marker {
                Marker::Bullet => d.child("•"),
                Marker::Number(n) => d.child(format!("{n}.")),
                Marker::Task(done) => d.pt(px(3.)).child(div().size(px(15.)).flex().items_center().justify_center().rounded_sm().border_1().border_color(t.muted_foreground)
                    .when(done, |d| d.bg(t.primary).border_color(t.primary).child(Icon::new(IconName::Check).size(px(11.)).text_color(t.primary_foreground)))),
            }))
            .child(div().flex_1().min_w_0().child(rich(&i.text, n, tools, cx)))).collect::<Vec<_>>()).into_any_element(),
        Block::BigEmoji(e) => div().text_3xl().child(Words::plain(next(n), e.clone())).into_any_element(),
    }).collect()
}

fn rich(r: &Rich, n: &mut usize, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let (mut looks, mut fonts, mut links, mut targets) = (vec![], vec![], vec![], vec![]);
    for s in &r.spans {
        let mut h = HighlightStyle {
            font_weight: s.style.bold.then_some(FontWeight::BOLD),
            font_style: s.style.italic.then_some(FontStyle::Italic),
            strikethrough: s.style.strike.then_some(StrikethroughStyle { thickness: px(1.), color: None }),
            ..Default::default()
        };
        if s.style.code {
            h.background_color = Some(t.muted);
            fonts.push((s.range.clone(), t.mono_font_family.clone()));
        }
        if s.style.marked {
            h.background_color = Some(t.warning.opacity(0.3));
        }
        if let Some(target) = &s.style.target {
            match target {
                Target::User(u) if *u == *tools.me || u == "all" || u == "here" => {
                    h.background_color = Some(t.warning.opacity(0.3));
                    h.font_weight = Some(FontWeight::SEMIBOLD);
                }
                Target::User(_) | Target::Channel(_) => (h.color, h.font_weight) = (Some(t.link), Some(FontWeight::MEDIUM)),
                Target::Link(_) => (h.color, h.underline) = (Some(t.link), Some(UnderlineStyle { thickness: px(1.), color: Some(t.link.opacity(0.5)), wavy: false })),
            }
            links.push(s.range.clone());
            targets.push(target.clone());
        }
        looks.push((s.range.clone(), h));
    }
    let text = SharedString::from(r.text.clone());
    let styled = StyledText::new(text.clone()).with_highlights(looks).with_font_family_overrides(fonts);
    if links.is_empty() {
        return Words::new(next(n), text, styled, |t| t).into_any_element();
    }
    let (act, targets) = (tools.act.clone(), Rc::new(targets));
    // The text of a link can claim anything, so where it really goes is shown.
    let hidden: Vec<_> = links.iter().zip(targets.iter()).filter_map(|(at, target)| match target {
        Target::Link(l) if r.text[at.clone()] != *l => Some((at.clone(), SharedString::from(l.clone()))),
        _ => None,
    }).collect();
    let to = targets.clone();
    Words::new(next(n), text, styled, move |t| t
        // Letting go after selecting a part of a link is not a click.
        .on_click(links, move |i, window, cx| if !TextSelection::has_selection(window, cx) { act(Act::Open(to[i].clone()), window, cx) })
        .tooltip(move |at, window, cx| hidden.iter().find(|(r, _)| r.contains(&at)).map(|(_, l)| Tooltip::new(l.clone()).build(window, cx))))
        .into_any_element()
}

/// Text that is written like a message, as it is shown in one.
pub fn text(written: &str, tools: &Tools, cx: &App) -> Vec<AnyElement> {
    blocks(&parse(written), &mut 0, tools, cx)
}

/// The same in a single line, where its links still work.
pub fn line(written: &str, tools: &Tools, cx: &App) -> AnyElement {
    let all = parse(&written.split_whitespace().collect::<Vec<_>>().join(" "));
    rich(&joined(&all), &mut 0, tools, cx)
}

fn joined(all: &[Block]) -> Rich {
    fn add(out: &mut Rich, r: &Rich) {
        let at = out.text.len();
        out.text.push_str(&r.text);
        out.spans.extend(r.spans.iter().map(|s| Span { range: s.range.start + at..s.range.end + at, style: s.style.clone() }));
    }
    fn walk(out: &mut Rich, all: &[Block]) {
        for b in all {
            match b {
                Block::Text(r) | Block::Heading(_, r) => add(out, r),
                Block::Code { text, .. } | Block::BigEmoji(text) => out.text.push_str(text),
                Block::Quote(inner) => walk(out, inner),
                Block::List(items) => for i in items {
                    match i.marker { Marker::Number(n) => out.text.push_str(&format!("{n}. ")), _ => out.text.push_str("• ") }
                    add(out, &i.text);
                },
            }
        }
    }
    let mut out = Rich::default();
    walk(&mut out, all);
    out
}

/// A quote with nothing said to it, or from another chat, is what the message is about, and shows in full.
fn whole(c: &Content, card: &Card, tools: &Tools) -> bool {
    c.body.is_empty() || !card.from.is_empty() && card.from != *tools.chat
}

/// A message that was passed on, with who wrote it. A click on that goes to the message.
#[allow(clippy::too_many_arguments)]
fn forwarded(i: usize, c: &Card, text: &[Block], user: &SharedString, name: &SharedString, n: &mut usize, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let (act, id) = (tools.act.clone(), SharedString::from(c.quoted.clone().unwrap_or_default()));
    let chat = c.from.split_once('/').filter(|(kind, _)| *kind != "direct").map(|(_, chat)| format!("in #{chat}"));
    let header = h_flex().id("forwarded-from").self_start().max_w_full().gap_1p5().text_xs().cursor_pointer()
        .child(avatars::person(user, name, 16., cx))
        .child(div().min_w_0().truncate().font_semibold().child(name.clone()))
        .children(chat.map(|chat| div().min_w_0().truncate().text_color(t.muted_foreground).child(chat)))
        .test_support().on_click(move |_, window, cx| act(Act::Jump(id.clone()), window, cx));
    // Without its picture, a message that was nothing else still says where it is.
    let picture = pictured(c, n, tools, cx).or_else(|| {
        let url = c.pictured().filter(|_| text.is_empty())?.image;
        Some(rich(&linked(&url, &url), n, tools, cx))
    });
    v_flex().id(("forwarded", i)).test_support().pl_3().py_0p5().gap_1().border_l_2().border_color(t.border)
        .child(header)
        .when(!text.is_empty(), |d| d.child(v_flex().gap_1().children(blocks(text, n, tools, cx))))
        .children(c.files.iter().enumerate().map(|(i, f)| attached(i, f, tools, cx)))
        .children(picture)
        .into_any_element()
}

fn attached(i: usize, f: &File, tools: &Tools, cx: &App) -> AnyElement {
    match &f.picture {
        Some(p) => picture(i, f, p, tools, cx),
        None => file(i, f, tools, cx),
    }
}

/// The quoted messages, each as one line above the answer, with a line to the photo of who answers. A click goes there.
pub fn quotes(c: &Content, tools: &Tools, cx: &App) -> Vec<AnyElement> {
    let t = cx.theme();
    c.extra.quotes().zip(&c.quoted).enumerate().filter(|(_, (card, _))| !whole(c, card, tools)).map(|(i, (card, (user, name)))| {
        let (act, id) = (tools.act.clone(), SharedString::from(card.quoted.clone().unwrap_or_default()));
        let mut text = flat(&parse(&card.text));
        for f in &card.files {
            text = format!("{text} [file: {}]", f.name).trim_start().to_owned();
        }
        h_flex().h(unit(20.)).gap_3().text_xs().text_color(t.muted_foreground)
            .child(div().relative().w(unit(36.)).h_full().flex_none().child(
                div().absolute().left(unit(15.)).top(unit(9.)).right(unit(-6.)).bottom_0().border_l_2().border_t_2().rounded_tl(unit(6.)).border_color(t.muted_foreground.opacity(0.4))))
            .child(h_flex().id(("quoted", i)).flex_1().min_w_0().h_full().gap_1p5().cursor_pointer().hover(|d| d.text_color(t.foreground))
                .child(avatars::person(user, name, 16., cx))
                .child(div().flex_none().font_semibold().child(name.clone()))
                .child(div().min_w_0().truncate().child(if text.is_empty() { "Show the message".into() } else { text }))
                .test_support().on_click(move |_, window, cx| act(Act::Jump(id.clone()), window, cx)))
            .into_any_element()
    }).collect()
}

/// Text that is a link to this address.
fn linked(text: &str, url: &str) -> Rich {
    Rich { text: text.to_owned(), spans: vec![Span { range: 0..text.len(), style: Style { target: Some(Target::Link(url.to_owned())), ..Default::default() } }] }
}

/// What a bot attached.
fn card(c: &Card, text: &[Block], n: &mut usize, tools: &Tools, cx: &App) -> AnyElement {
    let picture = pictured(c, n, tools, cx);
    let t = cx.theme();
    *n += 1;
    v_flex().id(("card", *n)).test_support().pl_3().py_0p5().gap_0p5().border_l_2().border_color(t.border)
        .when(!c.author.is_empty(), |d| d.child(div().text_xs().font_semibold().text_color(t.muted_foreground).child(SharedString::from(c.author.clone()))))
        // A link alone says less than the picture it leads to.
        .when(!c.title.is_empty() || !c.link.is_empty() && picture.is_none(), |d| {
            let title = if c.title.is_empty() { &c.link } else { &c.title };
            d.child(div().font_semibold().child(if c.link.is_empty() { SharedString::from(title.clone()).into_any_element() } else { rich(&linked(title, &c.link), n, tools, cx) }))
        })
        .when(!text.is_empty(), |d| d.child(v_flex().gap_1().children(blocks(text, n, tools, cx))))
        .children(picture)
        .into_any_element()
}

/// Its picture from elsewhere, where previews are switched on.
fn pictured(c: &Card, n: &mut usize, tools: &Tools, cx: &App) -> Option<AnyElement> {
    let link = c.pictured().filter(|_| tools.previews)?;
    previews::attached(next(n).1, &link, tools, cx)
}

/// A message in a single line, for places with little room.
pub fn one_line(m: &Message) -> String {
    flat(&parse(&m.all_text()))
}

fn flat(all: &[Block]) -> String {
    fn text(all: &[Block], out: &mut String) {
        for b in all {
            match b {
                Block::Text(r) | Block::Heading(_, r) => out.push_str(&r.text),
                Block::Code { text, .. } | Block::BigEmoji(text) => out.push_str(text),
                Block::Quote(inner) => text(inner, out),
                Block::List(items) => items.iter().for_each(|i| { out.push_str(&i.text.text); out.push(' '); }),
            }
            out.push(' ');
        }
    }
    let mut out = String::new();
    text(all, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// ":tada:" as a character, if there is one. The server's own additions are pictures, and keep their name.
pub fn emoji(code: &str) -> SharedString {
    match parse(code).as_slice() {
        [Block::BigEmoji(e)] => e.clone().into(),
        _ => code.to_owned().into(),
    }
}

/// The reactions below a message. A click adds the user's own, or takes it back.
pub fn reactions(id: &SharedString, c: &Content, tools: &Tools, cx: &App) -> Option<Div> {
    let t = cx.theme();
    let (more, to) = (tools.act.clone(), id.clone());
    (!c.extra.reactions.is_empty()).then(|| h_flex().flex_wrap().gap_1().pt_1().children(c.extra.reactions.iter().enumerate().map(|(i, (code, who))| {
        let mine = who.iter().any(|w| *w == *tools.me);
        let (act, id, code, names) = (tools.act.clone(), id.clone(), code.clone(), SharedString::from(format!("{} {}", who.join(", "), code)));
        h_flex().id(("reaction", i)).px_2().py_0p5().gap_1().rounded_full().border_1().text_xs().cursor_pointer()
            .map(|d| if mine { d.border_color(t.link).bg(t.link.opacity(0.15)) } else { d.border_color(t.border).bg(t.muted.opacity(0.5)) })
            .child(emoji(&code)).child(div().text_color(if mine { t.link } else { t.muted_foreground }).child(who.len().to_string()))
            .test_support().tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
            .on_click(move |_, window, cx| act(Act::React { id: id.clone(), emoji: code.clone(), on: !mine }, window, cx))
    })).child(h_flex().id("add-reaction").self_stretch().min_h(rems(1.375)).px_2().rounded_full().border_1().border_color(t.border).text_color(t.muted_foreground).cursor_pointer()
        .hover(|d| d.bg(t.muted.opacity(0.5)).text_color(t.foreground))
        .child(icon("smile-plus").xsmall()).test_support().tooltip(|window, cx| Tooltip::new("Add a reaction").build(window, cx))
        .on_click(move |_, window, cx| more(Act::Pick(to.clone()), window, cx))))
}

/// "2 replies", which opens the thread.
pub fn replies(id: &SharedString, c: &Content, tools: &Tools, cx: &App) -> Option<impl IntoElement> {
    let t = cx.theme();
    c.extra.replies.map(|(count, last)| {
        let (act, id) = (tools.act.clone(), id.clone());
        let when = if same_day(last, now()) { clock(last) } else { short(last) };
        h_flex().id("replies").test_support().self_start().mt_1().px_2().py_0p5().gap_2().rounded_md().text_xs().cursor_pointer().bg(t.muted.opacity(0.5)).hover(|d| d.bg(t.muted))
            .child(icon("message-square-text").xsmall().text_color(t.link))
            .child(div().text_color(t.link).font_semibold().child(if count == 1 { "1 reply".to_owned() } else { format!("{count} replies") }))
            .child(div().text_color(t.muted_foreground).child(format!("last {when}")))
            .on_click(move |_, window, cx| act(Act::Thread(id.clone()), window, cx))
    })
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

/// The size it gets in the chat. It is known before the picture is there, so that nothing moves when it arrives.
fn fit(p: &Picture) -> (f32, f32) {
    if p.width == 0 || p.height == 0 {
        return (240., 160.);
    }
    let (w, h) = (p.width as f32, p.height as f32);
    let by = (LARGEST.0 / w).min(LARGEST.1 / h).min(1.);
    ((w * by).max(24.), (h * by).max(24.))
}

fn picture(i: usize, f: &File, p: &Picture, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let (w, h) = fit(p);
    let (act, view) = (tools.act.clone(), f.clone());
    let name = SharedString::from(f.name.clone());
    // In a narrower chat it shrinks and keeps its shape, which only works inside a row.
    h_flex().w_full().items_start().child(div().id(("picture", i)).test_support().flex_basis(px(w)).flex_shrink_1().min_w_0().aspect_ratio(w / h).rounded_md().overflow_hidden().cursor_pointer()
        .map(|d| match tools.files.borrow_mut().look(&p.path) {
            Look::Here(file) => d.child(img(ImageSource::Resource(file)).image_cache(&tools.pictures).object_fit(ObjectFit::Contain).size_full()),
            // Too small a box for words gets none.
            Look::Coming => d.bg(t.muted.opacity(0.6)),
            Look::Failed(why) => d.bg(t.muted.opacity(0.6)).flex().items_center().justify_center().p_2().text_xs().text_color(t.muted_foreground).when(w > 150. && h > 40., |d| d.child(why)),
        })
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .on_click(move |_, window, cx| act(Act::View(view.clone()), window, cx)))
        .into_any_element()
}

fn file(i: usize, f: &File, tools: &Tools, cx: &App) -> AnyElement {
    let t = cx.theme();
    let (act, wanted) = (tools.act.clone(), f.clone());
    let files = tools.files.borrow();
    let state = files.downloads.get(&f.path);
    let about = match state {
        Some(Progress::Running { received, total }) => match total.or(f.size.map(|s| s as u64)).filter(|t| *t > 0) {
            Some(t) => format!("{} %", (received * 100 / t).min(100)),
            None => size(*received as i64),
        },
        Some(Progress::Failed(_)) => "Not downloaded".into(),
        Some(Progress::Done(_)) => "Downloaded".into(),
        None => f.size.map(size).unwrap_or_default(),
    };
    let download = |id: &'static str, label: &'static str| {
        let (act, wanted) = (act.clone(), wanted.clone());
        Button::new((id, i)).ghost().xsmall().label(label).on_click(move |_, window, cx| act(Act::Download(wanted.clone()), window, cx))
    };
    let buttons = match state {
        Some(Progress::Running { .. }) => vec![],
        Some(Progress::Done(file)) => {
            let (act, file) = (act.clone(), file.clone());
            let show = Button::new(("show-file", i)).ghost().xsmall().label("Show in folder").on_click(move |_, window, cx| act(Act::ShowInFolder(file.clone()), window, cx));
            vec![show, download("download-again", "Download again")]
        }
        _ => vec![download("download", "Download").icon(IconName::ArrowDown)],
    };
    h_flex().self_start().max_w(px(LARGEST.0)).px_3().py_1p5().gap_2().rounded_md().border_1().border_color(t.border)
        .child(Icon::new(IconName::File).small().text_color(t.muted_foreground))
        .child(div().min_w_0().truncate().child(SharedString::from(f.name.clone())))
        .child(div().flex_none().text_xs().text_color(t.muted_foreground).child(about)).children(buttons)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn a_text_in_one_line_keeps_its_links_where_they_are() {
        let r = joined(&parse("- Read [the plan](https://example.com/p) and https://example.com"));
        let links: Vec<_> = r.spans.iter().filter(|s| s.style.target.is_some()).map(|s| &r.text[s.range.clone()]).collect();
        assert_eq!((r.text.as_str(), links), ("• Read the plan and https://example.com", vec!["the plan", "https://example.com"]));
    }

    #[test]
    fn pictures_fit_and_keep_their_shape() {
        let p = |width, height| fit(&Picture { path: String::new(), width, height });
        assert_eq!(p(480, 200), (480., 200.));
        assert_eq!(p(1200, 500), (480., 200.));
        assert_eq!(p(300, 900), (120., 360.));
        assert_eq!(p(40, 24), (40., 24.));
        assert_eq!(p(0, 0), (240., 160.));
    }
}
