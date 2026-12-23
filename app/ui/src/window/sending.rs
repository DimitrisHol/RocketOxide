//! Files to send: chosen, dropped or pasted, then on their way.

use super::*;
use rocketoxide_core::files::{Attachment, Sending, Source};
use std::path::PathBuf;

/// A file on its way, or one that didn't make it.
pub struct Upload {
    key: u32,
    rid: String,
    thread: Option<String>,
    text: String,
    file: Attachment,
    state: Sending,
}

/// The server takes only a few files a minute.
const AT_ONCE: usize = 10;

/// Pictures copied from the screen come uncompressed, about ten times the size.
fn as_png(bytes: Vec<u8>, format: ImageFormat) -> Option<(Vec<u8>, &'static str)> {
    let name = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Bmp => {
            let mut png = std::io::Cursor::new(Vec::new());
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Bmp).ok()?.write_to(&mut png, image::ImageFormat::Png).ok()?;
            return Some((png.into_inner(), "png"));
        }
        _ => return None,
    };
    Some((bytes, name))
}

/// Lets a test choose files without the dialog of Windows.
fn pretend_chosen() -> Option<Vec<PathBuf>> {
    if cfg!(feature = "driver") { std::env::var("RO_CHOOSE").ok().map(|f| f.split('|').map(PathBuf::from).collect()) } else { None }
}

impl ChatWindow {
    /// The chat and thread a message box writes to.
    fn target(&self, i: usize, place: Place) -> Option<(String, Option<String>)> {
        let rid = self.panes[i].open.clone()?;
        match place {
            Place::Chat => Some((rid, None)),
            Place::Thread => self.panes[i].thread.as_ref().map(|t| (rid, Some(t.id.clone()))),
        }
    }

