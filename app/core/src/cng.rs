//! Windows' own cryptography (CNG and DPAPI): random bytes, sealing small files, locking the key to the Windows
//! account, and what SQLCipher needs for the database. So no crypto library has to be built or shipped.

use std::ffi::{c_char, c_int, c_void};
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::*;

fn done(status: i32) -> io::Result<()> {
    if status == 0 { Ok(()) } else { Err(io::Error::other(format!("Windows could not encrypt or decrypt (error {status:#x})"))) }
}

pub fn random(out: &mut [u8]) -> io::Result<()> {
    // SAFETY: Windows writes as many bytes as the slice has.
    done(unsafe { BCryptGenRandom(BCRYPT_RNG_ALG_HANDLE, out.as_mut_ptr(), out.len() as u32, 0) })
}

/// HMAC-SHA-256.
pub fn keyed_hash(key: &[u8], data: &[u8]) -> io::Result<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: every pointer comes with the length of its slice.
    done(unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, key.as_ptr(), key.len() as u32, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) })?;
    Ok(out)
}

struct Key(BCRYPT_KEY_HANDLE);

impl Key {
    fn new(algorithm: BCRYPT_ALG_HANDLE, secret: &[u8]) -> io::Result<Self> {
        let mut key = null_mut();
        // SAFETY: without a buffer of ours Windows makes its own, which goes with the key.
        done(unsafe { BCryptGenerateSymmetricKey(algorithm, &mut key, null_mut(), 0, secret.as_ptr(), secret.len() as u32, 0) })?;
        Ok(Self(key))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: it was made in `new` and is not used after this.
        unsafe { BCryptDestroyKey(self.0) };
    }
}

pub const NONCE: usize = 12;
pub const TAG: usize = 16;

/// AES-256-GCM in place. `about` is not kept, but has to be the same for unsealing.
pub fn seal(key: &[u8; 32], nonce: &[u8; NONCE], about: &[u8], data: &mut [u8]) -> io::Result<[u8; TAG]> {
    let mut tag = [0; TAG];
    gcm(true, key, nonce, about, data, &mut tag)?;
    Ok(tag)
}

/// Fails when anything was changed.
pub fn unseal(key: &[u8; 32], nonce: &[u8; NONCE], about: &[u8], data: &mut [u8], mut tag: [u8; TAG]) -> io::Result<()> {
    gcm(false, key, nonce, about, data, &mut tag)
}

fn gcm(encrypt: bool, key: &[u8; 32], nonce: &[u8; NONCE], about: &[u8], data: &mut [u8], tag: &mut [u8; TAG]) -> io::Result<()> {
    let key = Key::new(BCRYPT_AES_GCM_ALG_HANDLE, key)?;
    let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32, dwInfoVersion: 1,
        pbNonce: nonce.as_ptr().cast_mut(), cbNonce: NONCE as u32,
        pbAuthData: about.as_ptr().cast_mut(), cbAuthData: about.len() as u32,
        pbTag: tag.as_mut_ptr(), cbTag: TAG as u32,
        ..Default::default()
    };
    let (length, at, mut written) = (data.len() as u32, data.as_mut_ptr(), 0);
    let run = if encrypt { BCryptEncrypt } else { BCryptDecrypt };
    // SAFETY: input and output may be the same buffer, and this mode writes as much as it reads. The tag is only
    // written when encrypting, and everything `info` points to outlives the call.
    done(unsafe { run(key.0, at, length, (&raw const info).cast(), null_mut(), 0, at, length, &mut written, 0) })
}

/// Locked to this Windows account on this PC.
pub fn lock(secret: &[u8]) -> io::Result<Vec<u8>> {
    // SAFETY: as in `protection`.
    protection(secret, |from, to| unsafe { CryptProtectData(from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, to) })
}

pub fn unlock(locked: &[u8]) -> io::Result<Vec<u8>> {
    // SAFETY: as in `protection`.
    protection(locked, |from, to| unsafe { CryptUnprotectData(from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, to) })
}

fn protection(input: &[u8], run: impl Fn(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> i32) -> io::Result<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr().cast_mut() };
    let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    if run(&from, &mut to) == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Windows filled `to` with a buffer that is ours to copy and to free.
    unsafe {
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(to.pbData.cast());
        Ok(out)
    }
}

// ---- SQLCipher

