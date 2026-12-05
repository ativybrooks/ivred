//! The only files IVRed writes besides exports, both in `%APPDATA%\ivred\`:
//!
//! - `settings.txt`: non-sensitive settings as plain `key=value` lines
//!   (rule switches, box padding, Hide length, PDF export quality). Never
//!   file names, paths or anything from a document.
//! - `myinfo.bin`: the "My info" entries, encrypted with Windows DPAPI for
//!   the current Windows user (see [`crate::platform::protect`]). With a
//!   My info password, the entries are first encrypted with a key derived
//!   from it (see [`crate::password`]); whether a password is set is read
//!   from the file itself, never from `settings.txt`.
//!
//! Both are written to a temporary file next to the target, flushed to
//! disk, and renamed over it, so a crash never leaves half a file. Unknown or invalid settings are
//! ignored (their defaults apply); a My info file that can't be decrypted or
//! read is reported, never silently replaced.

use crate::flatten::{self, PageImages};
use crate::myinfo::{Entry, MAX_ENTRIES, MAX_LABEL_LEN, MAX_VALUE_LEN};
use crate::password::{self, Key, OpenError, Sealed};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const SETTINGS_FILE: &str = "settings.txt";
pub const MY_INFO_FILE: &str = "myinfo.bin";

/// `%APPDATA%\ivred`, or `None` if Windows doesn't say where that is.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").filter(|v| !v.is_empty()).map(|a| PathBuf::from(a).join("ivred"))
}

pub const DEFAULT_PADDING: f32 = 3.0;
pub const MAX_PADDING: f32 = 20.0;

/// Everything in `settings.txt`.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub padding: f32,
    pub hide_length: bool,
    pub pdf: flatten::Options,
    /// Ids of the detection rules switched off (all are on by default).
    pub disabled_rules: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            padding: DEFAULT_PADDING,
            hide_length: false,
            pdf: flatten::Options::default(),
            disabled_rules: BTreeSet::new(),
        }
    }
}

fn images_name(i: PageImages) -> &'static str {
    match i {
        PageImages::Auto => "smaller",
        PageImages::Jpeg => "jpeg",
        PageImages::Lossless => "lossless",
    }
}

impl Settings {
    pub fn to_text(&self) -> String {
        let mut s = String::from("# IVRed settings. Only these options are saved; delete this file to reset them.\n");
        s += &format!("padding={}\n", self.padding);
        s += &format!("hide_length={}\n", self.hide_length);
        s += &format!("pdf_dpi={}\n", self.pdf.dpi);
        s += &format!("pdf_pages={}\n", images_name(self.pdf.images));
        for id in &self.disabled_rules {
            s += &format!("rule_off={id}\n");
        }
        s
    }

    /// Reads `to_text`'s format. Lines it doesn't understand are skipped.
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.trim().split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "padding" => {
                    if let Ok(p) = value.parse::<f32>()
                        && (0.0..=MAX_PADDING).contains(&p)
                    {
                        s.padding = p.round();
                    }
                }
                "hide_length" => s.hide_length = value == "true",
                "pdf_dpi" => {
                    if let Ok(d) = value.parse()
                        && flatten::DPIS.contains(&d)
                    {
                        s.pdf.dpi = d;
                    }
                }
                "pdf_pages" => {
                    if let Some(i) = [PageImages::Auto, PageImages::Jpeg, PageImages::Lossless]
                        .into_iter()
                        .find(|i| images_name(*i) == value)
                    {
                        s.pdf.images = i;
                    }
                }
                "rule_off" if !value.is_empty() && value.len() <= 40 => {
                    s.disabled_rules.insert(value.to_string());
                }
                _ => {}
            }
        }
        s
    }
}

/// The saved settings, or the defaults when there are none (or no folder).
pub fn load_settings(dir: &Path) -> Settings {
    std::fs::read_to_string(dir.join(SETTINGS_FILE)).map(|t| Settings::parse(&t)).unwrap_or_default()
}

pub fn save_settings(dir: &Path, settings: &Settings) -> Result<(), String> {
    write_atomic(dir, SETTINGS_FILE, settings.to_text().as_bytes())
}

/// Writes `bytes` to `dir/name` through a temporary file in the same
/// folder: written, flushed to disk, then renamed over the old file (an
/// atomic replace on the same volume). If anything fails the old file is
/// left as it was.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Couldn't save {}: {e}", dir.join(name).display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    let tmp = dir.join(format!("{name}.tmp"));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    written.and_then(|()| std::fs::rename(&tmp, dir.join(name))).map_err(|e| {
        if tmp.is_file() {
            let _ = std::fs::remove_file(&tmp);
        }
        fail(e)
    })
}

