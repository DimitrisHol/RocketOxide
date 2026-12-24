//! Colour themes: Omarchy's files (MIT, see ../themes), how they become the toolkit's colours, and the list to pick from.

use crate::fonts;
use crate::icons::icon;
use crate::looks;
use crate::titlebar;
use crate::zoom::{self, unit};
use crate::settings::Settings;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, Theme, ThemeConfig, ThemeMode, ThemeRegistry};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;
use std::rc::Rc;

macro_rules! files {
    ($($slug:literal)*) => { [$(($slug, include_str!(concat!("../themes/", $slug, ".toml")))),*] };
}

const FILES: [(&str, &str); 24] = files!(
    "anduril-bluechip" "catppuccin" "catppuccin-latte" "ethereal" "everforest" "flexoki-light" "gruvbox" "hackerman"
    "jade-horse" "kanagawa" "last-horizon" "lumon" "lupine" "matte-black" "miasma" "nord"
    "retro-82" "ristretto" "rose-pine" "solitude" "starship" "tokyo-night" "vantablack" "white"
);

/// `None` follows Windows' light or dark setting.
type Choice = Option<usize>;

const FOLLOW: &str = "Follow Windows";

fn find(slug: &str) -> Choice {
    FILES.iter().position(|(s, _)| *s == slug)
}

fn name(choice: Choice) -> String {
    let Some(i) = choice else { return FOLLOW.into() };
    FILES[i].0.split('-').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

fn saved(cx: &App) -> Choice {
    Settings::get("theme", cx).and_then(find)
}

fn is_light(i: usize) -> bool {
    FILES[i].1.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| k.trim() == "mode" && v.trim() == "\"light\"")
}

fn favourites(cx: &App) -> Vec<usize> {
    Settings::get("favourite_themes", cx).unwrap_or("").split(',').filter_map(|s| find(s.trim())).collect()
}

/// One line of the list. A favourite is there twice: at the top, and in its own section.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Line {
    Title(&'static str),
    Theme { choice: Choice, on_top: bool },
}

fn lines(typed: &str, favourites: &[usize]) -> Vec<Line> {
    let fits = |c: Choice| name(c).to_lowercase().contains(typed);
    let mut out = vec![];
    if fits(None) {
        out.push(Line::Theme { choice: None, on_top: false });
    }
    let sections: [(&str, bool, &dyn Fn(usize) -> bool); 3] = [
        ("Favourites", true, &|i| favourites.contains(&i)),
        ("Light themes", false, &is_light),
        ("Dark themes", false, &|i| !is_light(i)),
    ];
    for (title, on_top, belongs) in sections {
        let themes: Vec<_> = (0..FILES.len()).filter(|i| belongs(*i) && fits(Some(*i))).map(|i| Line::Theme { choice: Some(i), on_top }).collect();
        if !themes.is_empty() {
            out.push(Line::Title(title));
            out.extend(themes);
        }
    }
    out
}

/// Where `line` is now. If it is gone, the same theme elsewhere, or else the first theme.
fn place(shown: &[Line], line: Option<Line>) -> usize {
    let theme = |l: &Line| match l { Line::Theme { choice, .. } => Some(*choice), _ => None };
    let same = line.and_then(|line| shown.iter().position(|l| *l == line).or_else(|| shown.iter().position(|l| theme(l) == theme(&line))));
    same.or_else(|| shown.iter().position(|l| theme(l).is_some())).unwrap_or(0)
}

// ---- colours

/// Red, green and blue from 0 to 1.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Rgb([f32; 3]);

const BLACK: Rgb = Rgb([0.; 3]);
const WHITE: Rgb = Rgb([1.; 3]);

impl Rgb {
    fn parse(hex: &str) -> Option<Self> {
        let n = u32::from_str_radix(hex.strip_prefix('#').filter(|h| h.len() == 6)?, 16).ok()?;
        Some(Self([16, 8, 0].map(|s| ((n >> s) & 255) as f32 / 255.)))
    }

    fn number(self) -> u32 {
        self.0.iter().fold(0, |n, c| n << 8 | (c * 255.).round() as u32)
    }

