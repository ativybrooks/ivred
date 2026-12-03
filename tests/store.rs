//! Saved files: settings and the DPAPI-encrypted My info (fake values),
//! written to a fresh folder under the build directory.

#![cfg(windows)]

use ivred::myinfo::Entry;
use ivred::store;
use std::path::PathBuf;

fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn my_info_is_saved_encrypted_and_read_back() {
    let dir = fresh_dir("store_my_info");
    assert!(store::load_my_info(&dir).unwrap().is_empty(), "nothing saved yet");

    let entries = vec![Entry::new("Name", "Lia Ferri"), Entry::new("Phone", "+39 347 5550192")];
    store::save_my_info(&dir, &entries).unwrap();
    let file = std::fs::read(dir.join(store::MY_INFO_FILE)).unwrap();
    for needle in [&b"Lia Ferri"[..], b"5550192", b"Phone", b"IVMI"] {
        assert!(!file.windows(needle.len()).any(|w| w == needle), "plaintext in the file");
    }
    assert!(store::load_my_info(&dir).unwrap() == entries);
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [store::MY_INFO_FILE], "no temporary file left behind");

    // A damaged file is reported, not treated as empty.
    let mut bad = file.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0xff;
    std::fs::write(dir.join(store::MY_INFO_FILE), &bad).unwrap();
    assert!(store::load_my_info(&dir).unwrap_err().contains("couldn't be decrypted"));

    // Saving nothing, or deleting, removes the file.
    store::save_my_info(&dir, &entries).unwrap();
    store::save_my_info(&dir, &[]).unwrap();
    assert!(!dir.join(store::MY_INFO_FILE).exists());
    store::save_my_info(&dir, &entries).unwrap();
    store::delete_my_info(&dir).unwrap();
    assert!(!dir.join(store::MY_INFO_FILE).exists());
    store::delete_my_info(&dir).unwrap();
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