/// Magic and format version at the start of the (decrypted) My info data.
const MAGIC: &[u8; 4] = b"IVMI";
const VERSION: u8 = 1;

/// The entries as bytes: magic, version, entry count (u32 LE), then per
/// entry the label and the value, each as a u16 LE byte length and UTF-8.
pub fn encode_my_info(entries: &[Entry]) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::new());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        for s in [&e.label, &e.value] {
            out.extend_from_slice(&(s.len() as u16).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
    }
    out
}

pub fn decode_my_info(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let bad = || "The My info file is damaged.".to_string();
    let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or_else(bad)?;
    let (&version, mut rest) = rest.split_first().ok_or_else(bad)?;
    if version != VERSION {
        return Err("The My info file was saved by a newer IVRed.".into());
    }
    let mut take = |n: usize| -> Result<&[u8], String> {
        let (head, tail) = rest.split_at_checked(n).ok_or_else(bad)?;
        rest = tail;
        Ok(head)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().map_err(|_| bad())?) as usize;
    if count > MAX_ENTRIES {
        return Err(bad());
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let mut field = |max: usize| -> Result<Zeroizing<String>, String> {
            let len = u16::from_le_bytes(take(2)?.try_into().map_err(|_| bad())?) as usize;
            if len > max * 4 {
                return Err(bad());
            }
            let s = std::str::from_utf8(take(len)?).map_err(|_| bad())?;
            Ok(Zeroizing::new(s.to_string()))
        };
        let label = field(MAX_LABEL_LEN)?;
        let value = field(MAX_VALUE_LEN)?;
        entries.push(Entry { label, value });
    }
    if !rest.is_empty() {
        return Err(bad());
    }
    Ok(entries)
}

/// The saved My info, as read from the file.
#[derive(Debug)]
pub enum MyInfoFile {
    /// No password: the entries (none when nothing was saved yet).
    Open(Vec<Entry>),
    /// Protected with a password: still encrypted.
    Locked(Sealed),
}

/// Reads the file: plain entries (no password) or the sealed data.
pub fn load_my_info(dir: &Path) -> Result<MyInfoFile, String> {
    let sealed = match std::fs::read(dir.join(MY_INFO_FILE)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(MyInfoFile::Open(Vec::new())),
        Err(e) => return Err(format!("Couldn't read My info: {e}")),
    };
    read_my_info(&crate::platform::unprotect(&sealed)?)
}

/// The data inside DPAPI: the entries (format 1) or password-sealed data.
fn read_my_info(plain: &[u8]) -> Result<MyInfoFile, String> {
    if plain.starts_with(password::MAGIC) {
        Sealed::parse(plain).map(MyInfoFile::Locked)
    } else {
        decode_my_info(plain).map(MyInfoFile::Open)
    }
}

/// Opens sealed My info with the password: the key (kept to save again)
/// and the entries.
pub fn unlock_my_info(sealed: &Sealed, password: &str) -> Result<(Key, Vec<Entry>), OpenError> {
    let (key, plain) = sealed.open(password)?;
    let entries = decode_my_info(&plain).map_err(|_| OpenError::Damaged)?;
    Ok((key, entries))
}

/// The bytes saved inside DPAPI: the entries, sealed with `key` when a
/// password is set (with a fresh nonce on every save).
fn my_info_bytes(entries: &[Entry], key: Option<&Key>) -> Result<Zeroizing<Vec<u8>>, String> {
    let plain = encode_my_info(entries);
    match key {
        Some(key) => password::seal(&plain, key).map(Zeroizing::new),
        None => Ok(plain),
    }
}

/// Saves the entries encrypted, also with `key` when a password is set.
/// Saving none without a password deletes the file; with one, an empty
/// list is saved, so the password stays set.
pub fn save_my_info(dir: &Path, entries: &[Entry], key: Option<&Key>) -> Result<(), String> {
    if entries.is_empty() && key.is_none() {
        return delete_my_info(dir);
    }
    let sealed = crate::platform::protect(&my_info_bytes(entries, key)?)?;
    write_atomic(dir, MY_INFO_FILE, &sealed)
}

