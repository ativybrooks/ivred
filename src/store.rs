//! The only files ivred writes besides exports, both in `%APPDATA%\ivred\`:
//!
//! - `settings.txt`: non-sensitive settings as plain `key=value` lines
//!   (rule switches, box padding, Hide length, PDF export quality). Never
//!   file names, paths or anything from a document.
//! - `myinfo.bin`: the "My info" entries, encrypted with Windows DPAPI for
//!   the current Windows user (see [`crate::platform::protect`]).
//!
//! Both are written to a temporary file next to the target and renamed over
//! it, so a crash never leaves half a file. Unknown or invalid settings are
//! ignored (their defaults apply); a My info file that can't be decrypted or
//! read is reported, never silently replaced.

use crate::flatten::{self, PageImages};
use crate::myinfo::{Entry, MAX_ENTRIES, MAX_LABEL_LEN, MAX_VALUE_LEN};
use std::collections::BTreeSet;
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
        let mut s = String::from("# ivred settings. Only these options are saved; delete this file to reset them.\n");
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

/// Writes `bytes` to `dir/name` through a temporary file and a rename.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Couldn't save {}: {e}", dir.join(name).display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes).map_err(fail)?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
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
        return Err("The My info file was saved by a newer ivred.".into());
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

/// The saved My info entries; none if nothing was saved yet.
pub fn load_my_info(dir: &Path) -> Result<Vec<Entry>, String> {
    let sealed = match std::fs::read(dir.join(MY_INFO_FILE)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("Couldn't read My info: {e}")),
    };
    let plain = crate::platform::unprotect(&sealed)?;
    decode_my_info(&plain)
}

/// Saves the entries encrypted; saving none deletes the file.
pub fn save_my_info(dir: &Path, entries: &[Entry]) -> Result<(), String> {
    if entries.is_empty() {
        return delete_my_info(dir);
    }
    let sealed = crate::platform::protect(&encode_my_info(entries))?;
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
