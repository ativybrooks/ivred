//! WCAG 2.2 AA contrast of the theme colours: 4.5:1 for text, 3:1 for
//! controls, focus rings and box-state indicators, in light, dark and the
//! four high-contrast themes Windows ships.

use ivred::tokens::{Palette, WINDOWS_HIGH_CONTRAST, contrast};

fn check(name: &str, p: &Palette) -> Vec<String> {
    let mut bad = Vec::new();
    for (what, fg, bg, min) in p
        .text_pairs()
        .into_iter()
        .map(|(w, a, b)| (w, a, b, 4.5))
        .chain(p.ui_pairs().into_iter().map(|(w, a, b)| (w, a, b, 3.0)))
    {
        let c = contrast(fg, bg);
        if c < min {
            bad.push(format!("{name}: {what}: {c:.2}:1 (needs {min}:1) {fg:?} on {bg:?}"));
        }
    }
    bad
}

#[test]
fn light_and_dark_meet_wcag_aa() {
    let mut bad = check("light", &Palette::LIGHT);
    bad.extend(check("dark", &Palette::DARK));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn windows_high_contrast_themes_meet_wcag_aa() {
    let bad: Vec<String> =
        WINDOWS_HIGH_CONTRAST.iter().flat_map(|(name, sys)| check(name, &Palette::high_contrast(*sys))).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn contrast_matches_known_values() {
    use eframe::egui::Color32;
    assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 0.001);
    // #767676 on white is the classic 4.54:1.
    assert!((contrast(Color32::from_gray(0x76), Color32::WHITE) - 4.54).abs() < 0.01);
}

/// The accent is fixed (not the Windows accent colour), and every surface
/// that shows it is listed in the checks above.
#[test]
fn accent_is_the_fixed_ivred_blue() {
    assert_eq!(Palette::LIGHT.accent, Color32::from_rgb(0x0F, 0x5C, 0xB5));
    assert_eq!(Palette::DARK.accent, Color32::from_rgb(0x7D, 0xB5, 0xF5));
    // Checkboxes, selection and the focus ring all use it.
    for p in [Palette::LIGHT, Palette::DARK] {
        assert_eq!(p.focus_outer, p.accent);
    }
    use eframe::egui::Color32;
}
