//! Which pictures are on this PC, which ones the chat needs, and how downloads are going.

use crate::icons::STORED;
use gpui_kit::*;
use rocketoxide_core::files::{Progress, Wanted, file_id, picture_file};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

pub enum Look {
    /// Ready for `img`.
    Here(Resource),
    Coming,
    Failed(SharedString),
}

fn stored(id: &str) -> Resource {
    Resource::Embedded(format!("{STORED}{id}").into())
}

pub struct Files {
    data: PathBuf,
    /// Pictures looked for since the start: stored, or why not.
    known: HashMap<String, Result<(), SharedString>>,
    /// Pictures that were looked for and are not stored yet, collected while drawing. Those of parts of the window that
    /// were not drawn again are still in it.
    pub wanted: Vec<Wanted>,
    pub downloads: HashMap<String, Progress>,
}

impl Files {
    pub fn new(data: PathBuf) -> Self {
        Self { data, known: HashMap::new(), wanted: vec![], downloads: HashMap::new() }
    }

    /// Finds a picture on this PC, or notes that it is wanted.
    pub fn look(&mut self, path: &str) -> Look {
        let Some(id) = file_id(path) else { return Look::Failed("This picture is kept somewhere the app does not open.".into()) };
        self.kept(id, path)
    }

    /// The same for a picture from another site, kept under `id`.
    pub fn kept(&mut self, id: String, path: &str) -> Look {
        match self.known.get(&id) {
            Some(Ok(())) => return Look::Here(stored(&id)),
            Some(Err(why)) => return Look::Failed(why.clone()),
            None => {}
        }
        if picture_file(&self.data, &id).is_file() {
            let here = Look::Here(stored(&id));
            self.known.insert(id, Ok(()));
            return here;
        }
        let wanted = Wanted { id, path: path.to_owned() };
        if !self.wanted.contains(&wanted) {
            self.wanted.push(wanted);
        }
        Look::Coming
    }

    pub fn arrived(&mut self, id: String, error: Option<String>) {
        self.wanted.retain(|w| w.id != id);
        self.known.insert(id, error.map_or(Ok(()), |e| Err(e.into())));
    }

    /// Connected again, so whatever failed may work now.
    pub fn try_again(&mut self) {
        self.known.retain(|_, k| k.is_ok());
    }

    /// Logged out: the pictures were deleted.
    pub fn forget(&mut self) {
        self.known.clear();
        self.wanted.clear();
        self.downloads.clear();
    }
}

/// Pictures ready to be drawn take a lot of memory, up to 0.7 MB each and much more when they move, so only the last
/// ones are kept.
const KEPT: usize = 48;
const KEPT_BYTES: usize = 200_000_000;

#[derive(Default)]
pub struct Kept {
    items: HashMap<Resource, ImageCacheItem>,
    /// The one drawn last is at the back.
    order: VecDeque<Resource>,
    /// When the window is next drawn for a moving picture.
    pub next_frame: Option<std::time::Instant>,
}

impl Kept {
    pub fn clear(&mut self, cx: &mut App) {
        self.order.clear();
        for (_, item) in self.items.drain() {
            if let Some(Ok(picture)) = item.get() {
                cx.drop_image(picture, None);
            }
        }
    }

    /// Of a picture that is ready to be drawn.
    pub fn size(&self, what: &Resource) -> Option<(f32, f32)> {
        match self.items.get(what).map(ImageCacheItem::get) {
            Some(Some(Ok(p))) => Some((p.size(0).width.0 as f32, p.size(0).height.0 as f32)),
            _ => None,
        }
    }

    fn bytes(&self) -> usize {
        self.items.values().filter_map(|i| match i.get() {
            Some(Ok(p)) => Some((0..p.frame_count()).map(|f| p.size(f).width.0 as usize * p.size(f).height.0 as usize * 4).sum::<usize>()),
            _ => None,
        }).sum()
    }
}

impl ImageCache for Kept {
    fn load(&mut self, what: &Resource, window: &mut Window, cx: &mut App) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        if let Some(i) = self.order.iter().position(|r| r == what) {
            self.order.remove(i);
        }
        self.order.push_back(what.clone());
        let shown = self.items.entry(what.clone()).or_insert_with(|| ImageCacheItem::new(what, cx)).use_image(window);
        while self.order.len() > KEPT || self.order.len() > 1 && self.bytes() > KEPT_BYTES {
            let old = self.order.pop_front().and_then(|r| self.items.remove(&r));
            if let Some(Ok(picture)) = old.and_then(|i| i.get()) {
                cx.drop_image(picture, Some(window));
                // It may still be on screen, in a part that is not being drawn now.
                window.defer(cx, |window, _| window.refresh());
            }
        }
        shown
    }
}

/// The user's own Downloads folder. Tests point RO_DOWNLOADS somewhere else.
pub fn downloads() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    if let Some(f) = std::env::var_os("RO_DOWNLOADS") {
        return f.into();
    }
    // SAFETY: the text belongs to us once Windows returns it, and is freed after copying it.
    let known = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let text = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            text
        })
    };
    known.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Downloads"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the toolkit's own #[test]

    #[test]
    fn a_picture_is_wanted_once_until_it_arrives_and_again_after_a_failure() {
        let mut f = Files::new(std::env::temp_dir().join("rocketoxide-no-such-folder"));
        let path = "/file-upload/abc/a.png";
        assert!(matches!(f.look(path), Look::Coming) && matches!(f.look(path), Look::Coming));
        assert_eq!(f.wanted, [Wanted { id: "abc".into(), path: path.into() }]);
        f.wanted.clear();
        f.arrived("abc".into(), Some("No answer.".into()));
        assert!(matches!(f.look(path), Look::Failed(why) if why == "No answer.") && f.wanted.is_empty());
        f.try_again();
        assert!(matches!(f.look(path), Look::Coming));
        f.arrived("abc".into(), None);
        assert!(matches!(f.look(path), Look::Here(_)));
    }
}
