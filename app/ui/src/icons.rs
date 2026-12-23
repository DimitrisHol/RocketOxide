//! The icons the toolkit leaves out, and the app's own in `app/`. The others are from Lucide (ISC licence, see `icons/LICENSE`), and the two with a lock are made from its icons.

use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, SharedString, assets::Assets};
use std::borrow::Cow;

macro_rules! own {
    ($($name:literal)*) => { const OWN: &[(&str, &[u8])] = &[$((concat!("own/", $name, ".svg"), include_bytes!(concat!("../icons/", $name, ".svg")))),*]; };
}
own!("app/oxide-small" "app/orbit-small" "app/pixels-12" "app/close-up-small" "columns-2" "corner-down-right" "hash" "hash-lock" "message-circle" "message-square-dot" "message-square-text" "paperclip" "pencil" "reply" "smile-plus" "square-pen" "text-quote" "trash" "users" "users-lock");

pub fn icon(name: &str) -> Icon {
    let path = format!("own/{name}.svg");
    debug_assert!(OWN.iter().any(|(p, _)| *p == path), "{name} is not one of ours");
    Icon::empty().path(path)
}

/// The toolkit's icons and ours.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match OWN.iter().find(|(p, _)| *p == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(bytes))),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        Assets.list(path)
    }
}
