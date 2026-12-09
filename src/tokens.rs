//! Design tokens: every colour, type size, spacing step and corner radius the
//! window uses. Nothing else in the app hard-codes a visual value.
//!
//! The look follows Windows 11 (Fluent): Segoe UI Variable, a 4 px spacing
//! grid, 4 px corners on controls and 8 px on dialogs. The accent is a fixed
//! IVRed blue rather than the Windows accent colour, which could clash with
//! the box colours. High-contrast mode uses only the system colours
//! ([`Palette::high_contrast`]).
//!
//! Every pair of colours that is drawn on top of each other is listed in
//! [`Palette::contrast_pairs`] and checked by `tests/contrast.rs` against
//! WCAG 2.2 AA (4.5:1 for text, 3:1 for controls and state indicators).

use eframe::egui::Color32;

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Light, dark or high contrast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    HighContrast,
}

/// The Windows system colours a high-contrast theme defines
/// (`GetSysColor`), the only colours used in high-contrast mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColors {
    pub window: Color32,
    pub window_text: Color32,
    pub highlight: Color32,
    pub highlight_text: Color32,
    pub hotlight: Color32,
    pub gray_text: Color32,
    pub button_face: Color32,
    pub button_text: Color32,
}

/// The four high-contrast themes Windows 11 ships, as their `.theme` files
/// in `C:\Windows\Resources\Ease of Access Themes` define them. Used by the
/// contrast test and by the screenshot harness.
pub const WINDOWS_HIGH_CONTRAST: [(&str, SystemColors); 4] = [
    (
        "Aquatic",
        SystemColors {
            window: hex(0x202020),
            window_text: hex(0xFFFFFF),
            highlight: hex(0x8EE3F0),
            highlight_text: hex(0x263B50),
            hotlight: hex(0x75E9FC),
            gray_text: hex(0xA6A6A6),
            button_face: hex(0x202020),
            button_text: hex(0xFFFFFF),
        },
    ),
    (
        "Desert",
        SystemColors {
            window: hex(0xFFFAEF),
            window_text: hex(0x3D3D3D),
            highlight: hex(0x903909),
            highlight_text: hex(0xFFF5E3),
            hotlight: hex(0x1C5E75),
            gray_text: hex(0x676767),
            button_face: hex(0xFFFAEF),
            button_text: hex(0x202020),
        },
    ),
    (
        "Dusk",
        SystemColors {
            window: hex(0x2D3236),
            window_text: hex(0xFFFFFF),
            highlight: hex(0xA1BFDE),
            highlight_text: hex(0x212D3B),
            hotlight: hex(0x70EBDE),
            gray_text: hex(0xA6A6A6),
            button_face: hex(0x2D3236),
            button_text: hex(0xB6F6F0),
        },
    ),
    (
        "Night sky",
        SystemColors {
            window: hex(0x000000),
            window_text: hex(0xFFFFFF),
            highlight: hex(0xD6B4FD),
            highlight_text: hex(0x2B2B2B),
            hotlight: hex(0x8080FF),
            gray_text: hex(0xA6A6A6),
            button_face: hex(0x000000),
            button_text: hex(0xFFEE32),
        },
    ),
];

/// Every colour of one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub mode: Mode,
    /// Window background (title bar, toolbar, status bar).
    pub bg: Color32,
    /// Cards: the band, the Marks panel, dialogs, buttons.
    pub surface: Color32,
    /// Slightly set-off areas: dialog footers, the empty drop zone.
    pub surface_alt: Color32,
    /// Hover fill of neutral controls and list rows.
    pub surface_hover: Color32,
    /// Card borders and separators (decorative, no contrast requirement).
    pub stroke: Color32,
    /// Borders that identify a control (checkbox, Show button): >= 3:1.
    pub control_stroke: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    /// Disabled controls (exempt from contrast requirements).
    pub text_disabled: Color32,
    /// Behind the document.
    pub desk: Color32,
    /// Checkboxes, selection, the one primary button.
    pub accent: Color32,
    pub accent_text: Color32,
    pub accent_hover: Color32,
    /// Neutral buttons.
    pub button: Color32,
    pub button_text: Color32,
    /// Keyboard focus: two rings, outer (the accent) then inner.
    pub focus_outer: Color32,
    pub focus_inner: Color32,
    /// Fill of the selected list row (with an accent bar beside it).
    pub selection: Color32,
    /// Behind dialogs.
    pub smoke: Color32,
    /// Warnings ("to check", "not read").
    pub caution: Color32,
    pub caution_bg: Color32,
    /// Errors.
    pub critical: Color32,
    pub critical_bg: Color32,
    /// Text on a `critical` fill (the confirm button of a destructive action).
    pub critical_text: Color32,
    pub success: Color32,
    /// Background of a success message (the info bar after an export).
    pub success_bg: Color32,
    /// Box states as drawn on the document. Every outline gets a 1 px
    /// `state_halo` edge outside it, so it shows on any page colour.
    pub state_visible: Color32,
    pub state_check: Color32,
    pub state_unread: Color32,
    pub state_halo: Color32,
    /// The same states as swatches in the window (>= 3:1 on `surface`).
    pub swatch_visible: Color32,
    pub swatch_check: Color32,
    pub swatch_unread: Color32,
    /// Edge around the black swatch so it shows on dark surfaces.
    pub swatch_redact_edge: Color32,
    /// Category dots: secrets, money, identity, contact.
    pub groups: [Color32; 4],
    /// Text documents are shown on paper (both themes), with the same
    /// state colours as backgrounds.
    pub paper: Color32,
    pub paper_text: Color32,
    pub paper_visible: Color32,
    pub paper_check: Color32,
    /// Text on the two highlights.
    pub paper_highlight_text: Color32,
    /// Redacted characters (█, drawn on their own background).
    pub paper_redact: Color32,
    /// Outline of a box being drawn by hand.
    pub drawing: Color32,
}

