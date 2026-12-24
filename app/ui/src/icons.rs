//! The icons the toolkit leaves out, and the app's own in `app/`. The others are from Lucide (ISC licence, see `icons/LICENSE`), and the two with a lock are made from its icons.

use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, SharedString, assets::Assets};
use rocketoxide_core::files::read_picture;
use rocketoxide_core::vault::Vault;
use std::borrow::Cow;

macro_rules! own {
    ($($name:literal)*) => { const OWN: &[(&str, &[u8])] = &[$((concat!("own/", $name, ".svg"), include_bytes!(concat!("../icons/", $name, ".svg")))),*]; };
}
own!("app/close-up-small" "app/orbit-small" "app/oxide-small" "app/pixels-12" "backdrop/arcs" "backdrop/flight" "backdrop/pixels" "backdrop/planet" "arrow-up-to-line" "bell" "bell-off" "bookmark" "bookmark-x" "car" "clock" "columns-2" "corner-down-right" "crown" "flag" "forward" "hash" "hash-lock" "keyboard" "layers" "lightbulb" "list-filter" "log-out" "megaphone" "message-circle" "message-square-dot" "message-square-text" "palette" "paperclip" "paw-print" "pencil" "picture-in-picture-2" "pin" "pin-off" "reply" "send-horizontal" "settings" "shapes" "shield" "smile" "smile-plus" "square-pen" "text-quote" "trash" "users" "users-lock" "utensils" "volleyball");

pub fn icon(name: &str) -> Icon {
    let path = format!("own/{name}.svg");
    debug_assert!(OWN.iter().any(|(p, _)| *p == path), "{name} is not one of ours");
    Icon::empty().path(path)
}

/// In front of a stored picture's id, which makes it a name the toolkit asks for here.
pub const STORED: &str = "stored/";

/// The toolkit's icons and ours, and the stored pictures, which nothing else can read.
pub struct Icons(pub Option<Vault>);

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(id) = path.strip_prefix(STORED) {
            return Ok(self.0.as_ref().and_then(|v| read_picture(v, id)).map(Cow::Owned));
        }
        match OWN.iter().find(|(p, _)| *p == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(bytes))),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        Assets.list(path)
    }
}
