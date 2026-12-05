//! The optional My info password.
//!
//! The password becomes a 256-bit key with Argon2id (64 MiB, 3 passes), and
//! the My info data is encrypted with XChaCha20-Poly1305 under that key.
//! [`crate::store`] then encrypts the result with DPAPI as before, so the
//! file needs both the Windows user and the password.
//!
//! Sealed data: the header, then the ciphertext and its 16-byte tag. The
//! header is `IVMP`, a version byte, the Argon2 memory (KiB), passes and
//! lanes (u32 LE each), the 16-byte salt and the 24-byte nonce. It is
//! authenticated with the ciphertext (as associated data), so changing
//! the parameters or the salt makes the file unreadable rather than weaker.
//!
//! A fresh random nonce is drawn on every save. Only the derived key is
//! kept in memory, never the password, and it is wiped when dropped.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 4] = b"IVMP";
const VERSION: u8 = 1;
/// Shortest password accepted when one is set, in characters.
pub const MIN_CHARS: usize = 8;
/// Longest password the fields accept, in characters.
pub const MAX_CHARS: usize = 128;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;
const HEADER_LEN: usize = MAGIC.len() + 1 + 3 * 4 + SALT_LEN + NONCE_LEN;

/// Argon2id cost parameters, stored in the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    /// Memory in KiB.
    pub memory: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Cost {
    /// Used for every new password: 64 MiB, 3 passes, 1 lane.
    pub const DEFAULT: Self = Self { memory: 64 * 1024, passes: 3, lanes: 1 };

    /// Whether a file's parameters are in the range IVRed writes. Anything
    /// else is a damaged file, and can't make IVRed allocate gigabytes or
    /// run for minutes.
    pub fn is_valid(self) -> bool {
        (8 * 1024..=1024 * 1024).contains(&self.memory)
            && (1..=10).contains(&self.passes)
            && (1..=4).contains(&self.lanes)
    }
}

/// The key derived from the password, with the salt and cost it was
/// derived with (to save again without asking for the password).
pub struct Key {
    key: Zeroizing<[u8; KEY_LEN]>,
    salt: [u8; SALT_LEN],
    cost: Cost,
}

/// Never prints the key.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key({:?})", self.cost)
    }
}

impl Key {
    /// A key for a new password, with a fresh random salt.
    pub fn new(password: &str, cost: Cost) -> Result<Self, String> {
        let mut salt = [0; SALT_LEN];
        crate::platform::random(&mut salt)?;
        Self::derive(password, salt, cost)
    }

    fn derive(password: &str, salt: [u8; SALT_LEN], cost: Cost) -> Result<Self, String> {
        let fail = |e: argon2::Error| format!("Couldn't derive the key from the password: {e}");
        let params = Params::new(cost.memory, cost.passes, cost.lanes, Some(KEY_LEN)).map_err(fail)?;
        let mut key = Zeroizing::new([0; KEY_LEN]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &salt, &mut *key)
            .map_err(fail)?;
        Ok(Self { key, salt, cost })
    }

    /// Whether `password` is the one this key came from.
    pub fn matches(&self, password: &str) -> bool {
        Self::derive(password, self.salt, self.cost).is_ok_and(|k| {
            // Constant time, though only the user's own input is compared.
            k.key.iter().zip(self.key.iter()).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0
        })
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new((&*self.key).into())
    }
}

/// Encrypts `plain` under `key`, with a fresh random nonce.
pub fn seal(plain: &[u8], key: &Key) -> Result<Vec<u8>, String> {
    let mut nonce = [0; NONCE_LEN];
    crate::platform::random(&mut nonce)?;
    let mut out = Vec::with_capacity(HEADER_LEN + plain.len() + TAG_LEN);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    for n in [key.cost.memory, key.cost.passes, key.cost.lanes] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&key.salt);
    out.extend_from_slice(&nonce);
    let mut body = Zeroizing::new(plain.to_vec());
    let tag = key
        .cipher()
        .encrypt_inout_detached(&XNonce::from(nonce), &out, body.as_mut_slice().into())
        .map_err(|_| "Couldn't encrypt My info.".to_string())?;
    out.extend_from_slice(&body);
    out.extend_from_slice(&tag);
    Ok(out)
}

/// Why sealed data couldn't be opened.
#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The password is not the one it was sealed with.
    WrongPassword,
    Damaged,
}

/// Sealed data as read from the file, still encrypted.
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed {
    bytes: Vec<u8>,
    cost: Cost,
    salt: [u8; SALT_LEN],
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sealed({} bytes, {:?})", self.bytes.len(), self.cost)
    }
}