    fn hex(self) -> SharedString {
        format!("#{:06x}", self.number()).into()
    }

    /// This colour with `amount` of `other` in it.
    fn mix(self, other: Self, amount: f32) -> Self {
        // Rounded to what a screen can show, so that what is tested is what is painted.
        Self(std::array::from_fn(|i| ((self.0[i] + (other.0[i] - self.0[i]) * amount) * 255.).round() / 255.))
    }

    fn linear(self) -> [f32; 3] {
        self.0.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) })
    }

    /// Relative luminance, as WCAG defines it.
    fn luminance(self) -> f32 {
        let [r, g, b] = self.linear();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// How different two colours look (Oklab).
    fn distance(self, other: Self) -> f32 {
        let lab = |c: Self| {
            let [r, g, b] = c.linear();
            let l = (0.4122215 * r + 0.5363326 * g + 0.051446 * b).cbrt();
            let m = (0.2119035 * r + 0.6806995 * g + 0.1073970 * b).cbrt();
            let s = (0.0883025 * r + 0.2817188 * g + 0.6299787 * b).cbrt();
            [0.2104543 * l + 0.7936178 * m - 0.004072 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.0259040 * l + 0.7827718 * m - 0.8086758 * s]
        };
        lab(self).iter().zip(lab(other)).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
    }
}

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `colour`, moved towards `toward` (and past it to black or white if need be) until it stands out enough on every surface.
fn readable(colour: Rgb, surfaces: &[Rgb], least: f32, toward: Rgb) -> Rgb {
    let enough = |c: Rgb| surfaces.iter().all(|s| contrast(c, *s) >= least);
    let far = if surfaces[0].luminance() < 0.18 { WHITE } else { BLACK };
    let steps = |from: Rgb, to: Rgb| (0..=50).map(move |i| from.mix(to, i as f32 / 50.));
    steps(colour, toward).chain(steps(toward, far)).find(|c| enough(*c)).unwrap_or(far)
}

/// Status dots closer than this are too hard to tell apart.
const APART: f32 = 0.1;

fn apart(dots: [Rgb; 3]) -> bool {
    let [a, b, c] = dots;
    a.distance(b) >= APART && b.distance(c) >= APART && a.distance(c) >= APART
}

/// Some themes call a violet "green". Online, away and busy have to look the part.
fn as_named(green: Rgb, yellow: Rgb, red: Rgb) -> bool {
    let most = |c: Rgb, i: usize| c.0.iter().all(|v| *v <= c.0[i]);
    most(green, 1) && most(red, 0) && yellow.0[2] < yellow.0[0].min(yellow.0[1])
}

/// The colours one theme ends up with on screen.
struct Palette {
    dark: bool,
    background: Rgb,
    side: Rgb,
    selected: Rgb,
    hover: Rgb,
    foreground: Rgb,
    muted: Rgb,
    muted_background: Rgb,
    border: Rgb,
    input: Rgb,
    accent: Rgb,
    caret: Rgb,
    success: Rgb,
    warning: Rgb,
    danger: Rgb,
}

/// How strongly the warning colour tints a found word and a marked message, as rows.rs and window.rs draw them.
pub const FOUND: f32 = 0.28;
const MARKED: f32 = 0.18;

