//! Pictures kept on the PC, files the user downloads and files the user sends: everything about files that
//! touches the disk. The bytes and names that arrive come from other people, so neither is trusted.

use crate::api::{Api, Error, Miss, REPORT_EVERY, Session};
use crate::gate::{Call, Who};
use crate::model::Message;
use futures_util::stream;
use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncRead, AsyncReadExt as _};

pub const FOLDER_LIMIT: u64 = 500_000_000;
const PICTURE_BYTES: usize = 10_000_000;
const PICTURE_PIXELS: usize = 40_000_000;
/// Longest a picture may take altogether, so a trickling one doesn't keep its place for ever.
const PICTURE_TIME: Duration = Duration::from_secs(60);
const DOWNLOAD_BYTES: u64 = 2 << 30;
const NAME_LENGTH: usize = 150;

/// A picture in a message. `path` is what the server sent, `id` the file id taken from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub id: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    Running { received: u64, total: Option<u64> },
    Done(PathBuf),
    Failed(String),
}

/// What the user wants to send.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Path(PathBuf),
    /// A picture pasted from the clipboard.
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sending {
    Waiting,
    Running { sent: u64, total: u64 },
    Done,
    Failed(String),
}

/// The id in `/file-upload/<id>/…`. It becomes a file name on this PC, so Windows' device names don't count.
pub fn file_id(path: &str) -> Option<String> {
    let (id, _) = path.strip_prefix("/file-upload/")?.split_once('/')?;
    let fine = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (fine && !is_device(id)).then(|| id.to_owned())
}

pub fn pictures_folder(data: &Path) -> PathBuf {
    data.join("pictures")
}

pub fn picture_file(data: &Path, id: &str) -> PathBuf {
    pictures_folder(data).join(id)
}

// ---- pictures

pub(crate) fn looks_like_picture(start: &[u8]) -> bool {
    start.starts_with(b"\x89PNG\r\n\x1a\n") || start.starts_with(b"\xff\xd8\xff") || start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a")
        || start.len() >= 12 && start.starts_with(b"RIFF") && &start[8..12] == b"WEBP"
}

/// Judged by the content alone. `Err` holds the word for the log and the sentence for the user.
fn check_picture(bytes: &[u8]) -> Result<(), (&'static str, &'static str)> {
    let size = looks_like_picture(bytes).then(|| imagesize::blob_size(bytes).ok()).flatten();
    match size {
        None => Err(NOT_A_PICTURE),
        Some(s) if s.width.saturating_mul(s.height) > PICTURE_PIXELS => Err(TOO_LARGE),
        Some(_) => Ok(()),
    }
}

const NOT_A_PICTURE: (&str, &str) = ("not-a-picture", "This is not a picture the app can show.");
const TOO_LARGE: (&str, &str) = ("too-large", "This picture is too large to show.");

/// The whole picture in memory, given up on as soon as it is clear that it won't be shown.
pub(crate) async fn fetch_picture(api: &Api, s: &Session, path: &str, on_sent: impl FnOnce()) -> Result<Vec<u8>, Miss> {
    let mut file = api.file(s, path, Who::Background, Some(PICTURE_TIME), on_sent).await?;
    if file.total().is_some_and(|n| n > PICTURE_BYTES as u64) {
        return Err(file.refuse(TOO_LARGE.0, TOO_LARGE.1));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = file.chunk().await? {
        bytes.extend_from_slice(chunk.as_ref());
        if bytes.len() > PICTURE_BYTES {
            return Err(file.refuse(TOO_LARGE.0, TOO_LARGE.1));
        }
        if bytes.len() >= 12 && !looks_like_picture(&bytes) {
            return Err(file.refuse(NOT_A_PICTURE.0, NOT_A_PICTURE.1));
        }
    }
    check_picture(&bytes).map_err(|(word, why)| file.refuse(word, why))?;
    Ok(bytes)
}

/// Under another name first, so a half-written picture is never shown.
pub(crate) fn store_picture(data: &Path, id: &str, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(pictures_folder(data))?;
    let part = picture_file(data, id).with_extension("part");
    let done = fs::write(&part, bytes).and_then(|()| fs::rename(&part, picture_file(data, id)));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

pub(crate) fn clear_pictures(data: &Path) {
    for entry in fs::read_dir(pictures_folder(data)).into_iter().flatten().flatten() {
        let _ = fs::remove_file(entry.path());
    }
}

/// Removes what an earlier run left half-written, then the oldest pictures until the rest fit.
pub(crate) fn tidy(folder: &Path, limit: u64, started: SystemTime) {
    let mut all = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let made = meta.modified().unwrap_or(started);
        if entry.path().extension().is_some_and(|e| e == "part") && made < started {
            let _ = fs::remove_file(entry.path());
        } else {
            all.push((made, meta.len(), entry.path()));
        }
    }
    all.sort();
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    for (_, size, path) in all {
        if total <= limit {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

// ---- downloads

fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let port = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || port.is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)))
}