/// Blacked-out boxes are always pure black, in every theme.
pub const REDACT: Color32 = Color32::BLACK;

impl Palette {
    pub const LIGHT: Palette = Palette {
        mode: Mode::Light,
        bg: hex(0xF3F3F3),
        surface: hex(0xFFFFFF),
        surface_alt: hex(0xF9F9F9),
        surface_hover: hex(0xF0F0F0),
        stroke: hex(0xE5E5E5),
        control_stroke: hex(0x8A8A8A),
        text: hex(0x1A1A1A),
        text_secondary: hex(0x5D5D5D),
        text_disabled: hex(0xA0A0A0),
        desk: hex(0xE4E6E9),
        accent: hex(0x0F5CB5),
        accent_text: hex(0xFFFFFF),
        accent_hover: hex(0x1F6AC2),
        button: hex(0xFFFFFF),
        button_text: hex(0x1A1A1A),
        focus_outer: hex(0x0F5CB5),
        focus_inner: hex(0xFFFFFF),
        selection: hex(0xEBEBEB),
        smoke: Color32::from_black_alpha(102),
        caution: hex(0x9D5D00),
        caution_bg: hex(0xFFF4CE),
        critical: hex(0xC42B1C),
        critical_bg: hex(0xFDE7E9),
        critical_text: hex(0xFFFFFF),
        success: hex(0x0F7B0F),
        success_bg: hex(0xDFF6DD),
        state_visible: hex(0xE8B800),
        state_check: hex(0xF07800),
        state_unread: hex(0xD230C0),
        state_halo: hex(0x000000),
        swatch_visible: hex(0x8F6F00),
        swatch_check: hex(0xB85500),
        swatch_unread: hex(0xB0209F),
        swatch_redact_edge: hex(0x8A8A8A),
        groups: [hex(0x4F4FC9), hex(0x0B7476), hex(0x2F7A37), hex(0x56687A)],
        paper: hex(0xF8F8F8),
        paper_text: hex(0x191919),
        paper_visible: hex(0xFFD666),
        paper_check: hex(0xFFA05A),
        paper_highlight_text: hex(0x191919),
        paper_redact: REDACT,
        drawing: hex(0xC42B1C),
    };

    pub const DARK: Palette = Palette {
        mode: Mode::Dark,
        bg: hex(0x202020),
        surface: hex(0x2B2B2B),
        surface_alt: hex(0x272727),
        surface_hover: hex(0x323232),
        stroke: hex(0x3D3D3D),
        control_stroke: hex(0x9A9A9A),
        text: hex(0xFFFFFF),
        text_secondary: hex(0xC5C5C5),
        text_disabled: hex(0x787878),
        desk: hex(0x161616),
        accent: hex(0x7DB5F5),
        accent_text: hex(0x000000),
        accent_hover: hex(0x92C2F7),
        button: hex(0x2D2D2D),
        button_text: hex(0xFFFFFF),
        focus_outer: hex(0x7DB5F5),
        focus_inner: hex(0x000000),
        selection: hex(0x383838),
        smoke: Color32::from_black_alpha(140),
        caution: hex(0xFCE100),
        caution_bg: hex(0x433519),
        critical: hex(0xFF99A4),
        critical_bg: hex(0x442726),
        critical_text: hex(0x000000),
        success: hex(0x6CCB5F),
        success_bg: hex(0x393D1B),
        state_visible: hex(0xE8B800),
        state_check: hex(0xF07800),
        state_unread: hex(0xD230C0),
        state_halo: hex(0x000000),
        swatch_visible: hex(0xF2CC40),
        swatch_check: hex(0xFF9A4A),
        swatch_unread: hex(0xF07AE4),
        swatch_redact_edge: hex(0x9A9A9A),
        groups: [hex(0xA3A5F7), hex(0x5CC8C4), hex(0x7FCB86), hex(0xA7B6C6)],
        paper: hex(0xF8F8F8),
        paper_text: hex(0x191919),
        paper_visible: hex(0xFFD666),
        paper_check: hex(0xFFA05A),
        paper_highlight_text: hex(0x191919),
        paper_redact: REDACT,
        drawing: hex(0xFF99A4),
    };