impl Palette {
    fn new(file: &str) -> Self {
        let values: std::collections::HashMap<&str, &str> = file.lines()
            .filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim().trim_matches('"'))).collect();
        let get = |key: &str| values.get(key).and_then(|v| Rgb::parse(v)).unwrap_or(Rgb([0.5; 3]));
        let dark = values.get("mode") != Some(&"light");
        let background = get("background");
        let far = if dark { WHITE } else { BLACK };
        let base = get("foreground");

        // The side list has to stand apart from the chat.
        let side = Some(get("dark_background")).filter(|s| contrast(*s, background) >= 1.06).unwrap_or_else(|| background.mix(base, 0.06));
        let text = readable(base, &[background, side], 7., far);
        let selected = readable_surface(get("selection"), side, 1.25, text);
        let hover = readable_surface(side.mix(selected, 0.5), side, 1.1, text);
        let surfaces = [background, side, selected, hover];

        // The dots, and the tints made from them.
        let dot = |c: Rgb| readable(c, &surfaces, 3., text);
        let button = |c: Rgb| readable(dot(c), &[background], 4.5, text);
        let (mut success, mut warning, mut danger) = (dot(get("green")), dot(get("yellow")), button(get("red")));
        if !apart([success, warning, danger]) || !as_named(success, warning, danger) {
            let plain = |on_dark: &str, on_light: &str| Rgb::parse(if dark { on_dark } else { on_light }).unwrap_or(base);
            (success, warning, danger) = (dot(plain("#4cc968", "#1a7f37")), dot(plain("#f2c14e", "#9a6700")), button(plain("#ff6470", "#c21f3a")));
        }
        let accent = button(get("accent"));

        let muted_background = background.mix(text, 0.08);
        let marked = background.mix(warning, MARKED);
        let found = [side, selected, hover].map(|s| s.mix(warning, FOUND));
        let foreground = readable(text, &[background, side, selected, hover, muted_background, marked, found[0], found[1], found[2]], 4.5, far);
        let input = readable(get("muted"), &[background, side], 3., foreground);
        // A dark theme fills text fields with a little of their border colour.
        let fields = if dark { [background.mix(input, 0.3), side.mix(input, 0.3)] } else { [background, background] };
        let muted = readable(get("dark_foreground"), &[background, side, selected, hover, marked, muted_background, fields[0], fields[1]], 4.5, foreground);
        let border = readable(background.mix(get("muted"), 0.6), &[background, side], 1.25, foreground);

        Self {
            dark, background, side, selected, hover, foreground, muted, muted_background, border, input, accent, success, warning, danger,
            caret: readable(get("accent"), &[background, side, fields[0], fields[1]], 3., foreground),
        }
    }

    fn config(&self, name: String) -> ThemeConfig {
        let mut config = ThemeConfig::default();
        config.name = name.into();
        config.mode = if self.dark { ThemeMode::Dark } else { ThemeMode::Light };
        let c = &mut config.colors;
        let set = |field: &mut Option<SharedString>, colour: Rgb| *field = Some(colour.hex());
        set(&mut c.background, self.background);
        set(&mut c.foreground, self.foreground);
        set(&mut c.border, self.border);
        set(&mut c.input, self.input);
        // A switch that is off. The toolkit's own choice is nearly the page's colour.
        set(&mut c.switch, self.input);
        set(&mut c.ring, self.accent);
        set(&mut c.caret, self.caret);
        set(&mut c.link, self.accent);
        set(&mut c.selection, self.selected);
        set(&mut c.muted, self.muted_background);
        set(&mut c.muted_foreground, self.muted);
        for (fill, on_it, colour) in [
            (&mut c.primary, &mut c.primary_foreground, self.accent),
            (&mut c.danger, &mut c.danger_foreground, self.danger),
            (&mut c.success, &mut c.success_foreground, self.success),
            (&mut c.warning, &mut c.warning_foreground, self.warning),
        ] {
            set(fill, colour);
            set(on_it, self.background);
        }
        set(&mut c.sidebar, self.side);
        set(&mut c.sidebar_foreground, self.foreground);
        set(&mut c.sidebar_border, self.border);
        set(&mut c.list_hover, self.hover);
        set(&mut c.popover, self.background);
        set(&mut c.popover_foreground, self.foreground);
        // Hovered ghost buttons, such as "Log out".
        set(&mut c.accent, self.selected);
        set(&mut c.accent_foreground, self.foreground);
        set(&mut c.secondary, self.hover);
        set(&mut c.secondary_foreground, self.foreground);
        c.scrollbar = Some("#00000000".into());
        c.scrollbar_thumb = Some(format!("{}80", self.muted.hex()).into());
        c.scrollbar_thumb_hover = Some(self.muted.hex());
        config
    }

    fn swatches(&self) -> [Rgb; 5] {
        [self.background, self.foreground, self.accent, self.success, self.danger]
    }
}

