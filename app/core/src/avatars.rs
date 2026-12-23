//! Profile photos: who is asked for when, and how the answers are kept on this PC.
//!
//! One sealed file for each person or room: a line with the server's etag, then the photo. With nothing after that line
//! the file says "no photo", so the question is not asked again for a while.

use crate::api::{Api, Miss, Session};
use crate::files;
use crate::vault::Vault;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const BYTES: usize = 1_000_000;
/// Width or height. Anything larger is not a profile photo.
pub const SIDE: usize = 4096;
pub const FOLDER_LIMIT: u64 = 100_000_000;
/// Without an etag to tell us of a change, an answer counts this long.
const TRUSTED: Duration = Duration::from_secs(7 * 24 * 3600);
/// Longer than any real username or room id, and still a short enough file name.
const LONGEST: usize = 64;
const ETAG: usize = 100;

/// What the server says about a photo without being asked for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Told {
    Etag(String),
    /// There is none.
    No,
    /// No etag. Photos from before the server had etags look like this too, so only asking tells.
    NoEtag,
}

impl Told {
    pub fn new(etag: Option<String>, without: Self) -> Self {
        etag.map_or(without, |e| Self::Etag(tag(&e)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Avatar {
    /// By username.
    Person(String),
    /// A channel or private group, by its id.
    Room(String),
}

impl Avatar {
    /// Nothing for names no photo can belong to, such as the list of names of a chat between several people.
    pub fn name(&self) -> Option<&str> {
        let (Self::Person(name) | Self::Room(name)) = self;
        let fine = (1..=LONGEST).contains(&name.len()) && !matches!(name.as_str(), "." | "..") && !name.contains([',', ' ', '/', '\\']);
        fine.then_some(name)
    }
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("avatars")
}

/// Under a name that doesn't tell whose it is, and that can't lead elsewhere.
fn file(vault: &Vault, who: &Avatar) -> Option<PathBuf> {
    let letter = match who { Avatar::Person(_) => 'u', Avatar::Room(_) => 'r' };
    let hex: String = who.name()?.bytes().map(|b| format!("{b:02x}")).collect();
    Some(folder(vault.folder()).join(vault.hidden_name(&format!("{letter}{hex}")).ok()?))
}

/// Seals photos of an older version, which had the letter and the hexadecimal letters as their file name.
pub(crate) fn adopt(vault: &Vault) {
    vault.adopt(&folder(vault.folder()), Vault::hidden_name);
}

fn open(vault: &Vault, path: &Path) -> Option<(String, Vec<u8>)> {
    let mut all = vault.read(path, BYTES + 4 * ETAG + 1)?;
    let photo = all.split_off(all.iter().position(|b| *b == b'\n')? + 1);
    all.pop();
    Some((String::from_utf8(all).ok()?, photo))
}

/// The stored photo, if there is one. For reading off the window's thread.
pub fn read(vault: &Vault, who: &Avatar) -> Option<Vec<u8>> {
    answer(vault, who).filter(|p| !p.is_empty())
}

/// The same, but empty for someone who is known to have no photo.
pub fn answer(vault: &Vault, who: &Avatar) -> Option<Vec<u8>> {
    open(vault, &file(vault, who)?).map(|(_, photo)| photo)
}

/// The room's etag in one entry of the server's room list, or that it has no photo. Direct chats show the person's.
pub(crate) fn of_room(v: &Value) -> Option<(Avatar, Told)> {
    let room = v["t"].as_str().is_some_and(|t| t != "d");
    room.then(|| Some((Avatar::Room(v["_id"].as_str()?.to_owned()), Told::new(v["avatarETag"].as_str().map(str::to_owned), Told::No))))?
}

fn tag(etag: &str) -> String {
    etag.chars().filter(|c| !c.is_control()).take(ETAG).collect()
}

#[derive(Clone, Debug, PartialEq)]
struct Stored {
    etag: String,
    photo: bool,
    at: SystemTime,
}

fn stored(vault: &Vault, path: &Path) -> Option<Stored> {
    let at = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let (etag, photo) = open(vault, path)?;
    Some(Stored { etag, photo: !photo.is_empty(), at })
}

fn store(vault: &Vault, path: &Path, etag: &str, photo: &[u8]) -> io::Result<()> {
    vault.write(path, [etag.as_bytes(), b"\n", photo].concat())
}

#[derive(Debug, PartialEq)]
enum Step {
    Nothing,
    /// The server has said there is no photo: keep that, and drop a stored one.
    NoPhoto,
    Ask,
}

fn step(told: Option<&Told>, stored: Option<&Stored>, now: SystemTime) -> Step {
    match told {
        Some(Told::Etag(etag)) if stored.is_some_and(|s| s.etag == *etag) => Step::Nothing,
        Some(Told::Etag(_)) => Step::Ask,
        Some(Told::No) if stored.is_some_and(|s| !s.photo) => Step::Nothing,
        Some(Told::No) => Step::NoPhoto,
        // It had an etag, so it was removed.
        Some(Told::NoEtag) if stored.is_some_and(|s| !s.etag.is_empty()) => Step::NoPhoto,
        _ if stored.is_some_and(|s| now.duration_since(s.at).is_ok_and(|age| age < TRUSTED)) => Step::Nothing,
        _ => Step::Ask,
    }
}

/// The photo, or nothing for someone without one. The server answers that with a drawing of their initials.
pub(crate) async fn fetch(api: &Api, s: &Session, who: &Avatar, on_sent: impl FnOnce()) -> Result<Option<Vec<u8>>, Miss> {
    let mut answer = api.avatar(s, who, on_sent).await?;
    let drawing = answer.is_svg();
    if answer.total().is_some_and(|n| n > BYTES as u64) {
        return Err(answer.refuse("too-large", "This photo is too large."));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = answer.chunk().await? {
        bytes.extend_from_slice(chunk.as_ref());
        if bytes.len() > BYTES {
            return Err(answer.refuse("too-large", "This photo is too large."));
        }
    }
    judge(drawing, bytes).map_err(|(word, why)| answer.refuse(word, why))
}

fn judge(drawing: bool, bytes: Vec<u8>) -> Result<Option<Vec<u8>>, (&'static str, &'static str)> {
    if drawing || bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") {
        return Ok(None);
    }
    let size = files::looks_like_picture(&bytes).then(|| imagesize::blob_size(&bytes).ok()).flatten();
    match size {
        None => Err(("not-a-picture", "This is not a picture the app can show.")),
        Some(s) if s.width > SIDE || s.height > SIDE => Err(("too-large", "This photo is too large.")),
        Some(_) => Ok(Some(bytes)),
    }
}

/// What the engine knows about photos. It asks for those on screen only, one at a time.
pub(crate) struct Photos {
    vault: Vault,
    /// Those on screen, most important first.
    wanted: Vec<Avatar>,
    told: HashMap<Avatar, Told>,
    /// The first line of the files looked at.
    files: HashMap<Avatar, Option<Stored>>,
    /// Not asked for again before the photo changes, or before the next connection if it only was a bad moment.
    failed: HashMap<Avatar, Miss>,
    /// The list of who is online has come, or will not. Until then it may still save a question.
    pub ready: bool,
}

impl Photos {
    pub fn new(vault: Vault) -> Self {
        Self { vault, wanted: vec![], told: HashMap::new(), files: HashMap::new(), failed: HashMap::new(), ready: false }
    }

    pub fn want(&mut self, list: Vec<Avatar>) {
        self.wanted = list;
    }

    pub fn wants(&self, who: &Avatar) -> bool {
        self.wanted.contains(who)
    }

    pub fn learn(&mut self, who: Avatar, told: Told) {
        if self.told.get(&who) != Some(&told) {
            self.failed.remove(&who);
            self.told.insert(who, told);
        }
    }

    /// The connection is gone, so what we know about people may be out of date by the time it is back.
    pub fn disconnect(&mut self) {
        self.ready = false;
        self.told.retain(|who, _| matches!(who, Avatar::Room(_)));
        self.failed.retain(|_, why| matches!(why, Miss::Refused(_)));
    }

    /// Logged out: nothing of the other account stays, on the disk or here.
    pub fn forget(&mut self) {
        clear(self.vault.folder());
        *self = Self::new(self.vault.clone());
    }

    /// Who to ask the server about now. `changed` gets those whose stored photo went without a question.
    pub fn next(&mut self, changed: &mut Vec<Avatar>) -> Option<Avatar> {
        let now = SystemTime::now();
        for who in &self.wanted {
            if self.failed.contains_key(who) || matches!(who, Avatar::Person(_)) && !self.ready {
                continue;
            }
            let Some(path) = file(&self.vault, who) else { continue };
            let held = self.files.entry(who.clone()).or_insert_with(|| stored(&self.vault, &path));
            match step(self.told.get(who), held.as_ref(), now) {
                Step::Nothing => {}
                Step::Ask => return Some(who.clone()),
                Step::NoPhoto => {
                    if held.as_ref().is_some_and(|s| s.photo) {
                        changed.push(who.clone());
                    }
                    // If it can't be written, a stored photo must not stay either.
                    if store(&self.vault, &path, "", b"").is_err() {
                        let _ = fs::remove_file(&path);
                    }
                    *held = Some(Stored { etag: String::new(), photo: false, at: now });
                }
            }
        }
        None
    }

    /// Keeps the answer. True when what should be shown is different now.
    pub fn arrived(&mut self, who: &Avatar, result: Result<Option<Vec<u8>>, Miss>) -> bool {
        let Some(path) = file(&self.vault, who) else { return false };
        let photo = match result {
            Ok(p) => p,
            Err(why) => {
                self.failed.insert(who.clone(), why);
                return false;
            }
        };
        let had = self.files.get(who).is_some_and(|s| s.as_ref().is_some_and(|s| s.photo));
        let etag = match self.told.get(who) { Some(Told::Etag(e)) => e.clone(), _ => String::new() };
        let has = photo.is_some();
        if let Err(e) = store(&self.vault, &path, &etag, &photo.unwrap_or_default()) {
            self.failed.insert(who.clone(), Miss::Refused(e.to_string()));
            return false;
        }
        self.files.insert(who.clone(), Some(Stored { etag, photo: has, at: SystemTime::now() }));
        had || has
    }
}

pub(crate) fn clear(data: &Path) {
    let _ = fs::remove_dir_all(folder(data));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str) -> Avatar {
        Avatar::Person(name.into())
    }

    fn vault(what: &str) -> Vault {
        Vault::open(&crate::vault::test_folder(&format!("avatars-{what}"))).unwrap()
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        [&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..], &width.to_be_bytes(), &height.to_be_bytes(), &[8, 6, 0, 0, 0, 0, 0, 0, 0]].concat()
    }

    #[test]
    fn a_drawing_means_no_photo_and_only_sensible_pictures_are_kept() {
        assert_eq!(judge(true, png(10, 10)), Ok(None), "the type says it is a drawing");
        assert_eq!(judge(false, b"<svg xmlns=".to_vec()), Ok(None));
        assert_eq!(judge(false, b"<?xml version".to_vec()), Ok(None));
        assert_eq!(judge(false, png(200, 200)), Ok(Some(png(200, 200))));
        assert!(judge(false, png(SIDE as u32 + 1, 1)).is_err());
        assert!(judge(false, png(1, SIDE as u32 + 1)).is_err());
        assert!(judge(false, b"<html>".to_vec()).is_err());
        assert!(judge(false, vec![]).is_err());
    }

    #[test]
    fn no_name_leads_outside_the_folder() {
        let v = vault("names");
        for name in ["..\\..\\x", "../x", "a/b", "..", ".", "", "a, b", &"x".repeat(LONGEST + 1)] {
            assert_eq!(file(&v, &person(name)), None, "{name:?}");
        }
        for name in ["CON", "a:b", "x.", "%2e%2e", "Μαρία"] {
            let path = file(&v, &person(name)).unwrap();
            assert_eq!(path.parent(), Some(folder(v.folder()).as_path()));
            assert!(path.file_name().unwrap().to_str().unwrap().bytes().all(|b| b.is_ascii_hexdigit()), "{path:?}");
        }
        assert_ne!(file(&v, &person("Bo")), file(&v, &person("bo")));
        assert_ne!(file(&v, &person("bo")), file(&v, &Avatar::Room("bo".into())));
        let _ = fs::remove_dir_all(v.folder());
    }

    #[test]
    fn a_photo_of_an_older_version_is_found_under_its_new_name() {
        let v = vault("older");
        fs::create_dir(folder(v.folder())).unwrap();
        fs::write(folder(v.folder()).join("u626f"), [b"etag\n".as_slice(), &png(1, 1)].concat()).unwrap();
        adopt(&v);
        assert_eq!(read(&v, &person("bo")), Some(png(1, 1)));
        assert_eq!(stored(&v, &file(&v, &person("bo")).unwrap()).unwrap().etag, "etag");
        assert_eq!(fs::read_dir(folder(v.folder())).unwrap().count(), 1);
        let _ = fs::remove_dir_all(v.folder());
    }

    #[test]
    fn an_answer_counts_for_seven_days_unless_the_etag_says_otherwise() {
        let now = SystemTime::now();
        let kept = |etag: &str, photo, days: u64| Stored { etag: etag.into(), photo, at: now - Duration::from_secs(days * 24 * 3600) };
        let etag = |e: &str| Told::Etag(e.into());
        assert_eq!((step(None, None, now), step(Some(&Told::NoEtag), None, now)), (Step::Ask, Step::Ask));
        for photo in [true, false] {
            assert_eq!(step(None, Some(&kept("", photo, 6)), now), Step::Nothing);
            assert_eq!(step(None, Some(&kept("", photo, 7)), now), Step::Ask);
            assert_eq!(step(Some(&etag("a")), Some(&kept("a", photo, 100)), now), Step::Nothing);
            assert_eq!(step(Some(&etag("b")), Some(&kept("a", photo, 0)), now), Step::Ask);
            assert_eq!(step(Some(&Told::NoEtag), Some(&kept("", photo, 6)), now), Step::Nothing, "a photo from before etags");
            assert_eq!(step(Some(&Told::NoEtag), Some(&kept("", photo, 7)), now), Step::Ask);
        }
        assert_eq!(step(Some(&etag("a")), None, now), Step::Ask);
        assert_eq!(step(Some(&Told::No), None, now), Step::NoPhoto);
        for told in [Told::No, Told::NoEtag] {
            assert_eq!(step(Some(&told), Some(&kept("a", true, 0)), now), Step::NoPhoto, "it had one");
        }
        assert_eq!(step(Some(&Told::No), Some(&kept("", true, 0)), now), Step::NoPhoto);
        assert_eq!(step(Some(&Told::No), Some(&kept("", false, 100)), now), Step::Nothing);
    }

    #[test]
    fn a_photo_is_asked_for_once_and_a_failure_not_again() {
        let v = vault("once");
        let (mut p, mut changed) = (Photos::new(v.clone()), vec![]);
        let (ann, bo, cy) = (person("ann"), person("bo"), person("cy"));
        p.want(vec![ann.clone(), bo.clone(), cy.clone()]);
        assert_eq!(p.next(&mut changed), None, "not before the list of who is online");
        p.ready = true;
        assert_eq!(p.next(&mut changed), Some(ann.clone()));
        assert!(p.arrived(&ann, Ok(Some(png(10, 10)))));
        assert_eq!(read(&v, &ann), Some(png(10, 10)));
        assert_eq!(p.next(&mut changed), Some(bo.clone()));
        assert!(!p.arrived(&bo, Ok(None)), "there were initials before, and there still are");
        assert_eq!(read(&v, &bo), None);
        assert!(!p.arrived(&cy, Err(Miss::Later("no".into()))));
        assert_eq!(p.next(&mut changed), None);
        p.disconnect();
        p.ready = true;
        assert_eq!(p.next(&mut changed), Some(cy.clone()), "the next connection may do better");
        assert!(!p.arrived(&cy, Err(Miss::Refused("broken".into()))));
        p.disconnect();
        p.ready = true;
        assert_eq!(p.next(&mut changed), None);
        p.learn(cy.clone(), Told::Etag("new".into()));
        assert_eq!(p.next(&mut changed), Some(cy.clone()), "another photo now");

        // The next start knows from the files.
        let mut again = Photos::new(v.clone());
        again.ready = true;
        again.want(vec![ann.clone(), bo.clone()]);
        assert_eq!(again.next(&mut changed), None);
        again.learn(ann.clone(), Told::No);
        assert_eq!((again.next(&mut changed), changed.as_slice()), (None, [ann.clone()].as_slice()), "removed, without a question");
        assert_eq!(read(&v, &ann), None);
        again.learn(bo.clone(), Told::Etag("new".into()));
        assert_eq!(again.next(&mut changed), Some(bo.clone()));
        again.forget();
        assert!(!folder(v.folder()).exists());
        let _ = fs::remove_dir_all(v.folder());
    }
}