/// The longest start of `s` that is at most `length` long, counted as Windows counts.
fn start_of(s: &str, length: usize) -> &str {
    let mut used = 0;
    let end = s.char_indices().find(|(_, c)| { used += c.len_utf16(); used > length }).map_or(s.len(), |(i, _)| i);
    &s[..end]
}

/// A name that Windows takes, that stays in its folder and that reads the way it is.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars()
        // Characters that reverse or hide text could make "exe.pdf" out of "fdp.exe".
        .filter(|c| !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let trim = |s: &str| s.trim_start().trim_end_matches(['.', ' ']).to_owned();
    let mut name = trim(&clean);
    if name.encode_utf16().count() > NAME_LENGTH {
        name = trim(&fitted(&name, ""));
    }
    if is_device(&name) {
        name = trim(&format!("_{}", start_of(&name, NAME_LENGTH - 1)));
    }
    if name.is_empty() { "file".into() } else { name }
}

/// The name without its extension, and the extension with its dot. Something very long after a dot is not one.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name[i..].encode_utf16().count() <= 20 => name.split_at(i),
        _ => (name, ""),
    }
}

/// The name with `tail` before its extension, shortened in the middle so that it stays short enough.
fn fitted(name: &str, tail: &str) -> String {
    let (stem, ext) = split(name);
    format!("{}{tail}{ext}", start_of(stem, NAME_LENGTH - tail.len() - ext.encode_utf16().count()))
}

/// `menu.pdf`, then `menu (2).pdf` and so on.
fn numbered(name: &str, n: u32) -> String {
    if n == 1 { name.to_owned() } else { fitted(name, &format!(" ({n})")) }
}

fn create_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// A file being written as `<name>.part`. It is removed again unless it gets its real name.
struct Part {
    folder: PathBuf,
    name: String,
    path: PathBuf,
    file: Option<File>,
}

