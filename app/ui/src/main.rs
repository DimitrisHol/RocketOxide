#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod avatars;
mod banners;
mod content;
#[cfg(feature = "driver")]
mod events;
mod files;
mod fonts;
mod format;
mod icons;
mod looks;
mod popups;
mod previews;
mod rows;
mod settings;
mod taskbar;
mod themes;
mod titlebar;
mod window;
mod words;
mod zoom;

use gpui_kit::*;
use rocketoxide_core::engine::{self, Config, Trial};
use rocketoxide_core::store::Store;
use std::path::PathBuf;
use std::time::Duration;

/// Tests point this at a folder of their own.
fn data_folder() -> PathBuf {
    std::env::var_os("RO_DATA").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("RocketOxide")
    })
}

/// Five minutes. Tests don't wait that long.
fn trial_time() -> Duration {
    let test = if cfg!(feature = "driver") { std::env::var("RO_TRIAL_SECONDS").ok().and_then(|s| s.parse().ok()) } else { None };
    Duration::from_secs(test.unwrap_or(300))
}

/// The window with the chats. When it closes, the app ends.
struct Main(WindowId);

impl Global for Main {}

/// A window that a test drives stays behind the others and leaves the keyboard alone: someone may be working on this PC.
fn driven() -> bool {
    cfg!(feature = "driver") && std::env::var_os("GPUI_KIT_DRIVER").is_some() && std::env::var_os("GPUI_KIT_DRIVER_FOREGROUND").is_none()
}

fn main() {
    let settings = settings::Settings::load(&data_folder());
    // Set in settings.txt, or for one start only with --read-only.
    let trial = settings.trial().map(|server| Trial { server: server.to_owned(), time: trial_time() });
    let read_only = trial.is_some() || settings.read_only() || std::env::args().any(|a| a == "--read-only");
    let config = Config { data: data_folder(), remember: std::env::var_os("RO_FORGET_LOGIN").is_none(), read_only, trial };
    let database = config.database();
    let started = engine::start(config).and_then(|(handle, events, vault)| Ok((handle, events, Store::open(&database, &vault)?, Store::open(&database, &vault)?, vault)));
    let vault = started.as_ref().ok().map(|s| s.4.clone());

    gpui_kit::application().with_assets(icons::Icons(vault)).run(move |cx| {
        gpui_kit::init(cx);
        cx.set_global(settings);
        cx.set_app_identity(popups::APP, "RocketOxide");
        window::clear_pop_ups(cx);
        actions::bind_keys(cx);
        // One of our pop-ups may close without the app.
        cx.on_window_closed(|cx, id| if cx.try_global::<Main>().is_some_and(|m| m.0 != id) { banners::closed(id, cx) } else { cx.quit() }).detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(640.), px(400.))),
            // The app draws the bar itself. The title is for the taskbar and Alt+Tab.
            titlebar: Some(TitlebarOptions { title: Some("RocketOxide".into()), appears_transparent: true, ..Default::default() }),
            focus: !driven(),
            ..Default::default()
        };
        match started {
            Ok((engine, events, store, search, vault)) => gpui_kit::open_window(options, cx, move |window, cx| {
                cx.set_global(avatars::Photos::new(vault.clone()));
                themes::apply_saved(window, cx); // before the first picture, so no other theme flashes by
                looks::apply_saved(window, cx);
                if driven() {
                    taskbar::to_the_back(window);
                }
                #[cfg(feature = "driver")]
                events::listen(window, cx);
                window::minimize_on_key(window, cx);
                cx.set_global(Main(window.window_handle().window_id()));
                cx.new(|cx| window::ChatWindow::new(engine, events, store, search, files::Files::new(vault.folder().to_owned()), read_only, window, cx))
            }).detach_and_log_err(cx),
            Err(e) => {
                let why = SharedString::from(e.to_string());
                gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| window::Problem(why))).detach_and_log_err(cx)
            }
        }
    });
}