    /// High contrast: system colours only. Box states differ by line style
    /// alone (all in the highlight colour), as high-contrast themes allow.
    pub fn high_contrast(s: SystemColors) -> Palette {
        Palette {
            mode: Mode::HighContrast,
            bg: s.window,
            surface: s.window,
            surface_alt: s.window,
            surface_hover: s.window,
            stroke: s.window_text,
            control_stroke: s.window_text,
            text: s.window_text,
            text_secondary: s.window_text,
            text_disabled: s.gray_text,
            desk: s.window,
            accent: s.highlight,
            accent_text: s.highlight_text,
            accent_hover: s.highlight,
            button: s.button_face,
            button_text: s.button_text,
            focus_outer: s.window_text,
            focus_inner: s.window,
            selection: s.window,
            smoke: Color32::TRANSPARENT,
            caution: s.hotlight,
            caution_bg: s.window,
            critical: s.hotlight,
            critical_bg: s.window,
            critical_text: s.window,
            success: s.window_text,
            success_bg: s.window,
            state_visible: s.highlight,
            state_check: s.highlight,
            state_unread: s.highlight,
            state_halo: s.highlight_text,
            swatch_visible: s.highlight,
            swatch_check: s.highlight,
            swatch_unread: s.highlight,
            swatch_redact_edge: s.window_text,
            groups: [s.window_text; 4],
            paper: s.window,
            paper_text: s.window_text,
            paper_visible: s.highlight,
            paper_check: s.highlight,
            paper_highlight_text: s.highlight_text,
            // Black blocks would vanish on a dark window colour.
            paper_redact: s.window_text,
            drawing: s.hotlight,
        }
    }

    /// Text on its background, which must reach 4.5:1.
    pub fn text_pairs(&self) -> Vec<(&'static str, Color32, Color32)> {
        let mut v = vec![
            ("text on bg", self.text, self.bg),
            ("text on surface", self.text, self.surface),
            ("text on selection", self.text, self.selection),
            ("text on hover", self.text, self.surface_hover),
            ("secondary text on bg", self.text_secondary, self.bg),
            ("secondary text on surface", self.text_secondary, self.surface),
            ("secondary text on alt surface", self.text_secondary, self.surface_alt),
            ("text on alt surface", self.text, self.surface_alt),
            ("caution on alt surface", self.caution, self.surface_alt),
            ("critical on alt surface", self.critical, self.surface_alt),
            ("success on alt surface", self.success, self.surface_alt),
            ("accent text on accent", self.accent_text, self.accent),
            ("button text on button", self.button_text, self.button),
            ("caution on its background", self.caution, self.caution_bg),
            ("critical on its background", self.critical, self.critical_bg),
            ("success on its background", self.success, self.success_bg),
            ("text on caution background", self.text, self.caution_bg),
            ("text on critical background", self.text, self.critical_bg),
            ("text on success background", self.text, self.success_bg),
            ("critical text on critical", self.critical_text, self.critical),
            ("critical on surface", self.critical, self.surface),
            ("caution on surface", self.caution, self.surface),
            ("success on bg", self.success, self.bg),
            ("paper text on paper", self.paper_text, self.paper),
        ];
        v.push(("text on visible highlight", self.paper_highlight_text, self.paper_visible));
        v.push(("text on check highlight", self.paper_highlight_text, self.paper_check));
        v
    }