/// A background such as the selected row: visible against `side`, by leaning towards the text colour.
fn readable_surface(colour: Rgb, side: Rgb, least: f32, text: Rgb) -> Rgb {
    (0..=50).map(|i| colour.mix(text, i as f32 / 50.)).find(|c| contrast(*c, side) >= least).unwrap_or(text)
}

// ---- putting a theme on screen

fn apply(choice: Choice, window: &mut Window, cx: &mut App) {
    colour(choice, window, cx);
    zoom::apply_saved(cx);
    fonts::apply_saved(cx);
}

fn colour(choice: Choice, window: &mut Window, cx: &mut App) {
    let Some(i) = choice else {
        let registry = ThemeRegistry::global(cx);
        let light = with_switch(registry.default_light_theme(), WINDOWS_LIGHT);
        let dark = with_switch(registry.default_dark_theme(), WINDOWS_DARK);
        let theme = Theme::global_mut(cx);
        (theme.light_theme, theme.dark_theme) = (light, dark);
        return Theme::sync_system_appearance(Some(window), cx);
    };
    let palette = Palette::new(FILES[i].1);
    let config = Rc::new(palette.config(name(choice)));
    Theme::update(cx, |theme| theme.apply_config(&config));
    // The toolkit makes a configured selected row see-through, so it is set again. In a step of
    // its own, or the toolkit would take an unchanged colour for one that was never set.
    Theme::update(cx, |theme| theme.list_active = rgb(palette.selected.number()).into());
}

/// A switch that is off, on the toolkit's own light and dark themes, which "Follow Windows" uses.
const WINDOWS_LIGHT: &str = "#8a8a8a";
const WINDOWS_DARK: &str = "#6b6b6b";

fn with_switch(theme: &Rc<ThemeConfig>, colour: &'static str) -> Rc<ThemeConfig> {
    let mut theme = theme.as_ref().clone();
    theme.colors.switch = Some(colour.into());
    Rc::new(theme)
}

/// Puts the chosen theme on screen: at the start, and again when Windows switches between light and dark.
pub fn apply_saved(window: &mut Window, cx: &mut App) {
    apply(saved(cx), window, cx);
}

// ---- the list to pick from

actions!(rocketoxide, [PickTheme, NextTheme, PreviousTheme, FavouriteTheme, CancelThemes]);

pub fn keys() -> [KeyBinding; 5] {
    [
        KeyBinding::new("ctrl-t", PickTheme, None),
        KeyBinding::new("escape", CancelThemes, Some("Themes > Input")),
        KeyBinding::new("down", NextTheme, Some("Themes > Input")),
        KeyBinding::new("up", PreviousTheme, Some("Themes > Input")),
        KeyBinding::new("ctrl-f", FavouriteTheme, Some("Themes > Input")),
    ]
}

struct Open {
    /// What to go back to.
    was: Choice,
    shown: Vec<Line>,
    /// The line the keys have reached.
    chosen: usize,
    focus_before: Option<FocusHandle>,
}

/// Draws nothing until it is opened, and then lies over the whole window.
pub struct Picker {
    open: Option<Open>,
    filter: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 2],
}

const LINE: f32 = 30.;

impl Open {
    fn choice(&self) -> Option<Choice> {
        match self.shown.get(self.chosen) {
            Some(Line::Theme { choice, .. }) => Some(*choice),
            _ => None,
        }
    }
}