impl Part {
    fn new(folder: &Path, name: &str) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let name = safe_name(name);
        for n in 1..1000 {
            let candidate = numbered(&name, n);
            if folder.join(&candidate).exists() {
                continue;
            }
            let path = folder.join(format!("{candidate}.part"));
            match create_new(&path) {
                Ok(file) => return Ok(Self { folder: folder.to_owned(), name, path, file: Some(file) }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.as_mut().expect("open until finished").write_all(bytes)
    }

    /// Marks it as from the internet, so Windows warns before running it, and gives it a name nothing else has.
    fn finish(mut self) -> io::Result<PathBuf> {
        self.file = None;
        let mut mark = self.path.clone().into_os_string();
        mark.push(":Zone.Identifier");
        let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n"); // not every disk can hold this
        for n in 1..1000 {
            let target = self.folder.join(numbered(&self.name, n));
            // Renaming would replace a file, so the name is taken first and only our own empty file is replaced.
            match create_new(&target) {
                Ok(empty) => {
                    drop(empty);
                    return fs::rename(&self.path, &target).map(|()| target.clone()).inspect_err(|_| { let _ = fs::remove_file(&target); });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        self.file = None;
        let _ = fs::remove_file(&self.path); // gone already when it was finished
    }
}

fn not_saved(e: io::Error) -> String {
    format!("The file could not be saved: {e}")
}

/// Streams a file to the folder. The error is the sentence for the user.
pub(crate) async fn download(api: &Api, s: &Session, path: &str, name: &str, folder: &Path, mut report: impl FnMut(Progress)) -> Result<PathBuf, String> {
    const HUGE: &str = "This file is larger than 2 GB, so it was not downloaded.";
    let why = |m: Miss| m.why().to_owned();
    let mut file = api.file(s, path, Who::User, None, || ()).await.map_err(why)?;
    let total = file.total();
    if total.is_some_and(|n| n > DOWNLOAD_BYTES) {
        return Err(why(file.refuse("too-large", HUGE)));
    }
    let mut part = Part::new(folder, name).map_err(not_saved)?;
    let (mut received, mut told) = (0, Instant::now());
    report(Progress::Running { received, total });
    while let Some(chunk) = file.chunk().await.map_err(why)? {
        received += chunk.as_ref().len() as u64;
        if received > DOWNLOAD_BYTES {
            return Err(why(file.refuse("too-large", HUGE)));
        }
        part.write(chunk.as_ref()).map_err(not_saved)?;
        if told.elapsed() >= Duration::from_millis(200) {
            told = Instant::now();
            report(Progress::Running { received, total });
        }
    }
    part.finish().map_err(not_saved)
}

// ---- sending

const CHUNK: usize = 64 * 1024;
const CHANGED: &str = "The file changed while it was being sent, so it was not sent.";
const UNREADABLE: &str = "The file could not be read, so it was not sent.";

/// A file on its way to a chat.
pub(crate) struct Outbound {
    pub rid: String,
    pub thread: Option<String>,
    pub text: String,
    pub file: Attachment,
}

/// How far an upload is, which decides what can still be taken back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stage {
    Waiting,
    Sending,
    /// The message has been asked for, so it may be there whatever happens now.
    Confirming,
}

/// Why a file was not sent, with the server's error if there was one.
pub(crate) struct NotSent {
    pub why: String,
    pub error: Option<Error>,
}

impl From<String> for NotSent {
    fn from(why: String) -> Self {
        Self { why, error: None }
    }
}

/// From the name's extension. The server shows pictures, sound and video by this.
fn content_type(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "gz" => "application/gzip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        _ => "application/octet-stream",
    }
}

/// Whether a file of this size may be sent. `limit` is the server's, where zero means no files at all.
fn check_size(size: u64, limit: Option<i64>) -> Result<u64, String> {
    match limit.map(|n| n.max(0) as u64) {
        Some(0) => Err("Sending files is switched off on this server.".into()),
        _ if size == 0 => Err("The file is empty, so it was not sent.".into()),
        Some(most) if size > most => Err(format!("The file is larger than the server allows ({} MB).", most / (1 << 20))),
        _ => Ok(size),
    }
}

/// The size of what is to be sent, if it can be.
async fn measure(source: &Source, limit: Option<i64>) -> Result<u64, String> {
    const NOT_A_FILE: &str = "Only ordinary files can be sent.";
    let path = match source {
        Source::Bytes(bytes) => return check_size(bytes.len() as u64, limit),
        Source::Path(path) => path,
    };
    // Windows has devices and pipes that look like files. Opening one can hang, so they are not even tried.
    if path.to_string_lossy().replace('/', "\\").starts_with(r"\\.\") || path.file_name().is_some_and(|n| is_device(&n.to_string_lossy())) {
        return Err(NOT_A_FILE.into());
    }
    let unopened = |_| "The file could not be opened.".to_owned();
    if !tokio::fs::metadata(path).await.map_err(unopened)?.is_file() {
        return Err(NOT_A_FILE.into());
    }
    let file = tokio::fs::File::open(path).await.map_err(unopened)?;
    check_size(file.metadata().await.map_err(unopened)?.len(), limit)
}

/// The next piece of a file that had `total` bytes when it was measured, of which `done` are read.
async fn next_chunk(from: &mut (impl AsyncRead + Unpin), total: u64, done: u64) -> Result<Option<Vec<u8>>, &'static str> {
    if done >= total {
        return Ok(None);
    }
    let mut chunk = vec![0; (total - done).min(CHUNK as u64) as usize];
    let n = from.read(&mut chunk).await.map_err(|_| UNREADABLE)?;
    if n == 0 {
        return Err(CHANGED);
    }
    chunk.truncate(n);
    // Looked for before the last piece leaves, so that the server never gets a file that is only a part.
    if done + n as u64 == total && from.read(&mut [0]).await.map_err(|_| UNREADABLE)? != 0 {
        return Err(CHANGED);
    }
    Ok(Some(chunk))
}

/// The request's body, read as it leaves. `moved` counts it, and `broken` says why it ended early.
fn body(from: Box<dyn AsyncRead + Send + Unpin>, total: u64, moved: Arc<AtomicU64>, broken: Arc<OnceLock<&'static str>>) -> reqwest::Body {
    reqwest::Body::wrap_stream(stream::try_unfold((from, 0), move |(mut from, done)| {
        let (moved, broken) = (moved.clone(), broken.clone());
        async move {
            match next_chunk(&mut from, total, done).await {
                Ok(chunk) => Ok(chunk.map(|chunk| {
                    let done = done + chunk.len() as u64;
                    moved.store(done, Ordering::Relaxed);
                    (chunk, (from, done))
                })),
                Err(why) => {
                    let _ = broken.set(why);
                    Err(io::Error::other(why))
                }
            }
        }
    }))
}

/// Sends a file and the message that shows it. Nothing is ever tried a second time.
/// `limit` is the server's largest file. Returns the message, as far as the server says.
pub(crate) async fn upload(api: &Api, s: &Session, out: Outbound, limit: Option<i64>, stage: &Cell<Stage>, mut report: impl FnMut(Sending)) -> Result<Option<Message>, NotSent> {
    let Outbound { rid, thread, text, file: Attachment { name, source } } = out;
    let not_sent = |e: Error| NotSent { why: match &e {
        Error::Rejected(why) => why.clone(),
        Error::Server(what) if what == "broken answer" => "The connection was lost, so the file was not sent.".into(),
        _ => format!("{e} The file was not sent."),
    }, error: Some(e) };
    // Looked at before waiting for our turn, so that a file that can't be sent is refused at once.
    measure(&source, limit).await?;
    let pass = api.gate.enter(Call::Media, Who::User).await.map_err(|why| not_sent(Error::Stopped(why)))?;
    let total = measure(&source, limit).await?;
    let from: Box<dyn AsyncRead + Send + Unpin> = match source {
        Source::Path(path) => Box::new(tokio::fs::File::open(path).await.map_err(|_| UNREADABLE.to_owned())?),
        Source::Bytes(bytes) => Box::new(io::Cursor::new(bytes)),
    };
    let name = safe_name(&name);
    let (moved, broken) = (Arc::new(AtomicU64::new(0)), Arc::new(OnceLock::new()));
    let part = reqwest::multipart::Part::stream_with_length(body(from, total, moved.clone(), broken.clone()), total)
        .mime_str(content_type(&name)).expect("a known type").file_name(name);
    stage.set(Stage::Sending);
    report(Sending::Running { sent: 0, total });
    let (mut told, mut last) = (Instant::now(), 0);
    let id = api.media(s, &rid, part, &moved, total, pass, |sent| {
        (told, last) = (Instant::now(), sent);
        report(Sending::Running { sent, total });
    }).await;
    // When the file itself was the trouble, that is what to say.
    let id = id.map_err(|e| broken.get().map_or_else(|| not_sent(e), |why| NotSent::from((*why).to_owned())))?;
    if last < total {
        tokio::time::sleep(REPORT_EVERY.saturating_sub(told.elapsed())).await;
        report(Sending::Running { sent: total, total });
    }
    api.confirm(s, &rid, &id, &text, thread.as_deref(), || stage.set(Stage::Confirming)).await.map_err(|e| match e {
        // Without a clear no, the message may be there.
        Error::Server(_) => NotSent { why: format!("{e} The file may or may not have been sent."), error: Some(e) },
        e => not_sent(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(what: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rocketoxide-files-{what}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_file_id_is_only_taken_from_a_file_address() {
        assert_eq!(file_id("/file-upload/aB3-_x/name.png"), Some("aB3-_x".into()));
        assert_eq!(file_id(&format!("/file-upload/{}/n", "a".repeat(64))).map(|s| s.len()), Some(64));
        let long = format!("/file-upload/{}/n", "a".repeat(65));
        for no in ["/file-upload//n", "/file-upload/abc", "/file-upload/../n", "/file-upload/a.b/n", "/file-upload/a b/n", "/file-upload/ά/n", "/avatar/abc/n",
            "http://localhost/file-upload/abc/n", "/file-upload/NUL/n", "/file-upload/com1/n", &long] {
            assert_eq!(file_id(no), None, "{no}");
        }
    }

    #[test]
    fn names_are_made_safe_for_windows() {
        for (from, to) in [
            ("menu.pdf", "menu.pdf"), ("Καλημέρα 2.txt", "Καλημέρα 2.txt"), (".gitignore", ".gitignore"),
            ("../../windows/evil.exe", "evil.exe"), ("c:\\temp\\x.txt", "x.txt"), ("a:b<c>d\"e|f?g*h\u{1}i\n.txt", "a_b_c_d_e_f_g_h_i_.txt"),
            ("CON", "_CON"), ("lpt1.txt", "_lpt1.txt"), ("Aux .log", "_Aux .log"), ("COM¹", "_COM¹"), ("console.txt", "console.txt"),
            ("name. . .", "name"), ("..", "file"), ("", "file"), ("   ", "file"), ("dir/", "file"),
            ("invoice\u{202e}fdp.exe", "invoicefdp.exe"),
        ] {
            assert_eq!(safe_name(from), to, "{from:?}");
        }
        let long = safe_name(&format!("{}.pdf", "ä".repeat(400)));
        assert!(long.chars().count() == 150 && long.ends_with("ä.pdf"));
        assert!(safe_name(&"🎉".repeat(400)).encode_utf16().count() <= 150);
        assert!(safe_name(&format!("x.{}", "y".repeat(400))).len() == 150);
        assert!(numbered(&long, 12).chars().count() == 150 && numbered(&long, 12).ends_with("ä (12).pdf"));
    }

    #[test]
    fn the_type_comes_from_the_name() {
        for (name, kind) in [("a.PNG", "image/png"), ("Καλημέρα.jpeg", "image/jpeg"), ("x.tar.gz", "application/gzip"), ("list.csv", "text/csv"),
            ("png", "application/octet-stream"), ("a.exe", "application/octet-stream"), ("", "application/octet-stream")] {
            assert_eq!(content_type(name), kind, "{name}");
        }
    }

    #[test]
    fn a_name_can_not_break_the_request() {
        let name = safe_name("..\\up/\"Καλημέρα\"\r\nContent-Type: x.txt");
        assert_eq!(name, "_Καλημέρα___Content-Type_ x.txt");
    }

    #[test]
    fn only_a_size_the_server_takes_is_sent() {
        assert_eq!(check_size(5, None), Ok(5));
        assert_eq!(check_size(5, Some(5)), Ok(5));
        assert!(check_size(6, Some(5)).unwrap_err().contains("larger"));
        assert!(check_size(0, None).unwrap_err().contains("empty"));
        assert!(check_size(1, Some(0)).unwrap_err().contains("switched off"));
    }

    #[tokio::test]
    async fn only_ordinary_files_are_measured() {
        let dir = folder("measure");
        for no in [dir.clone(), "NUL".into(), dir.join("nul.txt"), r"\\.\pipe\x".into(), "//./NUL".into(), dir.join("not there")] {
            assert!(measure(&Source::Path(no.clone()), None).await.is_err(), "{no:?}");
        }
        fs::write(dir.join("a"), "abc").unwrap();
        assert_eq!(measure(&Source::Path(dir.join("a")), None).await, Ok(3));
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_file_that_changes_size_is_given_up() {
        async fn read(holds: usize, measured: usize) -> Result<usize, &'static str> {
            let (mut from, mut done) = (io::Cursor::new(vec![7; holds]), 0);
            while let Some(chunk) = next_chunk(&mut from, measured as u64, done).await? {
                done += chunk.len() as u64;
            }
            Ok(done as usize)
        }
        let long = 2 * CHUNK + 5;
        assert_eq!(read(long, long).await, Ok(long));
        assert_eq!(read(long - 1, long).await, Err(CHANGED));
        assert_eq!(read(long + 1, long).await, Err(CHANGED));
        assert_eq!(read(CHUNK + 1, CHUNK).await, Err(CHANGED));
    }

    #[test]
    fn a_download_never_overwrites() {
        let dir = folder("names");
        fs::write(dir.join("menu.pdf"), "mine").unwrap();
        let (mut a, mut b) = (Part::new(&dir, "menu.pdf").unwrap(), Part::new(&dir, "menu.pdf").unwrap());
        assert_ne!(a.path, b.path, "two at once don't share a part file");
        a.write(b"a").unwrap();
        b.write(b"b").unwrap();
        fs::write(dir.join("menu (2).pdf"), "appeared meanwhile").unwrap();
        let (a, b) = (a.finish().unwrap(), b.finish().unwrap());
        assert_eq!((a.file_name().unwrap(), b.file_name().unwrap()), ("menu (3).pdf".as_ref(), "menu (4).pdf".as_ref()));
        assert_eq!(fs::read_to_string(dir.join("menu.pdf")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(dir.join("menu (2).pdf")).unwrap(), "appeared meanwhile");
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert!(fs::read_to_string(format!("{}:Zone.Identifier", a.display())).unwrap().contains("ZoneId=3"));
        drop(Part::new(&dir, "half").unwrap());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 4, "no part file stays behind");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_oldest_pictures_go_when_the_folder_is_full() {
        let dir = folder("limit");
        let now = SystemTime::now();
        for (name, age) in [("old", 300), ("middle", 200), ("new", 100), ("left.part", 50)] {
            fs::write(dir.join(name), [0; 100]).unwrap();
            File::options().write(true).open(dir.join(name)).unwrap().set_modified(now - Duration::from_secs(age)).unwrap();
        }
        tidy(&dir, 250, now);
        let mut left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["middle", "new"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_pictures_of_a_sensible_size_are_kept() {
        let png = |w: u32, h: u32| [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &w.to_be_bytes(), &h.to_be_bytes(), &[8, 2, 0, 0, 0, 0, 0, 0, 0]].concat();
        assert_eq!(check_picture(&png(8000, 5000)), Ok(()));
        assert_eq!(check_picture(&png(8001, 5000)), Err(TOO_LARGE));
        assert_eq!(check_picture(b"GIF89a\x10\0\x10\0\0\0\0"), Ok(()));
        for no in [&b"<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'/>"[..], b"BM\0\0\0\0\0\0\0\0\0\0\0\0\0\0", b"\x89PNG\r\n\x1a\n", b""] {
            assert_eq!(check_picture(no), Err(NOT_A_PICTURE));
        }
    }
}