pub fn delete_my_info(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(dir.join(MY_INFO_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Couldn't delete My info: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let mut s = Settings { padding: 7.0, hide_length: true, ..Settings::default() };
        s.pdf = flatten::Options { dpi: 300, images: PageImages::Lossless };
        s.disabled_rules.insert("phone".into());
        s.disabled_rules.insert("ip".into());
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse(&Settings::default().to_text()), Settings::default());
    }

    #[test]
    fn bad_settings_fall_back_to_defaults() {
        let s = Settings::parse("padding=999\npdf_dpi=123\npdf_pages=gif\nhide_length=yes\ngarbage\nrule_off=\nx=1");
        assert_eq!(s, Settings::default());
        assert_eq!(Settings::parse(""), Settings::default());
    }

    #[test]
    fn settings_never_hold_document_data() {
        let text = Settings::default().to_text();
        let keys: Vec<&str> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, _)| k).collect();
        assert_eq!(keys, ["padding", "hide_length", "pdf_dpi", "pdf_pages"]);
    }

    #[test]
    fn my_info_round_trip() {
        let entries = vec![Entry::new("Name", "Lia Ferri"), Entry::new("Città", "Forlì"), Entry::new("", "x")];
        assert!(encode_my_info(&entries).starts_with(b"IVMI\x01"));
        assert!(decode_my_info(&encode_my_info(&entries)).unwrap() == entries);
        assert!(decode_my_info(&encode_my_info(&[])).unwrap().is_empty());
    }

    /// A scratch folder under the system temp folder, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ivred-test-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn atomic_write_replaces_the_file() {
        let dir = Scratch::new("atomic");
        write_atomic(&dir.0, "f.bin", b"old").unwrap();
        write_atomic(&dir.0, "f.bin", b"new").unwrap();
        assert_eq!(std::fs::read(dir.0.join("f.bin")).unwrap(), b"new");
        assert!(!dir.0.join("f.bin.tmp").exists(), "no temporary file left");
    }

    /// A write that fails (here the temporary file can't be created) leaves
    /// the old file as it was.
    #[test]
    fn failed_write_keeps_the_old_file() {
        let dir = Scratch::new("failed");
        write_atomic(&dir.0, MY_INFO_FILE, b"old contents").unwrap();
        std::fs::create_dir(dir.0.join(format!("{MY_INFO_FILE}.tmp"))).unwrap();
        let err = write_atomic(&dir.0, MY_INFO_FILE, b"new contents").unwrap_err();
        assert!(err.starts_with("Couldn't save"), "{err}");
        assert_eq!(std::fs::read(dir.0.join(MY_INFO_FILE)).unwrap(), b"old contents");
    }

    /// Format 1 files (no password) keep loading; sealed ones are kept
    /// encrypted until the password is given.
    #[test]
    fn plain_and_sealed_my_info_are_told_apart() {
        let entries = vec![Entry::new("Name", "Lia Ferri"), Entry::new("Phone", "+39 347 555 0192")];
        let plain = my_info_bytes(&entries, None).unwrap();
        assert!(matches!(read_my_info(&plain), Ok(MyInfoFile::Open(e)) if e == entries));

        let cheap = password::Cost { memory: 8 * 1024, passes: 1, lanes: 1 };
        let key = Key::new("correct horse", cheap).unwrap();
        let sealed = my_info_bytes(&entries, Some(&key)).unwrap();
        assert!(!sealed.windows(9).any(|w| w == b"Lia Ferri"), "the values are encrypted");
        let Ok(MyInfoFile::Locked(locked)) = read_my_info(&sealed) else { panic!("not sealed") };
        assert_eq!(unlock_my_info(&locked, "wrong horse").unwrap_err(), OpenError::WrongPassword);
        let (_, got) = unlock_my_info(&locked, "correct horse").unwrap();
        assert!(got == entries);
        // An empty list stays sealed (the password stays set).
        let empty = my_info_bytes(&[], Some(&key)).unwrap();
        let Ok(MyInfoFile::Locked(locked)) = read_my_info(&empty) else { panic!("not sealed") };
        assert!(unlock_my_info(&locked, "correct horse").unwrap().1.is_empty());
    }

    #[test]
    fn damaged_my_info_is_refused() {
        let good = encode_my_info(&[Entry::new("Name", "Lia Ferri")]);
        for cut in 0..good.len() {
            assert!(decode_my_info(&good[..cut]).is_err(), "cut at {cut}");
        }
        let mut extra = good.to_vec();
        extra.push(0);
        assert!(decode_my_info(&extra).is_err());
        let mut newer = good.to_vec();
        newer[4] = 2;
        assert!(decode_my_info(&newer).unwrap_err().contains("newer"));
        let mut huge = good.to_vec();
        huge[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_my_info(&huge).is_err());
    }
}