    /// Controls and state indicators against what they sit on: >= 3:1.
    pub fn ui_pairs(&self) -> Vec<(&'static str, Color32, Color32)> {
        let mut v = vec![
            ("redacted text on paper", self.paper_redact, self.paper),
            ("control border on surface", self.control_stroke, self.surface),
            ("control border on bg", self.control_stroke, self.bg),
            ("control border on alt surface", self.control_stroke, self.surface_alt),
            ("accent on alt surface", self.accent, self.surface_alt),
            ("accent on surface", self.accent, self.surface),
            ("accent on selection", self.accent, self.selection),
            ("focus ring on bg", self.focus_outer, self.bg),
            ("focus ring on surface", self.focus_outer, self.surface),
            ("focus rings against each other", self.focus_inner, self.focus_outer),
            ("visible swatch on surface", self.swatch_visible, self.surface),
            ("check swatch on surface", self.swatch_check, self.surface),
            ("unread swatch on surface", self.swatch_unread, self.surface),
            ("check swatch on caution background", self.swatch_check, self.caution_bg),
            ("unread swatch on caution background", self.swatch_unread, self.caution_bg),
            ("black swatch edge on surface", self.swatch_redact_edge, self.surface),
            ("visible box against its halo", self.state_visible, self.state_halo),
            ("check box against its halo", self.state_check, self.state_halo),
            ("unread box against its halo", self.state_unread, self.state_halo),
        ];
        if self.mode != Mode::HighContrast {
            v.push(("box halo on a white page", self.state_halo, Color32::WHITE));
            v.push(("visible box on a black page", self.state_visible, Color32::BLACK));
            v.extend(self.groups.iter().map(|&g| ("category dot on surface", g, self.surface)));
        }
        v
    }
}

/// WCAG 2.x contrast ratio between two colours (1 to 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Type ramp (Windows 11): (size, line height) in points, before the
/// Windows text-size setting is applied.
pub mod text {
    pub const CAPTION: (f32, f32) = (12.0, 16.0);
    pub const BODY: (f32, f32) = (14.0, 20.0);
    pub const SUBTITLE: (f32, f32) = (20.0, 28.0);
    pub const TITLE: (f32, f32) = (28.0, 36.0);
    /// Masked values (monospace) sit in body rows, one point smaller so
    /// Consolas matches Segoe's x-height.
    pub const MONO: (f32, f32) = (13.0, 20.0);
    /// Icons (Segoe Fluent Icons) in buttons.
    pub const ICON: f32 = 16.0;
    /// The large icon of the empty drop zone.
    pub const ICON_LARGE: f32 = 48.0;
    /// Weight of "semibold" on Segoe UI Variable's weight axis.
    pub const SEMIBOLD: f32 = 600.0;
}

/// Spacing on a 4 px grid.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Corner radii.
pub mod radius {
    /// Buttons, checkboxes, inputs, list rows, progress bars.
    pub const CONTROL: u8 = 4;
    /// Dialogs, flyouts, cards, the shortcuts overlay.
    pub const OVERLAY: u8 = 8;
}

