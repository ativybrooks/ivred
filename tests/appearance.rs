//! The Windows appearance settings as the app reads them.

use ivred::platform::appearance;
use ivred::tokens::{Palette, contrast};

#[test]
fn appearance_is_read_and_in_range() {
    let a = appearance();
    assert!((1.0..=2.25).contains(&a.text_scale), "{a:?}");
    // If this machine runs a high-contrast theme, its own colours must
    // still give readable text with the palette built from them.
    if let Some(sys) = a.high_contrast {
        let p = Palette::high_contrast(sys);
        assert!(contrast(p.text, p.bg) >= 4.5, "{sys:?}");
    }
}
