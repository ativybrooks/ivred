//! Guards against sources saved with a wrong encoding (UTF-8 read as
//! Windows-1252 and written back), which shows up as garbled UI text
//! such as "Ã—" for "×".

#[test]
fn no_double_encoded_utf8_in_sources() {
    let mut stack = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.starts_with('\u{feff}'), "{} starts with a byte-order mark", path.display());
                for bad in ["\u{c3}\u{2014}", "\u{c2}\u{b7}", "\u{e2}\u{20ac}"] {
                    assert!(!text.contains(bad), "{} contains double-encoded UTF-8", path.display());
                }
            }
        }
    }
}
