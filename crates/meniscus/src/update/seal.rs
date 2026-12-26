//! Whether something is ours and whole: its SHA-256, and an ECDSA P-256 signature by the key this program was built with.
//! Both by Windows itself.

use std::io::Read;
use windows::Win32::Security::Cryptography::*;

/// The public half of the key: its two numbers, one after the other.
pub type Key = [u8; 64];

/// `N` bytes written as hex, and nothing else.
pub fn bytes<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let hex = hex.trim().as_bytes();
    if hex.len() != 2 * N {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = [0; N];
    for (to, two) in out.iter_mut().zip(hex.chunks(2)) {
        *to = digit(two[0])? << 4 | digit(two[1])?;
    }
    Some(out)
}

/// A hash in the making, destroyed when dropped.
struct Hash(BCRYPT_HASH_HANDLE);

impl Drop for Hash {
    fn drop(&mut self) {
        // SAFETY: made in `sha256`, destroyed once.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

/// The SHA-256 of all that is left to read in `from`, and how much that was. None for more than `most` bytes.
pub fn sha256(mut from: impl Read, most: u64) -> Option<([u8; 32], u64)> {
    let mut hash = Hash(BCRYPT_HASH_HANDLE::default());
    let mut part = vec![0; 1 << 18];
    let (mut out, mut all) = ([0; 32], 0);
    // SAFETY: a hash of our own over buffers of ours.
    unsafe {
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash.0, None, None, 0).ok().ok()?;
        loop {
            let n = from.read(&mut part).ok()?;
            if n == 0 {
                break;
            }
            all += n as u64;
            if all > most {
                return None;
            }
            BCryptHashData(hash.0, &part[..n], 0).ok().ok()?;
        }
        BCryptFinishHash(hash.0, &mut out, 0).ok().ok()?;
    }
    Some((out, all))
}

/// Whether `seal` was made over `what` with the other half of `key`. Whatever goes wrong here is a no.
pub fn is_by(key: &Key, what: &[u8], seal: &[u8; 64]) -> bool {
    let Some((sum, _)) = sha256(what, u64::MAX) else { return false };
    let mut blob = Vec::with_capacity(72);
    blob.extend(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend(32u32.to_le_bytes());
    blob.extend(key);
    // SAFETY: a key made from a blob of the shape Windows asks for, destroyed here.
    unsafe {
        let mut public = BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut public, &blob, 0).is_err() {
            return false;
        }
        let good = BCryptVerifySignature(public, None, &sum, seal, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(public);
        good
    }
}

/// A key pair for tests, which signs as dev/release.ps1 does.
#[cfg(test)]
pub struct Pair(BCRYPT_KEY_HANDLE);

#[cfg(test)]
impl Pair {
    pub fn new() -> Self {
        let mut key = BCRYPT_KEY_HANDLE::default();
        // SAFETY: a new key of this test.
        unsafe {
            BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut key, 256, 0).ok().unwrap();
            BCryptFinalizeKeyPair(key, 0).ok().unwrap();
        }
        Self(key)
    }

    pub fn public(&self) -> Key {
        let (mut blob, mut n) = ([0; 72], 0);
        // SAFETY: into a buffer of the size of such a key.
        unsafe { BCryptExportKey(self.0, None, BCRYPT_ECCPUBLIC_BLOB, Some(&mut blob), &mut n, 0).ok().unwrap() };
        assert_eq!(n, 72);
        blob[8..].try_into().unwrap()
    }

    pub fn signs(&self, what: &[u8]) -> [u8; 64] {
        let (mut out, mut n) = ([0; 64], 0);
        let sum = sha256(what, u64::MAX).unwrap().0;
        // SAFETY: as above.
        unsafe { BCryptSignHash(self.0, None, &sum, Some(&mut out), &mut n, BCRYPT_FLAGS(0)).ok().unwrap() };
        assert_eq!(n, 64);
        out
    }
}

#[cfg(test)]
impl Drop for Pair {
    fn drop(&mut self) {
        // SAFETY: made in `new`.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

#[cfg(test)]
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_key_over_the_very_words_is_good() {
        let (ours, theirs) = (Pair::new(), Pair::new());
        let (key, words) = (ours.public(), b"{\"version\":\"0.4.0\"}");
        let seal = ours.signs(words);
        assert!(is_by(&key, words, &seal));
        assert!(!is_by(&key, b"{\"version\":\"0.4.1\"}", &seal), "other words");
        assert!(!is_by(&key, b"", &seal));
        assert!(!is_by(&key, words, &theirs.signs(words)), "another key");
        assert!(!is_by(&theirs.public(), words, &seal));
        for at in [0, 31, 32, 63] {
            let mut bent = seal;
            bent[at] ^= 1;
            assert!(!is_by(&key, words, &bent), "one bit at {at}");
        }
        assert!(!is_by(&key, words, &[0; 64]));
        // No key at all is no key that says yes.
        assert!(!is_by(&[0; 64], words, &seal) && !is_by(&[0; 64], words, &[0; 64]) && !is_by(&[0xff; 64], words, &seal));
    }

    /// Made by .NET, as dev/release.ps1 does it, with a key that was thrown away.
    #[test]
    fn one_from_the_release_script_is_read() {
        let key = bytes("0b1931751c8519fec948fe186efe65f741b3774164610548eab3d3f25acda9b63de13de569b403b2b7707d13b35d4c26bc2f342de4a04e54b55b596a490dad87").unwrap();
        let seal = bytes("be24a4b33f9b0b9df08832a206a4dae42f6b46d3b076aa2d40c6cb1d3d8588c81c78772d6550cc933a9830f6105a502b1ba306ce30681a81bf44aa05ca9d4a7d").unwrap();
        assert!(is_by(&key, br#"{"version":"0.4.0"}"#, &seal) && !is_by(&key, br#"{"version":"0.5.0"}"#, &seal));
    }

    #[test]
    fn sums_are_the_known_ones() {
        assert_eq!(hex(&sha256(&b"abc"[..], 3).unwrap().0), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256(&b"abc"[..], 2), None, "more than was asked for");
        assert_eq!(sha256(&b""[..], 0).unwrap().1, 0);
    }

    #[test]
    fn hex_is_read_and_nothing_else() {
        assert_eq!(bytes::<3>(" 00fFa1\r\n"), Some([0, 255, 0xa1]));
        for bad in ["", "00ff", "00ffa1a", "00ffa1a1", "00ffg1", "+0ffa1", "00 fa1", "00ff\u{e9}"] {
            assert_eq!(bytes::<3>(bad), None, "{bad}");
        }
    }
}
