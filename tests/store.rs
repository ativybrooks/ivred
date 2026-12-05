//! Saved files: settings and the DPAPI-encrypted My info (fake values),
//! written to a fresh folder under the build directory.

#![cfg(windows)]

use ivred::myinfo::Entry;
use ivred::password::{Cost, Key};
use ivred::store::{self, MyInfoFile};
use std::path::PathBuf;

/// The entries of a file saved without a password.
fn open(file: Result<MyInfoFile, String>) -> Vec<Entry> {
    match file.unwrap() {
        MyInfoFile::Open(entries) => entries,
        MyInfoFile::Locked(_) => panic!("unexpectedly locked"),
    }
}

/// The lowest Argon2 cost IVRed reads, so the test runs fast.
const CHEAP: Cost = Cost { memory: 8 * 1024, passes: 1, lanes: 1 };

fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn my_info_is_saved_encrypted_and_read_back() {
    let dir = fresh_dir("store_my_info");
    assert!(open(store::load_my_info(&dir)).is_empty(), "nothing saved yet");

    let entries = vec![Entry::new("Name", "Lia Ferri"), Entry::new("Phone", "+39 347 5550192")];
    store::save_my_info(&dir, &entries, None).unwrap();
    let file = std::fs::read(dir.join(store::MY_INFO_FILE)).unwrap();
    for needle in [&b"Lia Ferri"[..], b"5550192", b"Phone", b"IVMI"] {
        assert!(!file.windows(needle.len()).any(|w| w == needle), "plaintext in the file");
    }
    assert!(open(store::load_my_info(&dir)) == entries);
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [store::MY_INFO_FILE], "no temporary file left behind");

    // A damaged file is reported, not treated as empty.
    let mut bad = file.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0xff;
    std::fs::write(dir.join(store::MY_INFO_FILE), &bad).unwrap();
    assert!(store::load_my_info(&dir).unwrap_err().contains("couldn't be decrypted"));

    // Saving nothing, or deleting, removes the file.
    store::save_my_info(&dir, &entries, None).unwrap();
    store::save_my_info(&dir, &[], None).unwrap();
    assert!(!dir.join(store::MY_INFO_FILE).exists());
    store::save_my_info(&dir, &entries, None).unwrap();
    store::delete_my_info(&dir).unwrap();
    assert!(!dir.join(store::MY_INFO_FILE).exists());
    store::delete_my_info(&dir).unwrap();
}

#[test]
fn my_info_with_a_password_needs_it() {
    let dir = fresh_dir("store_my_info_password");
    let entries = vec![Entry::new("Name", "Lia Ferri")];
    let key = Key::new("correct horse", CHEAP).unwrap();
    store::save_my_info(&dir, &entries, Some(&key)).unwrap();
    let first = std::fs::read(dir.join(store::MY_INFO_FILE)).unwrap();
    let Ok(MyInfoFile::Locked(sealed)) = store::load_my_info(&dir) else { panic!("not locked") };
    assert!(store::unlock_my_info(&sealed, "wrong horse").is_err());
    let (key, got) = store::unlock_my_info(&sealed, "correct horse").unwrap();
    assert!(got == entries);

    // Saved again with the same key: a fresh nonce, so different bytes.
    store::save_my_info(&dir, &entries, Some(&key)).unwrap();
    assert_ne!(std::fs::read(dir.join(store::MY_INFO_FILE)).unwrap(), first);

    // No entries left: still saved, so the password stays set.
    store::save_my_info(&dir, &[], Some(&key)).unwrap();
    assert!(matches!(store::load_my_info(&dir), Ok(MyInfoFile::Locked(_))));

    // Turned off: plain entries again.
    store::save_my_info(&dir, &entries, None).unwrap();
    assert!(open(store::load_my_info(&dir)) == entries);
}

#[test]
fn settings_are_saved_as_plain_options() {
    let dir = fresh_dir("store_settings");
    assert_eq!(store::load_settings(&dir), store::Settings::default());
    let mut s = store::Settings { padding: 5.0, hide_length: true, ..Default::default() };
    s.disabled_rules.insert("url".into());
    store::save_settings(&dir, &s).unwrap();
    assert_eq!(store::load_settings(&dir), s);
    let text = std::fs::read_to_string(dir.join(store::SETTINGS_FILE)).unwrap();
    assert!(text.contains("hide_length=true") && text.contains("rule_off=url"));
}
