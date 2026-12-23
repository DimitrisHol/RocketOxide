//! Mouse and keyboard for measuring, handed on as Windows would. The commands of the toolkit's own driver draw the
//! whole window every time, which hides what a movement of the mouse really costs. Only in test builds.

use gpui_kit::*;
use std::io::{BufRead as _, BufReader};
use std::net::TcpListener;
use tokio::sync::mpsc::unbounded_channel;

/// Takes lines from the first program that connects to the port in RO_EVENTS, on this PC only.
pub fn listen(window: &Window, cx: &mut App) {
    let Some(port) = std::env::var("RO_EVENTS").ok().and_then(|p| p.parse::<u16>().ok()) else { return };
    let (lines, mut events) = unbounded_channel();
    std::thread::spawn(move || {
        let Ok((from, _)) = TcpListener::bind(("127.0.0.1", port)).and_then(|server| server.accept()) else { return };
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    let window = window.window_handle();
    cx.spawn(async move |cx| while let Some(line) = events.recv().await {
        window.update(cx, |_, window, cx| send(&line, window, cx)).ok();
    }).detach();
}

/// `move x y`, `wheel x y down`, `click x y` or `key ctrl-k`.
fn send(line: &str, window: &mut Window, cx: &mut App) {
    let words: Vec<&str> = line.split(' ').collect();
    let number = |i: usize| px(words.get(i).and_then(|w| w.parse().ok()).unwrap_or(0.));
    let position = point(number(1), number(2));
    match words[0] {
        "move" => { window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx); }
        "wheel" => { window.dispatch_event(ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.), -number(3))), ..Default::default() }.to_platform_input(), cx); }
        "click" => {
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { position, button: MouseButton::Left, click_count: 1, ..Default::default() }), cx);
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { position, button: MouseButton::Left, click_count: 1, ..Default::default() }), cx);
        }
        "key" => if let Some(key) = words.get(1).and_then(|k| Keystroke::parse_with_os(k, cx.platform_info().os).ok()) {
            window.dispatch_keystroke(key, cx);
        },
        _ => {}
    }
}
