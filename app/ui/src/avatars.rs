//! Profile photos on screen: the one way to draw them, and which of them the engine should look after.
//!
//! Drawing never touches the disk. A photo not in memory is read and made small in the background, and the
//! initials or the sign stand there until it is ready.

use crate::icons::icon;
use crate::zoom::unit;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use image::imageops::FilterType;
use rocketoxide_core::avatars::{self, Avatar, SIDE};
use rocketoxide_core::engine::{Command, Handle};
use rocketoxide_core::model::{RoomKind, Status};
use rocketoxide_core::store::Room;
use rocketoxide_core::vault::Vault;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

/// Pixels of a side in memory: the largest tile, twice as sharp. 16 KB each.
const SMALL: u32 = 64;
/// Photos in memory, about 4 MB at most. When there are more, some go at once, so that it happens rarely.
const KEPT: usize = 256;
const AFTER_TRIM: usize = 200;
/// The engine looks after so many of them, the last ones that were looked for.
const WANTED: usize = 120;
/// Photos in view for less than this are not asked for.
const PASSING: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Slot {
    picture: Option<Arc<RenderImage>>,
    /// The file is different now.
    stale: bool,
    /// The newest reading of the file, so that an older one can't overwrite it.
    reading: u64,
    drawn: u64,
}

#[derive(Default)]
struct Cache {
    vault: Option<Vault>,
    slots: HashMap<Avatar, Slot>,
    frame: u64,
    readings: u64,
    /// Those that were looked for while drawing, the newest first. What is on screen is among them.
    wanted: Vec<Avatar>,
    to_read: Vec<Avatar>,
    /// The list last sent to the engine, and the short wait before that.
    asked: Vec<Avatar>,
    asking: Option<Task<()>>,
}

impl Cache {
    fn look(&mut self, who: &Avatar) -> Option<Arc<RenderImage>> {
        if !self.wanted.contains(who) {
            self.wanted.insert(0, who.clone());
            self.wanted.truncate(WANTED);
        }
        let new = !self.slots.contains_key(who);
        let slot = self.slots.entry(who.clone()).or_default();
        if new || std::mem::take(&mut slot.stale) {
            self.to_read.push(who.clone());
        }
        slot.drawn = self.frame;
        slot.picture.clone()
    }

    /// Makes room, the longest unseen first.
    fn trim(&mut self) -> Vec<Arc<RenderImage>> {
        let mut dropped = vec![];
        if self.slots.len() <= KEPT {
            return dropped;
        }
        while self.slots.len() > AFTER_TRIM {
            let Some(old) = self.slots.iter().filter(|(_, s)| s.drawn < self.frame).min_by_key(|(_, s)| s.drawn).map(|(who, _)| who.clone()) else { break };
            dropped.extend(self.slots.remove(&old).and_then(|s| s.picture));
        }
        dropped
    }
}

pub struct Photos(RefCell<Cache>);

impl Global for Photos {}

impl Photos {
    pub fn new(vault: Vault) -> Self {
        Self(RefCell::new(Cache { vault: Some(vault), ..Cache::default() }))
    }
}

/// A square with the photo of `who`, or with `other` while there is none.
pub fn draw(who: Avatar, side: f32, other: Div, cx: &App) -> AnyElement {
    let photos = &cx.global::<Photos>().0;
    let possible = who.name().is_some();
    let square = |d: Div| d.size(unit(side)).flex_none().rounded_md().flex().items_center().justify_center();
    match possible.then(|| photos.borrow_mut().look(&who)).flatten() {
        Some(picture) => {
            let name = match &who { Avatar::Person(name) => format!("photo-{name}"), Avatar::Room(rid) => format!("photo-room-{rid}") };
            square(div()).id(SharedString::from(name)).child(img(ImageSource::Render(picture)).size_full().rounded_md()).test_support().into_any_element()
        }
        None => square(other).into_any_element(),
    }
}

