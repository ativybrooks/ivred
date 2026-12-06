//! What an OCR test does on a machine without a Windows OCR language.
//!
//! CI installs one and sets `IVRED_REQUIRE_OCR=1`, so a missing language
//! fails the test instead of skipping it. Elsewhere the test is skipped
//! with a warning on stderr, and in the GitHub job summary when running
//! in Actions, so a skip is never silent.

/// Call where `test` can't run for lack of an OCR language.
pub fn no_ocr_language(test: &str) {
    let note = format!("SKIPPED: no OCR language: {test}");
    if std::env::var_os("IVRED_REQUIRE_OCR").is_some_and(|v| v == "1") {
        panic!("{note} (IVRED_REQUIRE_OCR=1: an OCR language must be installed)");
    }
    eprintln!("warning: {note}");
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(summary) {
            let _ = writeln!(f, "> [!WARNING]\n> {note}\n");
        }
    }
}