impl Sealed {
    /// Checks the header of sealed data (starting with [`MAGIC`]).
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let bad = || "The My info file is damaged.".to_string();
        if bytes.len() < HEADER_LEN + TAG_LEN || !bytes.starts_with(MAGIC) {
            return Err(bad());
        }
        if bytes[4] != VERSION {
            return Err("The My info file was saved by a newer IVRed.".into());
        }
        let n = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
        let cost = Cost { memory: n(5), passes: n(9), lanes: n(13) };
        if !cost.is_valid() {
            return Err(bad());
        }
        let salt = bytes[17..17 + SALT_LEN].try_into().expect("salt length");
        Ok(Self { bytes: bytes.to_vec(), cost, salt })
    }

    /// Derives the key from `password` and decrypts.
    pub fn open(&self, password: &str) -> Result<(Key, Zeroizing<Vec<u8>>), OpenError> {
        let key = Key::derive(password, self.salt, self.cost).map_err(|_| OpenError::Damaged)?;
        let plain = self.open_with(&key)?;
        Ok((key, plain))
    }

    fn open_with(&self, key: &Key) -> Result<Zeroizing<Vec<u8>>, OpenError> {
        let (header, rest) = self.bytes.split_at(HEADER_LEN);
        let (body, tag) = rest.split_at(rest.len() - TAG_LEN);
        let nonce: [u8; NONCE_LEN] = header[HEADER_LEN - NONCE_LEN..].try_into().expect("nonce length");
        let tag: [u8; TAG_LEN] = tag.try_into().expect("tag length");
        let mut plain = Zeroizing::new(body.to_vec());
        // The header is authenticated too: a wrong password and a changed
        // header both fail here, and can't be told apart.
        key.cipher()
            .decrypt_inout_detached(&XNonce::from(nonce), header, plain.as_mut_slice().into(), &tag.into())
            .map_err(|_| OpenError::WrongPassword)?;
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lowest valid cost, so the tests run fast.
    const CHEAP: Cost = Cost { memory: 8 * 1024, passes: 1, lanes: 1 };

    fn nonce(sealed: &[u8]) -> &[u8] {
        &sealed[HEADER_LEN - NONCE_LEN..HEADER_LEN]
    }

    #[test]
    fn sealed_data_opens_with_the_password_only() {
        let key = Key::new("correct horse", CHEAP).unwrap();
        let sealed = seal(b"IVMI\x01 fake entries", &key).unwrap();
        assert!(sealed.starts_with(b"IVMP\x01"));
        let parsed = Sealed::parse(&sealed).unwrap();
        let (again, plain) = parsed.open("correct horse").unwrap();
        assert_eq!(plain.as_slice(), b"IVMI\x01 fake entries");
        assert!(again.matches("correct horse") && key.matches("correct horse"));
        assert_eq!(parsed.open("correct horsE").unwrap_err(), OpenError::WrongPassword);
        assert!(!key.matches("Correct horse"));
        // The key re-derived on opening saves data the password opens.
        let resealed = seal(b"more", &again).unwrap();
        assert_eq!(Sealed::parse(&resealed).unwrap().open("correct horse").unwrap().1.as_slice(), b"more");
    }

    /// Every save draws a new nonce, so the same content never encrypts the
    /// same way twice.
    #[test]
    fn every_save_has_a_fresh_nonce() {
        let key = Key::new("correct horse", CHEAP).unwrap();
        let (a, b) = (seal(b"same content", &key).unwrap(), seal(b"same content", &key).unwrap());
        assert_ne!(nonce(&a), nonce(&b));
        assert_ne!(a[HEADER_LEN..], b[HEADER_LEN..], "ciphertext and tag differ");
        assert_eq!(a[..HEADER_LEN - NONCE_LEN], b[..HEADER_LEN - NONCE_LEN], "same key, salt and cost");
    }

    #[test]
    fn new_passwords_get_new_salts_and_the_default_cost() {
        let (a, b) = (Key::new("correct horse", CHEAP).unwrap(), Key::new("correct horse", CHEAP).unwrap());
        assert_ne!(a.salt, b.salt);
        assert_ne!(*a.key, *b.key);
        assert_eq!(Cost::DEFAULT, Cost { memory: 65536, passes: 3, lanes: 1 });
        assert!(Cost::DEFAULT.is_valid());
    }

    #[test]
    fn changed_or_damaged_data_is_refused() {
        let key = Key::new("correct horse", CHEAP).unwrap();
        let good = seal(b"fake entries", &key).unwrap();
        // Every byte matters: header (authenticated), ciphertext and tag.
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 1;
            let opened = Sealed::parse(&bad).map_err(|_| OpenError::Damaged).and_then(|s| s.open("correct horse"));
            assert!(opened.is_err(), "byte {at}");
        }
        for cut in 0..good.len() {
            let opened = Sealed::parse(&good[..cut]).map_err(|_| OpenError::Damaged).and_then(|s| s.open("x"));
            assert!(opened.is_err(), "cut at {cut}");
        }
        let mut newer = good.clone();
        newer[4] = 2;
        assert!(Sealed::parse(&newer).unwrap_err().contains("newer"));
    }

    /// How long unlocking takes at the real cost (run with `--release
    /// --ignored`): it must stay well under a second on an ordinary PC.
    #[test]
    #[ignore]
    fn default_cost_takes_a_moment() {
        let start = std::time::Instant::now();
        Key::new("correct horse", Cost::DEFAULT).unwrap();
        let took = start.elapsed();
        println!("Argon2id 64 MiB, 3 passes: {took:?}");
        assert!(took.as_secs_f32() < 2.0);
    }

    /// Parameters out of range are refused before any key is derived.
    #[test]
    fn costs_are_bounded() {
        let key = Key::new("correct horse", CHEAP).unwrap();
        let good = seal(b"fake entries", &key).unwrap();
        for (at, value) in [(5, 4 * 1024 * 1024), (5, 1024), (9, 0), (9, 1000), (13, 0), (13, 64)] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
            assert!(Sealed::parse(&bad).is_err(), "byte {at} = {value}");
        }
    }
}