/// Someone's photo, or their initials on their own colour.
pub fn person(username: &str, name: &str, side: f32, cx: &App) -> AnyElement {
    draw(Avatar::Person(username.to_owned()), side, tile(name, crate::format::initials(name), side), cx)
}

/// The picture of a chat, and what kind of chat it is: a team, a channel, or how the other person is.
pub fn chat(room: &Room, status: Status, cx: &App) -> AnyElement {
    let t = cx.theme();
    let picture = match (room.kind, room.several()) {
        (RoomKind::Direct, None) => return direct(&room.name, &room.display, status, cx),
        (_, Some(people)) => tile(&room.name, people.to_string(), 20.).size(unit(20.)).flex_none().rounded_md().flex().items_center().justify_center().into_any_element(),
        _ => {
            let letter = room.display.chars().find(|c| c.is_alphanumeric()).map_or("#".to_owned(), |c| c.to_uppercase().collect());
            draw(Avatar::Room(room.rid.clone()), 20., tile(&room.display, letter, 20.), cx)
        }
    };
    let sign = icon(match (room.kind, room.team) {
        _ if room.several().is_some() => "message-circle",
        (RoomKind::Group, true) => "users-lock",
        (_, true) => "users",
        (RoomKind::Group, false) => "hash-lock",
        _ => "hash",
    }).size(unit(16.)).text_color(t.muted_foreground);
    with_sign(picture, sign)
}

/// The same for a chat with one person, whether there is one already or not.
pub fn direct(username: &str, name: &str, status: Status, cx: &App) -> AnyElement {
    with_sign(person(username, name, 20., cx), dot(status, cx))
}

fn with_sign(picture: AnyElement, sign: impl IntoElement) -> AnyElement {
    div().flex_none().flex().items_center().gap_1p5().child(picture)
        .child(div().size(unit(16.)).flex_none().flex().items_center().justify_center().child(sign)).into_any_element()
}

/// How someone is: a coloured dot, or a ring for offline.
pub fn dot(status: Status, cx: &App) -> Div {
    let t = cx.theme();
    div().size(unit(8.)).flex_none().rounded_full().map(|d| match status {
        Status::Online => d.bg(t.success),
        Status::Away => d.bg(t.warning),
        Status::Busy => d.bg(t.danger),
        Status::Offline => d.border_1().border_color(t.muted_foreground),
    })
}

/// What stands in for a photo: some letters on their own colour.
fn tile(name: &str, letters: String, side: f32) -> Div {
    div().text_size(unit(if side < 30. { 9. } else { 12. })).font_semibold().text_color(white()).bg(hsla(crate::format::hue(name), 0.45, 0.42, 1.)).child(letters)
}

/// The stored photo is different now. The old one stays on screen until the new one has been read.
pub fn changed(who: &Avatar, cx: &App) {
    if let Some(slot) = cx.global::<Photos>().0.borrow_mut().slots.get_mut(who) {
        slot.stale = true;
    }
}

/// Logged out: the photos were deleted.
pub fn forget(cx: &mut App) {
    let dropped: Vec<_> = {
        let mut c = cx.global::<Photos>().0.borrow_mut();
        c.wanted.clear();
        c.to_read.clear();
        c.asked.clear();
        c.asking = None;
        c.slots.drain().filter_map(|(_, s)| s.picture).collect()
    };
    dropped.into_iter().for_each(|p| cx.drop_image(p, None));
}