    pub(super) fn choose_files(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let Some((rid, thread)) = self.target(self.at, place) else { return };
        let id = thread.unwrap_or(rid);
        if let Some(files) = pretend_chosen() {
            return self.attach_paths(id, files, cx);
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn_in(window, async move |this, cx| if let Ok(Ok(Some(files))) = chosen.await {
            this.update(cx, |this, cx| this.attach_paths(id, files, cx)).ok();
        }).detach();
    }

    pub(super) fn drop_files(&mut self, place: Place, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((rid, thread)) = self.target(self.at, place).filter(|_| !self.read_only) {
            window.activate_window();
            self.attach_paths(thread.unwrap_or(rid), files.paths().to_vec(), cx);
        }
    }

    /// True if there was a picture or a file to take. Text goes into the message box as usual.
    pub(super) fn paste(&mut self, place: Place, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let Some((rid, thread)) = self.target(self.at, place).filter(|_| !self.read_only) else { return false };
        let id = thread.unwrap_or(rid);
        let files: Vec<PathBuf> = item.entries().iter().filter_map(|e| match e { ClipboardEntry::ExternalPaths(p) => Some(p.paths().to_vec()), _ => None }).flatten().collect();
        if !files.is_empty() {
            self.attach_paths(id, files, cx);
            return true;
        }
        // Spreadsheets offer a picture beside the text. The text is what people want then.
        if item.entries().iter().any(|e| matches!(e, ClipboardEntry::String(_))) {
            return false;
        }
        let Some(picture) = item.entries().iter().find_map(|e| match e { ClipboardEntry::Image(i) => Some(i.clone()), _ => None }) else { return false };
        cx.spawn(async move |this, cx| {
            let made = cx.background_executor().spawn(async move { as_png(picture.bytes, picture.format) }).await;
            this.update(cx, |this, cx| match made {
                Some((bytes, kind)) => {
                    let name = format!("Picture {}.{kind}", jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H.%M.%S"));
                    this.attach(id, vec![Attachment { name, source: Source::Bytes(bytes) }], cx);
                }
                None => {
                    this.say("This kind of picture can't be pasted. Save it as a file first.".into());
                    cx.notify();
                }
            }).ok();
        }).detach();
        true
    }

    fn attach_paths(&mut self, id: String, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        let files = files.into_iter().map(|p| Attachment { name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(), source: Source::Path(p) }).collect();
        self.attach(id, files, cx);
    }

    fn attach(&mut self, id: String, files: Vec<Attachment>, cx: &mut Context<Self>) {
        let list = self.attached.entry(id).or_default();
        list.extend(files);
        if list.len() > AT_ONCE {
            list.truncate(AT_ONCE);
            self.say(format!("Only the first {AT_ONCE} files were taken, to go easy on the server."));
        }
        cx.notify();
    }

    pub(super) fn has_files(&self, id: &str) -> bool {
        self.attached.get(id).is_some_and(|f| !f.is_empty())
    }

    /// The text goes with the first file.
    pub(super) fn send_files(&mut self, rid: &str, thread: Option<&str>, text: String) {
        let mut text = Some(text);
        for file in self.attached.remove(thread.unwrap_or(rid)).unwrap_or_default() {
            self.upload(rid.to_owned(), thread.map(str::to_owned), text.take().unwrap_or_default(), file);
        }
    }

    fn upload(&mut self, rid: String, thread: Option<String>, text: String, file: Attachment) {
        self.last_upload += 1;
        let key = self.last_upload;
        self.engine.send(Command::Upload { key, rid: rid.clone(), thread: thread.clone(), text: text.clone(), file: file.clone() });
        self.uploads.push(Upload { key, rid, thread, text, file, state: Sending::Waiting });
    }

    pub(super) fn upload_changed(&mut self, key: u32, state: Sending) {
        let cancelled = matches!(&state, Sending::Failed(why) if why == "Cancelled.");
        if state == Sending::Done || cancelled {
            self.uploads.retain(|u| u.key != key);
        } else if let Some(u) = self.uploads.iter_mut().find(|u| u.key == key) {
            u.state = state;
        }
    }

    fn try_upload_again(&mut self, key: u32, cx: &mut Context<Self>) {
        if let Some(i) = self.uploads.iter().position(|u| u.key == key) {
            let u = self.uploads.remove(i);
            self.upload(u.rid, u.thread, u.text, u.file);
            cx.notify();
        }
    }

    /// The files above a message box: those that will go with the next message, and those on their way.
    pub(super) fn draw_files(&self, i: usize, place: Place, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some((rid, thread)) = self.target(i, place) else { return vec![] };
        let t = cx.theme();
        let (muted, back, danger) = (t.muted_foreground, t.muted.opacity(0.5), t.danger);
        let line = |id: SharedString, name: &str| h_flex().id(id).test_support().mb_1().px_3().py_1().gap_2().rounded_md().bg(back).text_xs()
            .child(icon("paperclip").xsmall().text_color(muted)).child(div().min_w_0().truncate().child(name.to_owned()));
        let mut all: Vec<AnyElement> = self.uploads.iter().filter(|u| u.rid == rid && u.thread == thread).map(|u| {
            let key = u.key;
            let (about, failed) = match &u.state {
                Sending::Waiting => ("Waiting…".to_owned(), false),
                Sending::Running { sent, total } => (format!("{} %", (sent * 100).checked_div(*total).unwrap_or(0).min(100)), false),
                Sending::Done => (String::new(), false),
                Sending::Failed(why) => (format!("Not sent. {why}"), true),
            };
            line(format!("upload-{key}").into(), &u.file.name)
                .child(div().flex_1().min_w_0().text_color(if failed { danger } else { muted }).child(about))
                .when(failed, |d| d.child(Button::new(("again", key)).xsmall().label("Try again").on_click(cx.listener(move |this, _, _, cx| this.try_upload_again(key, cx))))
                    .child(Button::new(("forget", key)).ghost().xsmall().label("Remove").on_click(cx.listener(move |this, _, _, cx| { this.uploads.retain(|u| u.key != key); cx.notify(); }))))
                .when(!failed, |d| d.child(Button::new(("cancel", key)).ghost().xsmall().label("Cancel").on_click(cx.listener(move |this, _, _, _| this.engine.send(Command::CancelUpload(key))))))
                .into_any_element()
        }).collect();
        let id = thread.unwrap_or(rid);
        all.extend(self.attached.get(&id).into_iter().flatten().enumerate().map(|(i, f)| {
            let id = id.clone();
            line(format!("attached-{i}").into(), &f.name).child(div().flex_1())
                .child(Button::new(("detach", i)).ghost().xsmall().icon(IconName::Close).tooltip("Don't send it").on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(list) = this.attached.get_mut(&id).filter(|l| i < l.len()) {
                        list.remove(i);
                    }
                    cx.notify();
                }))).into_any_element()
        }));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_picture_from_the_screen_becomes_a_png() {
        let picture = image::RgbImage::from_fn(64, 32, |x, y| image::Rgb([x as u8 * 4, y as u8 * 8, 7]));
        let mut bmp = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let (png, kind) = as_png(bmp.into_inner(), ImageFormat::Bmp).unwrap();
        assert_eq!((kind, image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgb8()), ("png", picture));
        assert_eq!(as_png(vec![1, 2], ImageFormat::Bmp), None, "not a picture");
        assert_eq!(as_png(vec![1, 2], ImageFormat::Jpeg), Some((vec![1, 2], "jpg")), "already small");
    }
}
