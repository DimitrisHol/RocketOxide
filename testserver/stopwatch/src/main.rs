//! A stopwatch for any app's window. Windows hands over each picture it puts together for the window, with the time it
//! did so, and this says how much of the final picture each one already showed. It knows nothing about the app inside,
//! so two apps are measured the same way. Times count from the same clock as Node's `process.hrtime`.
//!
//! Reads one command a line and answers each with one line of JSON. Positions are pixels inside the window.
//! `watch pid ms`: wait for that program's window. `record`, `stop`: keep pictures or stop. `settle x y w h calm max at`: wait until
//! that part has changed since `at` and then stood still for `calm` ms, or until `max` ms are over. With 0 for `at` it need not change.
//! `progress x y w h at`: for each picture, after how many ms it came, how much of the change in that part was done, and how many
//! points were still different from the last picture. `frames at`: when the pictures came. `shot file`: the last picture. `shots folder at`: all of them.
//! `front`: bring the window to the front. `click x y`, `move x y`, `wheel x y down`, `wheels x y down times ms`, `key ctrl-k`,
//! `type a` (as key presses), `text a` (as finished characters): real input, refused unless that window is in front, so that it never lands in another program.

use std::io::{BufRead as _, Write as _};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*, Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute}, Dxgi::IDXGIDevice, Gdi::ClientToScreen};
use windows::Win32::System::{Performance::{QueryPerformanceCounter, QueryPerformanceFrequency}, Threading::{AttachThreadInput, GetCurrentThreadId}};
use windows::Win32::System::WinRT::{Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess}, Graphics::Capture::IGraphicsCaptureItemInterop, RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::{HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext}, Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
use windows::core::{BOOL, Interface as _, Result, factory};

/// Grey values at half the size, and when Windows had the picture ready, in units of 100 ns.
#[derive(Clone)]
struct Frame { at: i64, width: usize, height: usize, grey: Vec<u8> }

#[derive(Default)]
struct Seen { recording: bool, over: bool, last: Option<Arc<Frame>>, frames: Vec<Arc<Frame>> }

/// Pictures kept at once, about 400 MB. A recording that needs more says so instead of leaving some out.
const MOST: usize = 1500;

fn now() -> i64 {
    let (mut count, mut a_second) = (0, 0);
    unsafe { QueryPerformanceCounter(&mut count).ok(); QueryPerformanceFrequency(&mut a_second).ok(); }
    (count as i128 * 10_000_000 / a_second as i128) as i64
}

fn window_of(pid: u32) -> Option<HWND> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut (u32, Option<HWND>)) };
        let (mut pid, mut r) = (0, RECT::default());
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)); GetWindowRect(window, &mut r).ok(); }
        if pid == found.0 && unsafe { IsWindowVisible(window) }.as_bool() && r.right - r.left > 400 && r.bottom - r.top > 300 { found.1 = Some(window); return false.into(); }
        true.into()
    }
    let mut found = (pid, None);
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)).ok(); }
    found.1
}

/// Where the inside of the window begins in its pictures, which have the title bar and the frame too.
fn inside(window: HWND) -> (i32, i32) {
    let (mut p, mut r) = (POINT::default(), RECT::default());
    unsafe { ClientToScreen(window, &mut p).ok().ok(); DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).ok(); }
    (p.x - r.left, p.y - r.top)
}