/// To be called after drawing, when every photo there has been looked for.
pub fn drawn(engine: Handle, cx: &mut App) {
    let (vault, read, wanted, dropped) = {
        let mut c = cx.global::<Photos>().0.borrow_mut();
        let dropped = c.trim();
        c.frame += 1;
        let read: Vec<_> = std::mem::take(&mut c.to_read).into_iter().filter_map(|who| {
            c.readings += 1;
            let reading = c.readings;
            c.slots.get_mut(&who).map(|s| { s.reading = reading; (who, reading) })
        }).collect();
        (c.vault.clone(), read, (c.wanted != c.asked).then(|| c.wanted.clone()), dropped)
    };
    if !dropped.is_empty() {
        dropped.into_iter().for_each(|p| cx.drop_image(p, None));
        // One of them may still be on screen, in a part that was not drawn now.
        cx.refresh_windows();
    }
    if let Some(wanted) = wanted {
        let list = wanted.clone();
        let asking = cx.spawn(async move |cx| {
            cx.background_executor().timer(PASSING).await;
            engine.send(Command::Avatars(list));
        });
        let mut c = cx.global::<Photos>().0.borrow_mut();
        (c.asked, c.asking) = (wanted, Some(asking));
    }
    if !read.is_empty() {
        cx.spawn(async move |cx| {
            let pictures = cx.background_executor().spawn(async move {
                read.into_iter().map(|(who, reading)| {
                    let picture = vault.as_ref().and_then(|v| avatars::read(v, &who)).and_then(|bytes| decode(&bytes));
                    (who, reading, picture)
                }).collect::<Vec<_>>()
            }).await;
            cx.update(|cx| arrived(pictures, cx));
        }).detach();
    }
}

fn arrived(pictures: Vec<(Avatar, u64, Option<Arc<RenderImage>>)>, cx: &mut App) {
    let mut old = vec![];
    let mut changed = false;
    {
        let mut c = cx.global::<Photos>().0.borrow_mut();
        for (who, reading, picture) in pictures {
            if let Some(slot) = c.slots.get_mut(&who).filter(|s| s.reading == reading) {
                changed |= picture.is_some() || slot.picture.is_some();
                old.extend(std::mem::replace(&mut slot.picture, picture));
            }
        }
    }
    old.into_iter().for_each(|p| cx.drop_image(p, None));
    if changed {
        cx.refresh_windows();
    }
}

/// The stored photo of someone, for elsewhere than in the window.
pub fn stored(vault: &Vault, username: &str, side: u32) -> Option<image::RgbaImage> {
    square(&avatars::read(vault, &Avatar::Person(username.to_owned()))?, side)
}

/// Where to read photos from.
pub fn vault(cx: &App) -> Option<Vault> {
    cx.global::<Photos>().0.borrow().vault.clone()
}

/// The first frame only, cut to a square of so many pixels. The bytes come from other people.
fn square(bytes: &[u8], side: u32) -> Option<image::RgbaImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(SIDE as u32), Some(SIDE as u32), Some(100_000_000));
    reader.limits(limits);
    Some(reader.decode().ok()?.resize_to_fill(side, side, FilterType::Triangle).into_rgba8())
}

fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut small = square(bytes, SMALL)?;
    small.pixels_mut().for_each(|p| p.0.swap(0, 2)); // the toolkit draws BGRA
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(small)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn a_photo_is_made_small_and_too_large_a_one_is_refused() {
        let png = |w, h| {
            let mut out = Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(w, h, image::Rgba([200, 10, 30, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let small = decode(&png(300, 200)).unwrap();
        assert_eq!(small.as_bytes(0).map(|b| (b.len(), &b[..4])), Some(((SMALL * SMALL * 4) as usize, &[30, 10, 200, 255][..])));
        assert!(decode(&png(SIDE as u32 + 1, 1)).is_none());
        assert!(decode(b"<svg/>").is_none());
    }

    #[test]
    fn the_longest_unseen_go_first() {
        let mut c = Cache::default();
        for i in 0..KEPT + 2 {
            c.frame = i as u64;
            c.look(&Avatar::Person(format!("p{i}")));
        }
        c.trim();
        assert_eq!((c.slots.len(), c.wanted.len()), (AFTER_TRIM, WANTED));
        assert!(!c.slots.contains_key(&Avatar::Person("p0".into())) && c.slots.contains_key(&Avatar::Person(format!("p{}", KEPT + 1))));
    }
}