/// Fixed sizes.
pub mod size {
    /// Height of buttons and list rows.
    pub const CONTROL_HEIGHT: f32 = 32.0;
    /// Height of a progress bar (its 3 px bar; the rail is 1 px).
    pub const PROGRESS_HEIGHT: f32 = 3.0;
    /// Progress shown in the band while reading or exporting.
    pub const PROGRESS_WIDTH: f32 = 220.0;
    /// The empty state's drop zone: icon size, dash pattern, content block.
    pub const DROP_ICON: f32 = 40.0;
    pub const DROP_DASH: (f32, f32) = (6.0, 4.0);
    pub const EMPTY_STATE_WIDTH: f32 = 560.0;
    pub const EMPTY_STATE_HEIGHT: f32 = 330.0;
    pub const TOOLBAR_HEIGHT: f32 = 48.0;
    pub const BAND_HEIGHT: f32 = 64.0;
    pub const STATUS_HEIGHT: f32 = 32.0;
    pub const CHECKBOX: f32 = 20.0;
    pub const MARKS_PANEL_WIDTH: f32 = 352.0;
    pub const MARKS_PANEL_MIN_WIDTH: f32 = 240.0;
    /// The most of the window's width the Marks panel takes.
    pub const MARKS_PANEL_SHARE: f32 = 0.4;
    /// Box-state swatch in the band and dialogs, and its small version in rows.
    pub const SWATCH: (f32, f32) = (24.0, 14.0);
    pub const SWATCH_SMALL: (f32, f32) = (16.0, 10.0);
    pub const CATEGORY_DOT: f32 = 8.0;
    /// Outline width of box states on the document and on swatches.
    pub const STATE_STROKE: f32 = 2.0;
    /// Dash and gap lengths: dashed ("check this") and dotted ("not read").
    pub const DASH: (f32, f32) = (6.0, 4.0);
    pub const DOT: (f32, f32) = (2.0, 2.0);
    /// Focus ring widths (outer, inner).
    pub const FOCUS: (f32, f32) = (2.0, 1.0);
    /// Selected-row accent bar.
    pub const SELECTION_BAR: (f32, f32) = (3.0, 16.0);
    pub const DIALOG_WIDTH: f32 = 540.0;
    /// Settings: wide enough for a setting's text beside its control.
    pub const SETTINGS_WIDTH: f32 = 640.0;
    /// A number field in a setting row.
    pub const NUMBER_WIDTH: f32 = 88.0;
    /// A toggle switch's track.
    pub const SWITCH_WIDTH: f32 = 40.0;
    pub const SWITCH_HEIGHT: f32 = 20.0;
    /// Narrower than these, the band drops its note on Export, then the
    /// words after its counts that aren't warnings (they move to the
    /// tooltips).
    pub const BAND_NOTE_WIDTH: f32 = 1060.0;
    pub const BAND_WORDS_WIDTH: f32 = 860.0;
    /// Narrower than this, toolbar buttons show only their icons.
    pub const TOOLBAR_LABELS_WIDTH: f32 = 980.0;
    /// The keyboard shortcuts dialog, and its keys column.
    pub const SHORTCUTS_WIDTH: f32 = 640.0;
    pub const SHORTCUT_KEYS_WIDTH: f32 = 250.0;
    /// Space a dialog keeps from the window edges.
    pub const DIALOG_MARGIN: f32 = 32.0;
    /// Dialog footer: the button row with its padding.
    pub const DIALOG_FOOTER_HEIGHT: f32 = 80.0;
    /// Least width of a dialog button.
    pub const DIALOG_BUTTON_WIDTH: f32 = 120.0;
    /// Expander chevrons (Segoe Fluent Icons).
    pub const CHEVRON: f32 = 12.0;
    /// Height of a Marks list row, and of the small buttons in it.
    pub const ROW_HEIGHT: f32 = 32.0;
    pub const ROW_BUTTON_HEIGHT: f32 = 24.0;
    /// Outline around a value the export check could still read.
    pub const ALERT_STROKE: f32 = 3.0;
    /// Outline of a box being drawn by hand.
    pub const DRAWING_STROKE: f32 = 1.5;
    /// Tallest list inside a dialog before it scrolls.
    pub const DIALOG_LIST_HEIGHT: f32 = 260.0;
    /// My info editor: window, list height, label and value fields.
    pub const MY_INFO_WIDTH: f32 = 600.0;
    pub const MY_INFO_LIST_HEIGHT: f32 = 360.0;
    pub const MY_INFO_LABEL_WIDTH: f32 = 130.0;
    pub const MY_INFO_VALUE_WIDTH: f32 = 290.0;
    /// Live mode window picker.
    pub const LIVE_WIDTH: f32 = 560.0;
    /// Text documents: monospace size at 100% zoom.
    pub const TEXT_DOC_FONT: f32 = 14.0;
}

/// Segoe Fluent Icons glyphs (the same code points in Segoe MDL2 Assets).
pub mod icon {
    pub const OPEN: char = '\u{E8E5}';
    pub const PASTE: char = '\u{E77F}';
    pub const COPY: char = '\u{E8C8}';
    pub const EXPORT: char = '\u{EDE1}';
    pub const ZOOM_OUT: char = '\u{E71F}';
    pub const ZOOM_IN: char = '\u{E8A3}';
    pub const FIT: char = '\u{E9A6}';
    pub const MY_INFO: char = '\u{E77B}';
    pub const SETTINGS: char = '\u{E713}';
    pub const WARNING: char = '\u{E7BA}';
    pub const ERROR: char = '\u{E783}';
    pub const CHEVRON_RIGHT: char = '\u{E76C}';
    pub const CHEVRON_DOWN: char = '\u{E70D}';
    pub const PREVIOUS: char = '\u{E76B}';
    pub const NEXT: char = '\u{E76C}';
    pub const ADD: char = '\u{E710}';
    pub const DELETE: char = '\u{E74D}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const COMPLETED: char = '\u{E930}';
    pub const CLOSE: char = '\u{E711}';
    /// Show a password ("RedEye").
    pub const REVEAL: char = '\u{E7B3}';
    /// Hide it again.
    pub const HIDE: char = '\u{ED1A}';
    pub const UNDO: char = '\u{E7A7}';
    pub const REDO: char = '\u{E7A6}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const LIVE: char = '\u{E714}';
}