/// Collects the window's pictures until told to end. Windows sends one only when something in the window changed.
fn collect(window: HWND, seen: &Mutex<Seen>, end: &AtomicBool) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok(); }
    let (mut device, mut context) = (None, None);
    unsafe { D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?; }
    let (device, context) = (device.unwrap(), context.unwrap());
    let shared: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? }.cast()?;
    let item: GraphicsCaptureItem = unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(window)? };
    let mut size = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&shared, DirectXPixelFormat::B8G8R8A8UIntNormalized, 4, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    session.SetIsCursorCaptureEnabled(false).ok();
    session.StartCapture()?;
    let mut copy: Option<(ID3D11Texture2D, u32, u32)> = None;
    while !end.load(Ordering::Relaxed) {
        let Ok(frame) = pool.TryGetNextFrame() else { std::thread::sleep(Duration::from_millis(1)); continue };
        let (at, is) = (frame.SystemRelativeTime()?.Duration, frame.ContentSize()?);
        let texture: ID3D11Texture2D = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
        let mut d = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut d); }
        if copy.as_ref().is_none_or(|c| (c.1, c.2) != (d.Width, d.Height)) {
            let d = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d };
            let mut t = None;
            unsafe { device.CreateTexture2D(&d, None, Some(&mut t))?; }
            copy = Some((t.unwrap(), d.Width, d.Height));
        }
        let (staging, w, h) = copy.as_ref().unwrap();
        let (width, height) = ((*w).min(is.Width.max(0) as u32) as usize / 2, (*h).min(is.Height.max(0) as u32) as usize / 2);
        let mut grey = Vec::with_capacity(width * height);
        unsafe {
            context.CopyResource(staging, &texture);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..height {
                let row = |y: usize| std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), width * 8);
                let (a, b) = (row(y * 2), row(y * 2 + 1));
                // Green counts most for how bright something looks, and red and blue make coloured parts differ too.
                let light = |p: &[u8]| p[0] as u32 + 2 * p[1] as u32 + p[2] as u32 + p[4] as u32 + 2 * p[5] as u32 + p[6] as u32;
                grey.extend(a.chunks_exact(8).zip(b.chunks_exact(8)).map(|(a, b)| ((light(a) + light(b)) / 16) as u8));
            }
            context.Unmap(staging, 0);
        }
        frame.Close()?;
        if (is.Width, is.Height) != (size.Width, size.Height) {
            size = is;
            pool.Recreate(&shared, DirectXPixelFormat::B8G8R8A8UIntNormalized, 4, size)?;
        }
        let frame = Arc::new(Frame { at, width, height, grey });
        let mut seen = seen.lock().unwrap();
        // An app may hand over the same picture again. Nothing moved then, so it doesn't count.
        if seen.last.as_ref().is_some_and(|l| l.width == frame.width && l.grey == frame.grey) { continue; }
        if seen.recording && seen.frames.len() < MOST { seen.frames.push(frame.clone()) } else if seen.recording { seen.over = true }
        seen.last = Some(frame);
    }
    session.Close()?;
    pool.Close()
}

/// How many points in that part of two pictures differ enough to see it.
fn differ(a: &Frame, b: &Frame, [x, y, w, h]: [usize; 4]) -> usize {
    if (a.width, a.height) != (b.width, b.height) { return w * h; }
    (y..(y + h).min(a.height)).map(|y| {
        let r = y * a.width + x.min(a.width)..y * a.width + (x + w).min(a.width);
        a.grey[r.clone()].iter().zip(&b.grey[r]).filter(|(a, b)| a.abs_diff(**b) > 16).count()
    }).sum()
}

/// For every picture after `at`: after how many ms it came, how much of the change that part went through was done, and
/// how many points were still different from the last picture. Also how many points changed in all.
fn progress(frames: &[Arc<Frame>], part: [usize; 4], at: i64) -> Option<(usize, Vec<(f64, f64, usize)>)> {
    let (before, last) = (frames.iter().rev().find(|f| f.at <= at).or(frames.first())?, frames.last()?);
    let all = differ(before, last, part);
    Some((all, frames.iter().filter(|f| f.at > at).map(|f| {
        let left = differ(f, last, part);
        ((f.at - at) as f64 / 10_000., if all == 0 { 1. } else { 1. - left as f64 / all as f64 }, left)
    }).collect()))
}