impl Picker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Type to filter"));
        let typed = cx.subscribe_in(&filter, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::Change => this.narrow(window, cx),
            InputEvent::PressEnter { .. } => this.keep(window, cx),
            _ => {}
        });
        // The keyboard went elsewhere, to the search box for example.
        let left = cx.on_blur(&filter.focus_handle(cx), window, |this, window, cx| {
            if window.is_window_active() && let Some(open) = this.open.take() {
                apply(open.was, window, cx);
                cx.notify();
            }
        });
        // Ctrl+T works wherever the keyboard is, the login page included.
        let (me, handle) = (cx.weak_entity(), window.window_handle());
        let app: &mut App = cx;
        app.on_action(move |_: &PickTheme, cx: &mut App| {
            let me = me.clone();
            cx.defer(move |cx| {
                handle.update(cx, |_, window, cx| me.update(cx, |this, cx| this.open(window, cx)).ok()).ok();
            });
        });
        Self { open: None, filter, scroll: UniformListScrollHandle::new(), _subscriptions: [typed, left] }
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_some() {
            return;
        }
        let was = saved(cx);
        let shown = lines("", &favourites(cx));
        let chosen = place(&shown, Some(Line::Theme { choice: was, on_top: true }));
        self.open = Some(Open { was, shown, chosen, focus_before: window.focused(cx) });
        self.filter.update(cx, |f, cx| {
            f.set_value("", window, cx);
            f.focus(window, cx);
        });
        self.scroll.scroll_to_item(chosen, ScrollStrategy::Center);
        cx.notify();
    }

    /// Shows the theme on the line the keys have reached.
    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        if let Some(choice) = open.choice() {
            self.scroll.scroll_to_item(open.chosen, ScrollStrategy::Center);
            apply(choice, window, cx);
        }
        cx.notify();
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let mut next = open.chosen;
        while let Some(line) = next.checked_add_signed(by).and_then(|i| { next = i; open.shown.get(i) }) {
            if matches!(line, Line::Theme { .. }) {
                open.chosen = next;
                return self.preview(window, cx);
            }
        }
    }

    fn narrow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list_again(cx);
        self.preview(window, cx);
    }

    fn list_again(&mut self, cx: &mut Context<Self>) {
        let shown = lines(self.filter.read(cx).value().to_lowercase().trim(), &favourites(cx));
        let Some(open) = &mut self.open else { return };
        open.chosen = place(&shown, open.shown.get(open.chosen).copied());
        open.shown = shown;
        self.scroll.scroll_to_item(open.chosen, ScrollStrategy::Center);
        cx.notify();
    }

    /// Adds a theme to the favourites, or takes it out. The theme being tried stays the same.
    fn favourite(&mut self, theme: usize, cx: &mut Context<Self>) {
        let mut list = favourites(cx);
        if list.contains(&theme) { list.retain(|i| *i != theme) } else { list.push(theme) }
        Settings::set("favourite_themes", &list.iter().map(|i| FILES[*i].0).collect::<Vec<_>>().join(","), cx);
        self.list_again(cx);
    }

    fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.open.as_ref().and_then(Open::choice) else { return };
        Settings::set("theme", choice.map_or("windows", |i| FILES[i].0), cx);
        apply(choice, window, cx);
        self.close(window, cx);
    }

    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        apply(open.was, window, cx);
        self.close(window, cx);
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
        let (choice, on_top) = match line {
            Line::Theme { choice, on_top } => (choice, on_top),
            Line::Title(title) => return div().relative().h(unit(LINE)).w_full().px_4().flex().items_end().pb_1()
                .when(i > 0, |d| d.child(div().absolute().top(px(5.)).left_2().right_2().h(px(1.)).bg(t.border)))
                .child(div().text_xs().font_semibold().text_color(t.muted_foreground).child(title)).into_any_element(),
        };
        let favourite = choice.is_some_and(|c| favourites(cx).contains(&c));
        let colours = choice.map(|c| Palette::new(FILES[c].1).swatches());
        let row = h_flex().id(SharedString::from(format!("{}-{}", if on_top { "favourite" } else { "theme" }, choice.map_or("windows", |c| FILES[c].0))))
            .role(Role::Button).aria_label(name(choice))
            .group("theme").h(unit(LINE)).w_full().px_2().gap_2().rounded_md().text_sm().cursor_pointer()
            .when(i == open.chosen, |d| d.bg(t.list_active)).when(i != open.chosen, |d| d.hover(|d| d.bg(t.list_hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(open) = &mut this.open {
                    open.chosen = i;
                }
                this.keep(window, cx);
            }))
            .child(div().w(px(16.)).flex_none().when(choice == open.was, |d| d.child(Icon::new(IconName::Check).small())))
            .child(div().flex_1().min_w_0().truncate().child(name(choice)))
            .when_some(choice, |d, c| d.child(div().when(!favourite && i != open.chosen, |d| d.invisible().group_hover("theme", |d| d.visible()))
                .child(Button::new("star").ghost().xsmall().tooltip(if favourite { "Remove from favourites (Ctrl+F)" } else { "Add to favourites (Ctrl+F)" })
                    .icon(Icon::new(IconName::Star).text_color(if favourite { t.warning } else { t.muted_foreground }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation(); // a click on the line itself picks the theme
                        this.favourite(c, cx);
                    })))))
            .children(colours.into_iter().flatten().map(|c| div().size(px(12.)).flex_none().rounded_sm().border_1().border_color(t.input).bg(rgb(c.number()))));
        div().w_full().px_2().child(row.test_support()).into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = &self.open else { return div().absolute() };
        let t = cx.theme();
        let height = (open.shown.len() as f32 * LINE * zoom::scale(window)).min(f32::from(window.viewport_size().height) - 235. * zoom::scale(window) - titlebar::HIGH).max(LINE);
        let lines = uniform_list("themes", open.shown.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.draw_line(i, cx)).collect::<Vec<_>>()))
            .track_scroll(&self.scroll).h(px(height));
        let panel = v_flex().w(unit(320.)).py_2().gap_1().rounded_lg().border_1().border_color(t.input).shadow_lg()
            .bg(t.sidebar).text_color(t.foreground).occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.cancel(window, cx)))
            .child(div().px_2().child(Input::new(&self.filter).id("theme-filter").small().aria_label("Filter themes")))
            .child(lines)
            .child(div().px_4().text_xs().text_color(t.muted_foreground).child(if open.shown.is_empty() { "No theme has that name" } else { "Enter: use   Ctrl+F: favourite   Esc: cancel" }))
            .child(v_flex().mt_1().mx_2().px_2().pt_2().gap_1().border_t_1().border_color(t.border)
                .child(div().text_xs().font_semibold().text_color(t.muted_foreground).child("App icon"))
                .child(looks::choices(cx)));
        // Off to the right, so that the chat list and the messages show the theme being tried.
        div().absolute().top_0().left_0().size_full().flex().items_start().justify_end().p_4().occlude().key_context("Themes")
            .on_action(cx.listener(|this, _: &NextTheme, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTheme, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &FavouriteTheme, _, cx| if let Some(theme) = this.open.as_ref().and_then(Open::choice).flatten() { this.favourite(theme, cx) }))
            .on_action(cx.listener(|this, _: &CancelThemes, window, cx| this.cancel(window, cx)))
            .child(panel)
    }
}

