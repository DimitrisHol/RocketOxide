//! Our pop-ups in Windows: what they look like, and how many may appear at once. The toolkit's own have no pictures.
//!
//! While it waits for Windows, the window's thread takes other calls. So nothing here may run inside an update.

use crate::format::{hue, initials};
use gpui_kit::SvgRenderer;
use image::{Rgba, RgbaImage, imageops};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};
use windows::core::{HSTRING, PCWSTR, Result, h, w};

/// The name Windows files our pop-ups under.
pub const APP: &str = "RocketOxide";
/// The tag of the one pop-up that stands for many. The others are tagged with their chat.
pub const MANY: &str = "many";
/// And of the one the user tries in the settings.
pub const TEST: &str = "test";

/// Pixels of a side of the picture. Windows shows it at 48 to 60 on a normal screen, and at three times that on the sharpest.
pub const SIDE: u32 = 192;
/// How round its corners are.
const ROUND: f32 = 24.;
/// The app's icon on its corner.
const BADGE: u32 = 86;

const AT_ONCE: usize = 4;
const SOON: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(30);

/// Keeps a flood of messages from flooding Windows with pop-ups: after a few, one says there is more, and then none for a while.
#[derive(Default)]
pub struct Limit {
    shown: VecDeque<Instant>,
    quiet_until: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Show {
    This,
    /// One that stands for this and whatever follows.
    Many,
    Nothing,
}

impl Limit {
    pub fn next(&mut self, now: Instant) -> Show {
        if self.quiet_until.is_some_and(|t| now < t) {
            return Show::Nothing;
        }
        self.shown.retain(|t| now.duration_since(*t) < SOON);
        if self.shown.len() < AT_ONCE {
            self.shown.push_back(now);
            return Show::This;
        }
        self.shown.clear();
        self.quiet_until = Some(now + QUIET);
        Show::Many
    }
}

/// The square beside the text: the photo of who wrote, or the initials of `name`, with the app's icon on the corner.
pub fn picture(photo: Option<RgbaImage>, name: &str, icon: &str, svg: &SvgRenderer) -> Option<RgbaImage> {
    let tile = if photo.is_some() { String::new() } else {
        format!(r#"<rect width="{SIDE}" height="{SIDE}" fill="hsl({:.0},45%,42%)"/><text x="50%" y="121" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="600" font-size="72" fill="white">{}</text>"#, hue(name) * 360., initials(name))
    };
    let icon = icon.replacen("<svg ", &format!(r#"<svg x="{0}" y="{0}" width="{BADGE}" height="{BADGE}" "#, SIDE - BADGE), 1);
    let drawn = svg.render_single_frame(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">{tile}{icon}</svg>"#).as_bytes(), 1.).ok()?;
    let size = drawn.size(0);
    let mut over = RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, drawn.as_bytes(0)?.to_vec())?;
    over.pixels_mut().for_each(|p| p.0.swap(0, 2)); // the toolkit draws BGRA
    let mut all = photo.unwrap_or_else(|| RgbaImage::new(SIDE, SIDE));
    imageops::overlay(&mut all, &imageops::resize(&over, SIDE, SIDE, imageops::FilterType::Triangle), 0, 0);
    for (x, y, p) in all.enumerate_pixels_mut() {
        // How far into a corner this is, beyond the round part.
        let into = |v: u32| (ROUND - v as f32 - 0.5).max(v as f32 + 0.5 - (SIDE as f32 - ROUND)).max(0.);
        let Rgba([.., alpha]) = p;
        *alpha = (f32::from(*alpha) * (ROUND + 0.5 - into(x).hypot(into(y))).clamp(0., 1.)) as u8;
    }
    Some(all)
}

/// Where the pictures are while Windows may show them. It only takes plain files, so none stays longer than its pop-up.
pub fn folder(data: &Path) -> PathBuf {
    data.join("popups")
}

/// One on screen or in Windows' list. Without it Windows no longer tells of clicks.
pub struct PopUp {
    toast: Option<ToastNotification>,
    picture: Option<PathBuf>,
}

impl PopUp {
    /// The one with the same `tag` has to be gone by then. A `listed` one is only in Windows' list, because ours is on screen.
    pub fn show(tag: &str, title: &str, text: &str, picture: Option<PathBuf>, listed: bool, silent: bool, clicked: impl Fn() + Send + 'static) -> Result<Self> {
        let mut new = Self { toast: None, picture };
        let toast = ToastNotification::CreateToastNotification(&document(title, text, new.picture.as_deref(), silent)?)?;
        toast.SetTag(&HSTRING::from(tag.chars().take(64).collect::<String>()))?; // Windows takes no more
        toast.SetSuppressPopup(listed)?;
        toast.Activated(&TypedEventHandler::new(move |_, _| { clicked(); Ok(()) }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&toast)?;
        new.toast = Some(toast);
        Ok(new)
    }

    /// For a test, which only looks at the picture.
    pub fn pretend(picture: Option<PathBuf>) -> Self {
        Self { toast: None, picture }
    }

    pub fn hide(self) -> Result<()> {
        match &self.toast {
            Some(toast) => ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Hide(toast),
            None => Ok(()),
        }
    }
}

impl Drop for PopUp {
    fn drop(&mut self) {
        if let Some(file) = &self.picture {
            let _ = std::fs::remove_file(file); // else on the next start
        }
    }
}

/// Whether one of our own may appear now. Windows decides about its pop-ups itself: they can be turned off, and none
/// appears over a presentation or a full-screen program.
pub fn allowed() -> bool {
    let on = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP)).and_then(|n| n.Setting()).is_ok_and(|s| s == NotificationSetting::Enabled);
    // SAFETY: a plain question.
    on && unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS)
}

/// The sound Windows makes for its pop-ups.
pub fn sound() {
    // SAFETY: the name is a constant, and playing goes on without us.
    let _ = unsafe { PlaySoundW(w!("Notification.Default"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
}

fn document(title: &str, text: &str, picture: Option<&Path>, silent: bool) -> Result<XmlDocument> {
    let all = XmlDocument::new()?;
    let element = |name: &HSTRING, attributes: &[(&HSTRING, &HSTRING)]| -> Result<XmlElement> {
        let new = all.CreateElement(name)?;
        attributes.iter().try_for_each(|(k, v)| new.SetAttribute(*k, *v))?;
        Ok(new)
    };
    let (toast, visual, binding) = (element(h!("toast"), &[])?, element(h!("visual"), &[])?, element(h!("binding"), &[(h!("template"), h!("ToastGeneric"))])?);
    if let Some(file) = picture {
        binding.AppendChild(&element(h!("image"), &[(h!("placement"), h!("appLogoOverride")), (h!("src"), &HSTRING::from(file.as_os_str()))])?)?;
    }
    for text in [title, text] {
        let line = element(h!("text"), &[])?;
        // Others are not allowed in there, and Windows would show nothing at all.
        line.SetInnerText(&HSTRING::from(text.chars().filter(|c| !c.is_control() || *c == '\n').collect::<String>()))?;
        binding.AppendChild(&line)?;
    }
    visual.AppendChild(&binding)?;
    toast.AppendChild(&visual)?;
    if silent {
        toast.AppendChild(&element(h!("audio"), &[(h!("silent"), h!("true"))])?)?;
    }
    all.AppendChild(&toast)?;
    Ok(all)
}

/// Removes all of them, also those left by an earlier start of the app, which would do nothing when clicked.
pub fn clear() -> Result<()> {
    ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(APP))
}

/// The largest picture in an icon file, which is a PNG there.
fn png(icon: &[u8]) -> Option<&[u8]> {
    let number = |at: usize| Some(u32::from_le_bytes(icon.get(at..at + 4)?.try_into().ok()?) as usize);
    (0..*icon.get(4)? as usize).filter_map(|i| {
        let (length, start) = (number(6 + i * 16 + 8)?, number(6 + i * 16 + 12)?);
        icon.get(start..start + length).filter(|p| p.starts_with(b"\x89PNG"))
    }).max_by_key(|p| p.len())
}

/// Tells Windows the name and the icon that go with our pop-ups. It wants the picture as a file, under another name when it
/// is another picture.
pub fn brand(folder: &Path, key: &str, icon: &[u8]) -> Result<()> {
    let file = folder.join(format!("icon-{key}.png"));
    if let Some(picture) = png(icon).filter(|p| std::fs::metadata(&file).map_or(true, |m| m.len() != p.len() as u64)) {
        std::fs::write(&file, picture)?;
    }
    let entry = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP}"));
    let set = |name: PCWSTR, value: HSTRING| {
        // SAFETY: the texts end with a zero, which is counted, and outlive the call.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &entry, name, REG_SZ.0, Some(value.as_ptr().cast()), (value.len() as u32 + 1) * 2) }.ok()
    };
    set(w!("DisplayName"), HSTRING::from("RocketOxide"))?;
    set(w!("IconUri"), HSTRING::from(file.as_os_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_picture_for_the_pop_ups() {
        for icon in crate::looks::files() {
            let picture = png(icon).unwrap();
            assert_eq!(&picture[16..24], [0, 0, 1, 0, 0, 0, 1, 0], "256 by 256");
        }
        assert_eq!((png(b""), png(b"\0\0\x01\0\x05\0")), (None, None));
    }

    #[test]
    fn the_picture_is_the_photo_or_the_initials_with_the_icon_on_the_corner() {
        let svg = SvgRenderer::new(std::sync::Arc::new(()));
        let icon = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1" fill="#0000ff"/></svg>"##;
        let photo = picture(Some(RgbaImage::from_pixel(SIDE, SIDE, Rgba([200, 10, 30, 255]))), "Bo Ash", icon, &svg).unwrap();
        assert_eq!((photo[(90, 90)], photo[(0, 0)][3]), (Rgba([200, 10, 30, 255]), 0), "the photo, with round corners");
        assert_eq!(photo[(150, 150)], Rgba([0, 0, 255, 255]), "the icon");
        let letters = picture(None, "Bo Ash", icon, &svg).unwrap();
        assert!(letters[(96, 20)][3] == 255 && letters.pixels().filter(|p| p.0 == [255; 4]).count() > 200, "white letters on a colour");
    }

    #[test]
    fn strange_texts_are_shown_too() {
        let all = document("a <b> & \u{1}c", "two\nlines \u{1b}[0m", Some(Path::new(r"C:\some where\x.png")), false).unwrap().GetXml().unwrap().to_string();
        assert!(all.contains("a &lt;b&gt; &amp; c") && all.contains("two") && all.contains("\nlines [0m") && all.contains(r#"src="C:\some where\x.png""#), "{all}");
    }

    #[test]
    fn a_flood_shows_a_few_then_one_for_the_rest_then_none_for_a_while() {
        let (mut limit, start) = (Limit::default(), Instant::now());
        let mut at = |ms: u64| limit.next(start + Duration::from_millis(ms));
        assert_eq!((0..500).map(|i| at(i)).filter(|s| *s == Show::This).count(), AT_ONCE);
        assert_eq!(at(29_000), Show::Nothing);
        assert_eq!(at(31_000), Show::This);
        // Now and then is never held back.
        assert!((0..50).all(|i| at(60_000 + i * 4_000) == Show::This));
        // A flood that never ends: five every half minute at most.
        assert!((0..3_000).filter(|i| at(500_000 + i * 100) != Show::Nothing).count() <= 55);
    }

    #[test]
    fn the_one_for_the_rest_comes_once() {
        let (mut limit, now) = (Limit::default(), Instant::now());
        let shown: Vec<Show> = (0..100).map(|_| limit.next(now)).collect();
        assert_eq!(shown.iter().position(|s| *s == Show::Many), Some(AT_ONCE));
        assert_eq!(shown.iter().filter(|s| **s == Show::Many).count(), 1);
    }
}