/// Whether that part has changed since `at` (0: no matter) and then stood still for `calm`. A few points don't count.
fn resting(frames: &[Arc<Frame>], part: [usize; 4], at: i64, now: i64, calm: i64) -> bool {
    let (Some(first), Some(last)) = (frames.first(), frames.last()) else { return false };
    let moved = |a: &Frame| differ(a, last, part) > part[2] * part[3] / 2000;
    let changed = at == 0 || moved(frames.iter().rev().find(|f| f.at <= at).unwrap_or(first));
    let since = frames.iter().rposition(|f| moved(f)).map_or(first.at, |i| frames[i + 1].at);
    changed && now - since >= calm
}

fn save(f: &Frame, file: &str) -> bool {
    let mut out = format!("P5\n{} {}\n255\n", f.width, f.height).into_bytes();
    out.extend(&f.grey);
    std::fs::write(file, out).is_ok()
}

fn input(list: &[INPUT]) { unsafe { SendInput(list, size_of::<INPUT>() as i32); } }

fn mouse(x: i32, y: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x, dy: y, mouseData: data as u32, dwFlags: flags, ..Default::default() } } }
}

fn key(code: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(code), wScan: scan, dwFlags: flags, ..Default::default() } } }
}

/// The input for a command, with positions on the screen.
fn wanted(window: HWND, words: &[&str]) -> Option<Vec<INPUT>> {
    let number = |i: usize| words.get(i).and_then(|w| w.parse::<f64>().ok()).map(|n| n.round() as i32);
    let there = || {
        let mut p = POINT { x: number(1)?, y: number(2)? };
        unsafe { ClientToScreen(window, &mut p).ok().ok()?; }
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        Some(mouse((p.x * 65536 + w / 2) / w, (p.y * 65536 + h / 2) / h, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE))
    };
    Some(match words[0] {
        "move" => vec![there()?],
        "click" => vec![there()?, mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN), mouse(0, 0, 0, MOUSEEVENTF_LEFTUP)],
        "wheel" | "wheels" => vec![there()?, mouse(0, 0, -number(3)?, MOUSEEVENTF_WHEEL)],
        // The keys a person would press for it, with their place on the keyboard, in the language that window has now.
        "type" => {
            let layout = unsafe { GetKeyboardLayout(GetWindowThreadProcessId(window, None)) };
            let mut list = Vec::new();
            for c in words.get(1)?.encode_utf16() {
                let code = unsafe { VkKeyScanExW(c, layout) };
                if !(0..256).contains(&code) { return None; } // needs Shift, or is not on this keyboard
                let place = unsafe { MapVirtualKeyExW(code as u32, MAPVK_VK_TO_VSC, Some(layout)) } as u16;
                list.extend([key(code as u16, place, Default::default()), key(code as u16, place, KEYEVENTF_KEYUP)]);
            }
            list
        }
        "text" => words.get(1)?.encode_utf16().flat_map(|c| [key(0, c, KEYEVENTF_UNICODE), key(0, c, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]).collect(),
        "key" => {
            let codes: Vec<u16> = words.get(1)?.split('-').map(|k| match k {
                "ctrl" => VK_CONTROL.0, "enter" => VK_RETURN.0, "escape" => VK_ESCAPE.0, "backspace" => VK_BACK.0, "space" => VK_SPACE.0,
                k => k.to_ascii_uppercase().bytes().next().unwrap_or(0) as u16,
            }).collect();
            codes.iter().map(|c| key(*c, 0, Default::default())).chain(codes.iter().rev().map(|c| key(*c, 0, KEYEVENTF_KEYUP))).collect()
        }
        _ => return None,
    })
}