pub fn button(picker: &Entity<Picker>, words: bool) -> Button {
    let picker = picker.clone();
    Button::new("theme").ghost().xsmall().icon(icon("palette")).accessibility_label("Theme")
        .map(|b| if words { b.label("Theme").tooltip("Ctrl+T") } else { b.tooltip("Theme (Ctrl+T)") })
        .on_click(move |_, window, cx| picker.update(cx, |p, cx| p.open(window, cx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn every_file_is_read_in_full() {
        for (slug, file) in FILES {
            for key in ["accent", "selection", "muted", "background", "dark_background", "foreground", "dark_foreground", "red", "yellow", "green"] {
                let line = file.lines().find(|l| l.split('=').next().map(str::trim) == Some(key));
                assert!(line.and_then(|l| Rgb::parse(l.split_once('=')?.1.trim().trim_matches('"'))).is_some(), "{slug}: {key}");
            }
        }
        assert_eq!(name(find("tokyo-night")), "Tokyo Night");
        assert!(!Palette::new(FILES[find("white").unwrap()].1).dark);
    }

    #[test]
    fn every_theme_can_be_read() {
        let mut wrong = vec![];
        for (slug, file) in FILES {
            let p = Palette::new(file);
            let mut need = |what: &str, a: Rgb, b: Rgb, least: f32| if contrast(a, b) < least {
                wrong.push(format!("{slug}: {what} {:.2} < {least}", contrast(a, b)));
            };
            let marked = p.background.mix(p.warning, MARKED);
            need("text", p.foreground, p.background, 7.);
            need("text on the side list", p.foreground, p.side, 7.);
            for (surface, s) in [("background", p.background), ("side", p.side), ("selected", p.selected), ("hover", p.hover), ("marked", marked)] {
                need(&format!("text on {surface}"), p.foreground, s, 4.5);
                need(&format!("muted text on {surface}"), p.muted, s, 4.5);
                need(&format!("success on {surface}"), p.success, s, if s == marked { 2.5 } else { 3. });
                need(&format!("warning on {surface}"), p.warning, s, if s == marked { 2.5 } else { 3. });
                need(&format!("danger on {surface}"), p.danger, s, if s == marked { 2.5 } else { 3. });
            }
            for s in [p.side, p.selected, p.hover] {
                need("text on a found word", p.foreground, s.mix(p.warning, FOUND), 4.5);
            }
            // Text on primary and danger is the background colour, and danger is also used as text.
            need("primary", p.accent, p.background, 4.5);
            need("danger", p.danger, p.background, 4.5);
            need("input border", p.input, p.background, 3.);
            need("input border on the side list", p.input, p.side, 3.);
            need("caret", p.caret, p.background, 3.);
            // A switch that is off, and its knob, which has the background's colour.
            let switch = p.config(slug.into()).colors.switch.and_then(|c| Rgb::parse(&c)).unwrap();
            need("switch that is off", switch, p.background, 3.);
            need("switch that is off on the side list", switch, p.side, 3.);
            need("selected row", p.selected, p.side, 1.25);
            need("hovered row", p.hover, p.side, 1.1);
            need("side list", p.side, p.background, 1.05);
            need("divider", p.border, p.background, 1.25);
            if !apart([p.success, p.warning, p.danger]) {
                wrong.push(format!("{slug}: the status dots look alike"));
            }
            if !as_named(p.success, p.warning, p.danger) {
                wrong.push(format!("{slug}: the status dots are not green, amber and red"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        // The backgrounds of the toolkit's own two themes.
        for (switch, page) in [(WINDOWS_LIGHT, "#ffffff"), (WINDOWS_DARK, "#0a0a0a")] {
            assert!(contrast(Rgb::parse(switch).unwrap(), Rgb::parse(page).unwrap()) >= 3.);
        }
    }

    #[test]
    fn favourites_come_first_and_stay_in_their_section() {
        let (nord, white) = (find("nord").unwrap(), find("white").unwrap());
        let all = lines("", &[nord, white]);
        let titles: Vec<_> = all.iter().enumerate().filter_map(|(i, l)| match l { Line::Title(t) => Some((i, *t)), _ => None }).collect();
        assert_eq!(titles, [(1, "Favourites"), (4, "Light themes"), (10, "Dark themes")]);
        assert_eq!(all.len(), 1 + 3 + 2 + FILES.len());
        for (i, (_, file)) in FILES.iter().enumerate() {
            assert_eq!(is_light(i), !Palette::new(file).dark);
        }
        assert_eq!(lines("nord", &[]), [Line::Title("Dark themes"), Line::Theme { choice: Some(nord), on_top: false }]);
        // Taken out of the favourites, the same theme stays chosen, further down.
        let at = place(&lines("", &[white]), Some(Line::Theme { choice: Some(nord), on_top: true }));
        assert_eq!(lines("", &[white])[at], Line::Theme { choice: Some(nord), on_top: false });
        assert_eq!(place(&lines("nord", &[]), None), 1, "never a title");
        assert!(lines("no such theme", &[]).is_empty());
    }

    #[test]
    fn an_unknown_name_follows_windows() {
        assert_eq!(find("no-such-theme"), None);
        assert_eq!(find("windows"), None);
        assert_eq!(name(None), FOLLOW);
    }

    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast(BLACK, WHITE) - 21.).abs() < 0.01);
        assert!((contrast(Rgb::parse("#777777").unwrap(), WHITE) - 4.48).abs() < 0.01);
        assert!(contrast(readable(WHITE, &[WHITE], 4.5, BLACK), WHITE) >= 4.5);
    }
}
