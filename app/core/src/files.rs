//! Pictures kept on the PC and files the user downloads: everything about files that touches the disk.
//! The bytes and the names come from other people, so neither is trusted.

use crate::api::{Api, Miss, Session};
use crate::gate::Who;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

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

fn looks_like_picture(start: &[u8]) -> bool {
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