fn main() {
    // Held for as long as this runs. If only the collecting threads had it, Windows would unload the capture service
    // between two windows, and the next one would run into memory that is gone.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok(); SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).ok(); }
    let (mut window, mut seen, mut end) = (HWND::default(), Arc::new(Mutex::new(Seen::default())), Arc::new(AtomicBool::new(true)));
    for line in std::io::stdin().lock().lines().map_while(std::result::Result::ok) {
        let words: Vec<&str> = line.split(' ').collect();
        let number = |i: usize| words.get(i).and_then(|w| w.parse::<f64>().ok()).unwrap_or(0.);
        let part = || {
            let (left, top) = inside(window);
            [(number(1) as i32 + left).max(0) as usize / 2, (number(2) as i32 + top).max(0) as usize / 2, number(3) as usize / 2, number(4) as usize / 2]
        };
        let since = |at: i64| (at as f64 - number(words.len() - 1)) / 10_000.;
        let answer = match words[0] {
            "now" => format!(r#"{{"at":{}}}"#, now()),
            "watch" => {
                end.store(true, Ordering::Relaxed);
                let until = Instant::now() + Duration::from_millis(number(2) as u64);
                let found = loop {
                    if let Some(w) = window_of(number(1) as u32) { break Some(w); }
                    if Instant::now() > until { break None; }
                    std::thread::sleep(Duration::from_millis(2));
                };
                match found {
                    None => r#"{"error":"no window"}"#.to_owned(),
                    Some(w) => {
                        window = w;
                        seen = Arc::new(Mutex::new(Seen { recording: true, ..Default::default() }));
                        end = Arc::new(AtomicBool::new(false));
                        let (handle, seen, end) = (w.0 as isize, seen.clone(), end.clone());
                        std::thread::spawn(move || if let Err(e) = collect(HWND(handle as *mut _), &seen, &end) { eprintln!("{e}"); });
                        let mut r = RECT::default();
                        unsafe { GetClientRect(window, &mut r).ok(); }
                        format!(r#"{{"at":{},"width":{},"height":{}}}"#, now(), r.right, r.bottom)
                    }
                }
            }
            "record" => { let mut s = seen.lock().unwrap(); s.over = false; s.frames = s.last.iter().cloned().collect(); s.recording = true; format!(r#"{{"at":{}}}"#, now()) }
            "stop" => { let mut s = seen.lock().unwrap(); s.recording = false; format!(r#"{{"frames":{}}}"#, s.frames.len()) }
            "settle" => {
                let (part, calm, until) = (part(), number(5) as i64 * 10_000, Instant::now() + Duration::from_millis(number(6) as u64));
                let settled = loop {
                    let frames = seen.lock().unwrap().frames.clone();
                    if resting(&frames, part, number(7) as i64, now(), calm) { break true; }
                    if Instant::now() > until { break false; }
                    std::thread::sleep(Duration::from_millis(50));
                };
                format!(r#"{{"settled":{settled}}}"#)
            }
            "progress" => {
                let (s, part) = (seen.lock().unwrap(), part());
                match progress(&s.frames, part, number(5) as i64) {
                    _ if s.over => r#"{"error":"too many pictures"}"#.to_owned(),
                    Some((changed, list)) => format!(r#"{{"changed":{changed},"of":{},"progress":[{}]}}"#, part[2] * part[3], list.iter().map(|(at, p, left)| format!("[{at:.2},{p:.4},{left}]")).collect::<Vec<_>>().join(",")),
                    None => r#"{"error":"no pictures. Is the screen on?"}"#.to_owned(),
                }
            }
            "frames" => format!(r#"{{"frames":[{}]}}"#, seen.lock().unwrap().frames.iter().map(|f| format!("{:.2}", since(f.at))).collect::<Vec<_>>().join(",")),
            "shot" => match &seen.lock().unwrap().last {
                Some(f) => { let (x, y) = inside(window); format!(r#"{{"saved":{},"left":{x},"top":{y}}}"#, save(f, line[5..].trim())) }
                None => r#"{"error":"no pictures"}"#.to_owned(),
            },
            "shots" => {
                let (folder, at) = line[6..].rsplit_once(' ').unwrap_or_default();
                let at = at.parse::<f64>().unwrap_or(0.);
                let saved = seen.lock().unwrap().frames.iter().filter(|f| save(f, &format!("{folder}\\{:06.0}.pgm", (f.at as f64 - at) / 10_000.))).count();
                format!(r#"{{"saved":{saved}}}"#)
            }
            "front" => unsafe {
                SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).ok();
                if GetForegroundWindow() != window {
                    // A program in the background may not take the front, except together with the one that is there.
                    let (there, me) = (GetWindowThreadProcessId(GetForegroundWindow(), None), GetCurrentThreadId());
                    let both = there != 0 && AttachThreadInput(me, there, true).as_bool();
                    SetForegroundWindow(window).ok().ok();
                    if both { AttachThreadInput(me, there, false).ok().ok(); }
                    std::thread::sleep(Duration::from_millis(60));
                }
                format!(r#"{{"front":{}}}"#, GetForegroundWindow() == window)
            },
            _ => match wanted(window, &words) {
                None => r#"{"error":"unknown command"}"#.to_owned(),
                Some(_) if unsafe { GetForegroundWindow() } != window => r#"{"error":"another window is in front"}"#.to_owned(),
                Some(list) => {
                    let (at, times) = (now(), if words[0] == "wheels" { number(4) as i64 } else { 1 });
                    for i in 0..times {
                        while now() < at + i * number(5) as i64 * 10_000 { std::hint::spin_loop(); }
                        if i % 8 == 0 && unsafe { GetForegroundWindow() } != window { break; }
                        input(&list);
                    }
                    format!(r#"{{"at":{at},"end":{}}}"#, now())
                }
            },
        };
        println!("{answer}");
        std::io::stdout().flush().ok();
    }
    end.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(30));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of 20 x 10 points, dark, with the first `n` columns bright.
    fn frame(ms: i64, n: usize) -> Arc<Frame> {
        Arc::new(Frame { at: ms * 10_000, width: 20, height: 10, grey: (0..200).map(|i| if i % 20 < n { 200 } else { 10 }).collect() })
    }

    #[test]
    fn says_how_much_of_the_change_was_there_and_when() {
        let frames = [frame(90, 0), frame(110, 5), frame(130, 9), frame(150, 10)];
        assert_eq!(progress(&frames, [0, 0, 20, 10], 1_000_000), Some((100, vec![(10., 0.5, 50), (30., 0.9, 10), (50., 1., 0)])));
    }

    #[test]
    fn looks_only_at_its_part() {
        let frames = [frame(90, 0), frame(110, 5), frame(130, 10)];
        assert_eq!(progress(&frames, [0, 0, 5, 10], 1_000_000), Some((50, vec![(10., 1., 0), (30., 1., 0)])));
        assert_eq!(progress(&frames, [12, 0, 8, 10], 1_000_000).unwrap().0, 0);
    }

    #[test]
    fn what_is_left_does_not_depend_on_the_first_picture() {
        let left = |first| progress(&[frame(200, first), frame(260, 7), frame(300, 8)], [0, 0, 20, 10], 1_000_000).unwrap().1.iter().map(|p| p.2).skip(1).collect::<Vec<_>>();
        assert_eq!((left(0), left(7)), (vec![10, 0], vec![10, 0]));
        assert_eq!(progress(&[], [0, 0, 20, 10], 0), None);
    }

    #[test]
    fn another_size_counts_as_all_different() {
        let small = Frame { at: 0, width: 4, height: 4, grey: vec![0; 16] };
        assert_eq!(differ(&small, &frame(1, 3), [0, 0, 4, 4]), 16);
    }

    #[test]
    fn rests_only_after_a_change_and_some_calm() {
        let (all, ms) = ([0, 0, 20, 10], 10_000);
        let rests = |frames: &[Arc<Frame>], at: i64, now: i64| resting(frames, all, at * ms, now * ms, 100 * ms);
        let changed = [frame(90, 0), frame(150, 5), frame(200, 5)];
        assert!(!rests(&changed, 100, 240)); // still since 150
        assert!(rests(&changed, 100, 250));
        assert!(!rests(&[frame(90, 0), frame(150, 0)], 100, 9000)); // nothing happened
        assert!(rests(&[frame(90, 0), frame(150, 0)], 0, 9000)); // no matter
        assert!(!rests(&[], 0, 9000));
    }
}