/// `sqlcipher_provider` in SQLCipher 4.21's own source.
#[repr(C)]
pub struct Provider {
    init: Option<extern "C" fn() -> c_int>,
    shutdown: Option<extern "C" fn()>,
    name: extern "C" fn(*mut c_void) -> *const c_char,
    add_random: extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int,
    random: extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int,
    hmac: unsafe extern "C" fn(*mut c_void, c_int, *const u8, c_int, *const u8, c_int, *const u8, c_int, *mut u8) -> c_int,
    kdf: unsafe extern "C" fn(*mut c_void, c_int, *const u8, c_int, *const u8, c_int, c_int, c_int, *mut u8) -> c_int,
    cipher: unsafe extern "C" fn(*mut c_void, c_int, *const u8, c_int, *const u8, *const u8, c_int, *mut u8) -> c_int,
    cipher_name: extern "C" fn(*mut c_void) -> *const c_char,
    key_size: extern "C" fn(*mut c_void) -> c_int,
    iv_size: extern "C" fn(*mut c_void) -> c_int,
    block_size: extern "C" fn(*mut c_void) -> c_int,
    hmac_size: extern "C" fn(*mut c_void, c_int) -> c_int,
    start: extern "C" fn(*mut *mut c_void) -> c_int,
    end: extern "C" fn(*mut *mut c_void) -> c_int,
    fips: extern "C" fn(*mut c_void) -> c_int,
    version: extern "C" fn(*mut c_void) -> *const c_char,
    next: *mut Provider,
}

const OK: c_int = 0;
const ERROR: c_int = 1;

fn answer(status: i32) -> c_int {
    if status == 0 { OK } else { ERROR }
}

/// By SQLCipher's numbers, with the length of the result.
fn hash(algorithm: c_int) -> Option<(BCRYPT_ALG_HANDLE, u32)> {
    match algorithm {
        0 => Some((BCRYPT_HMAC_SHA1_ALG_HANDLE, 20)),
        1 => Some((BCRYPT_HMAC_SHA256_ALG_HANDLE, 32)),
        2 => Some((BCRYPT_HMAC_SHA512_ALG_HANDLE, 64)),
        _ => None,
    }
}

extern "C" fn name(_: *mut c_void) -> *const c_char { c"cng".as_ptr() }
extern "C" fn version(_: *mut c_void) -> *const c_char { c"1".as_ptr() }
extern "C" fn cipher_name(_: *mut c_void) -> *const c_char { c"aes-256-cbc".as_ptr() }
extern "C" fn add_random(_: *mut c_void, _: *const c_void, _: c_int) -> c_int { OK } // Windows looks after its own
extern "C" fn key_size(_: *mut c_void) -> c_int { 32 }
extern "C" fn block_size(_: *mut c_void) -> c_int { 16 }
extern "C" fn hmac_size(_: *mut c_void, algorithm: c_int) -> c_int { hash(algorithm).map_or(0, |h| h.1 as c_int) }
extern "C" fn start_or_end(_: *mut *mut c_void) -> c_int { OK }
extern "C" fn fips(_: *mut c_void) -> c_int { 0 }

// SAFETY, for the functions below: SQLCipher passes buffers of the lengths it says, and room for the whole result.

