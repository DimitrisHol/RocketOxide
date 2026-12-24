//! The key that makes what is stored unreadable outside this Windows account, and the small files kept with it.

use crate::cng::{self, NONCE, TAG};
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// In front of every sealed file.
const MARK: &[u8] = b"ROX\x01";
/// Windows' answers when a locked key is not for this account, or damaged: ERROR_FILE_NOT_FOUND (its own key is
/// gone), ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, NTE_BAD_DATA, NTE_BAD_KEY_STATE and NTE_NO_KEY. After any
/// other, trying again may help.
const LOST: [u32; 6] = [2, 13, 87, 0x8009_0005, 0x8009_000b, 0x8009_000d];

/// The data folder and its keys. Cheap to copy.
#[derive(Clone)]
pub struct Vault(Arc<Inner>);

struct Inner {
    data: PathBuf,
    database: [u8; 32],
    files: [u8; 32],
    new: bool,
}

impl Vault {
    /// Makes a key when there is none, or when Windows can't unlock the one there is.
    pub fn open(data: &Path) -> io::Result<Self> {
        let file = data.join("key");
        let held = match fs::read(&file) {
            Ok(locked) => match cng::unlock(&locked) {
                Ok(key) => Some(key).filter(|k| k.len() == 32),
                Err(e) if e.raw_os_error().is_some_and(|c| LOST.contains(&(c as u32))) => None,
                Err(e) => return Err(io::Error::other(format!("Windows could not unlock the stored messages. Try again in a moment. ({e})"))),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let new = held.is_none();
        let key = match held {
            Some(k) => k,
            None => {
                let mut k = vec![0; 32];
                cng::random(&mut k)?;
                if file.exists() {
                    fs::rename(&file, data.join("key-unreadable"))?;
                }
                // It has to be on the disk before anything is encrypted with it.
                let part = data.join("key.part");
                let mut f = fs::File::create(&part)?;
                f.write_all(&cng::lock(&k)?)?;
                f.sync_all()?;
                drop(f);
                fs::rename(&part, &file)?;
                k
            }
        };
        Ok(Self(Arc::new(Inner { data: data.to_owned(), database: cng::keyed_hash(&key, b"database")?, files: cng::keyed_hash(&key, b"files")?, new })))
    }

    pub fn folder(&self) -> &Path {
        &self.0.data
    }

    /// The key itself, as SQLCipher wants it when nothing is to be derived from a password.
    pub(crate) fn database_key(&self) -> String {
        format!("x'{}'", hex(&self.0.database))
    }

    /// A file name that doesn't tell what it stands for.
    pub(crate) fn hidden_name(&self, name: &str) -> io::Result<String> {
        Ok(hex(&cng::keyed_hash(&self.0.files, name.as_bytes())?[..16]))
    }

    /// Under another name first, so a half-written file is never read.
    pub(crate) fn write(&self, path: &Path, mut bytes: Vec<u8>) -> io::Result<()> {
        fs::create_dir_all(path.parent().expect("inside the folder"))?;
        let mut nonce = [0; NONCE];
        cng::random(&mut nonce)?;
        let tag = cng::seal(&self.0.files, &nonce, about(path), &mut bytes)?;
        let part = path.with_extension("part");
        let done = fs::write(&part, [MARK, &nonce, &tag, &bytes].concat()).and_then(|()| fs::rename(&part, path));
        if done.is_err() {
            let _ = fs::remove_file(&part);
        }
        done
    }

    /// Nothing when it isn't there, is larger than `limit`, or can't be unsealed.
    pub fn read(&self, path: &Path, limit: usize) -> Option<Vec<u8>> {
        let mut all = Vec::new();
        fs::File::open(path).ok()?.take((MARK.len() + NONCE + TAG + limit + 1) as u64).read_to_end(&mut all).ok()?;
        let (nonce, rest) = all.strip_prefix(MARK)?.split_first_chunk::<NONCE>()?;
        let (tag, sealed) = rest.split_first_chunk::<TAG>()?;
        let mut bytes = sealed.to_vec();
        (bytes.len() <= limit && cng::unseal(&self.0.files, nonce, about(path), &mut bytes, *tag).is_ok()).then_some(bytes)
    }

    /// Whether the key was made just now, so whatever is sealed already can't be read any more.
    pub(crate) fn is_new(&self) -> bool {
        self.0.new
    }

    /// Seals what an older version left readable in a folder, under the name `rename` gives it. After the key was
    /// lost, what was sealed with it goes.
    pub(crate) fn adopt(&self, folder: &Path, rename: impl Fn(&Self, &str) -> io::Result<String>) {
        let all: Vec<_> = fs::read_dir(folder).into_iter().flatten().flatten().collect(); // before there are new ones
        for entry in all {
            let path = entry.path();
            let mut start = [0; 4];
            let sealed = fs::File::open(&path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == *MARK;
            if sealed && !self.is_new() || path.extension().is_some() {
                continue;
            }
            if !sealed && let (Ok(bytes), Some(Ok(name))) = (fs::read(&path), entry.file_name().to_str().map(|n| rename(self, n))) {
                let to = folder.join(name);
                let made = entry.metadata().and_then(|m| m.modified());
                if self.write(&to, bytes).is_err() {
                    continue;
                }
                if let (Ok(f), Ok(made)) = (fs::File::options().write(true).open(&to), made) {
                    let _ = f.set_modified(made); // the oldest go first when the folder is full
                }
                if to == path {
                    continue;
                }
            }
            let _ = fs::remove_file(path);
        }
    }
}

/// Sealed together with the file, so that one can't pass for another.
fn about(path: &Path) -> &[u8] {
    path.file_name().unwrap_or_default().as_encoded_bytes()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An empty folder of its own for each test.
#[cfg(test)]
pub(crate) fn test_folder(what: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rocketoxide-{what}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_come_back_only_unchanged_under_their_own_name_and_with_the_key() {
        let d = test_folder("vault");
        let v = Vault::open(&d).unwrap();
        let (a, b) = (d.join("a"), d.join("b"));
        v.write(&a, b"a picture".to_vec()).unwrap();
        let raw = fs::read(&a).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"picture"));
        assert_eq!((v.read(&a, 9).as_deref(), v.read(&a, 8)), (Some(&b"a picture"[..]), None));
        v.write(&b, vec![]).unwrap();
        assert_eq!(v.read(&b, 9), Some(vec![]));
        fs::copy(&a, &b).unwrap();
        assert_eq!(v.read(&b, 9), None, "another name");
        for i in 0..raw.len() {
            let mut changed = raw.clone();
            changed[i] ^= 1;
            fs::write(&a, changed).unwrap();
            assert_eq!(v.read(&a, 9), None, "byte {i}");
        }
        fs::write(&a, &raw).unwrap();
        let again = Vault::open(&d).unwrap();
        assert!(v.is_new() && !again.is_new());
        assert_eq!((again.read(&a, 9), again.database_key()), (Some(b"a picture".to_vec()), v.database_key()));

        // Another account, or a damaged key: a new one, and the old one is kept beside it.
        fs::write(d.join("key"), b"not for us").unwrap();
        let other = Vault::open(&d).unwrap();
        assert!(other.is_new() && other.read(&a, 9).is_none() && other.database_key() != v.database_key());
        assert_eq!(fs::read(d.join("key-unreadable")).unwrap(), b"not for us");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn readable_files_of_an_older_version_are_sealed() {
        let d = test_folder("adopt");
        let v = Vault::open(&d).unwrap();
        let folder = d.join("pictures");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("one"), b"plain").unwrap();
        v.adopt(&folder, |_, n| Ok(format!("{n}-hidden")));
        assert_eq!(v.read(&folder.join("one-hidden"), 100).as_deref(), Some(&b"plain"[..]));
        assert!(!folder.join("one").exists());
        fs::write(folder.join("two"), b"plain too").unwrap();
        let later = Vault::open(&d).unwrap();
        later.adopt(&folder, |_, n| Ok(n.into()));
        assert_eq!((later.read(&folder.join("one-hidden"), 100).is_some(), later.read(&folder.join("two"), 100).as_deref()), (true, Some(&b"plain too"[..])));
        fs::remove_file(d.join("key")).unwrap();
        Vault::open(&d).unwrap().adopt(&folder, |_, n| Ok(n.into()));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "nobody can read them any more");
        let _ = fs::remove_dir_all(&d);
    }
}