extern "C" fn random_bytes(_: *mut c_void, out: *mut c_void, length: c_int) -> c_int {
    answer(unsafe { BCryptGenRandom(BCRYPT_RNG_ALG_HANDLE, out.cast(), length as u32, 0) })
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn hmac(_: *mut c_void, algorithm: c_int, key: *const u8, key_length: c_int, a: *const u8, a_length: c_int, b: *const u8, b_length: c_int, out: *mut u8) -> c_int {
    let Some((algorithm, size)) = hash(algorithm).filter(|_| !a.is_null()) else { return ERROR };
    unsafe {
        let mut hash = null_mut();
        if BCryptCreateHash(algorithm, &mut hash, null_mut(), 0, key, key_length as u32, 0) != 0 {
            return ERROR;
        }
        let ok = BCryptHashData(hash, a, a_length as u32, 0) == 0 && (b.is_null() || BCryptHashData(hash, b, b_length as u32, 0) == 0) && BCryptFinishHash(hash, out, size, 0) == 0;
        BCryptDestroyHash(hash);
        if ok { OK } else { ERROR }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn kdf(_: *mut c_void, algorithm: c_int, pass: *const u8, pass_length: c_int, salt: *const u8, salt_length: c_int, rounds: c_int, length: c_int, out: *mut u8) -> c_int {
    let Some((algorithm, _)) = hash(algorithm) else { return ERROR };
    answer(unsafe { BCryptDeriveKeyPBKDF2(algorithm, pass, pass_length as u32, salt, salt_length as u32, rounds as u64, out, length as u32, 0) })
}

/// Whole blocks only, so there is no padding.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn cipher(_: *mut c_void, encrypt: c_int, key: *const u8, key_length: c_int, iv: *const u8, data: *const u8, length: c_int, out: *mut u8) -> c_int {
    unsafe {
        let Ok(key) = Key::new(BCRYPT_AES_CBC_ALG_HANDLE, std::slice::from_raw_parts(key, key_length as usize)) else { return ERROR };
        let mut iv = iv.cast::<[u8; 16]>().read_unaligned(); // Windows changes it
        let mut written = 0;
        let run = if encrypt == 1 { BCryptEncrypt } else { BCryptDecrypt };
        let status = run(key.0, data, length as u32, null(), iv.as_mut_ptr(), 16, out, length as u32, &mut written, 0);
        if status == 0 && written == length as u32 { OK } else { ERROR }
    }
}

/// SQLCipher calls this once. `.cargo/config.toml` tells it the name.
#[unsafe(no_mangle)]
extern "C" fn rocketoxide_crypto(provider: *mut Provider) -> c_int {
    let ours = Provider {
        init: None, shutdown: None, name, add_random, random: random_bytes, hmac, kdf, cipher, cipher_name, key_size, iv_size: block_size, block_size, hmac_size,
        start: start_or_end, end: start_or_end, fips, version, next: null_mut(),
    };
    // SAFETY: SQLCipher has allocated it for us to fill.
    unsafe { provider.write(ours) };
    OK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
    }

    /// Published examples, so that another program with the key can read what this one writes.
    #[test]
    fn the_answers_are_the_standard_ones() {
        // RFC 4231, case 2, in one piece and in two.
        let long = hex("164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737");
        let (key, text) = (b"Jefe", b"what do ya want for nothing?");
        for cut in [text.len(), 10] {
            let mut out = [0; 64];
            let rest = if cut < text.len() { text[cut..].as_ptr() } else { null() };
            assert_eq!(unsafe { hmac(null_mut(), 2, key.as_ptr(), 4, text.as_ptr(), cut as i32, rest, (text.len() - cut) as i32, out.as_mut_ptr()) }, OK);
            assert_eq!(out.as_slice(), long);
        }
        assert_eq!(keyed_hash(key, text).unwrap().as_slice(), hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"));
        // NIST SP 800-38A, F.2.5 and F.2.6.
        let key = hex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
        let iv = hex("000102030405060708090a0b0c0d0e0f");
        let plain = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let secret = hex("f58c4c04d6e5f1ba779eabfb5f7bfbd69cfc4e967edb808d679f777bc6702c7d");
        for (encrypt, from, to) in [(1, &plain, &secret), (0, &secret, &plain)] {
            let mut out = [0; 32];
            assert_eq!(unsafe { cipher(null_mut(), encrypt, key.as_ptr(), 32, iv.as_ptr(), from.as_ptr(), 32, out.as_mut_ptr()) }, OK);
            assert_eq!(out.as_slice(), to);
        }
        // PBKDF2-HMAC-SHA512, "password" and "salt", one round.
        let mut out = [0; 64];
        assert_eq!(unsafe { kdf(null_mut(), 2, b"password".as_ptr(), 8, b"salt".as_ptr(), 4, 1, 64, out.as_mut_ptr()) }, OK);
        assert_eq!(out.as_slice(), hex("867f70cf1ade02cff3752599a3a53dc4af34c7a669815ae5d513554e1c8cf252c02d470a285a0501bad999bfe943c08f050235d7d68b1da55e63f73b60a57fce"));
    }

    #[test]
    fn a_locked_key_comes_back_and_a_changed_one_does_not() {
        let locked = lock(b"secret").unwrap();
        assert!(!locked.windows(6).any(|w| w == b"secret"));
        assert_eq!(unlock(&locked).unwrap(), b"secret");
        let mut changed = locked;
        *changed.last_mut().unwrap() ^= 1;
        assert!(unlock(&changed).is_err() && unlock(b"nonsense").is_err());
    }
}
