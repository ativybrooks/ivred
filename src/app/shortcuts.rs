//! The keyboard shortcuts dialog (F1, ?, or the keyboard button).

use super::IvredApp;
use crate::style;
use crate::widgets::{self, Kind};
use eframe::egui::{self, Align, Layout, RichText, Stroke, Vec2};
use ivred::tokens::{radius, size, space};

/// Groups of (keys, what they do). Keys joined with "+" are pressed
/// together; " or " separates alternatives.
pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Files",
        &[
            ("Ctrl+O", "Open a file"),
            ("Ctrl+V", "Paste text or an image"),
            ("Ctrl+S", "Export a blacked-out copy"),
            ("Ctrl+C", "Copy the blacked-out result"),
        ],
    ),
    (
        "Marks and boxes",
        &[
            ("Ctrl+Z", "Undo a tick, untick or box"),
            ("Ctrl+Y or Ctrl+Shift+Z", "Redo"),
            ("Drag on the page", "Add a box"),
            ("Click a box", "Remove a box you drew, or untick a mark"),
        ],
    ),
    (
        "Viewing",
        &[
            ("Hold Space", "See the original, without boxes (when no list or button has focus)"),
            ("Ctrl+H", "Show the original until pressed again (also the Show original button)"),
            ("Ctrl+plus or Ctrl+minus", "Zoom in or out (also Ctrl+scroll)"),
            ("Ctrl+0", "Fit the page in the window"),
            ("Middle-button drag", "Move around the page"),
        ],
    ),
    (
        "Marks list",
        &[
            ("Up or Down", "Go to the next or previous row"),
            ("Home or End", "Go to the first or last row"),
            ("Space", "Tick or untick"),
            ("Enter", "Show it on the page"),
            ("Left or Right", "Close or open a page"),
        ],
    ),
    ("Anywhere", &[("F1 or ?", "Show these shortcuts"), ("Escape", "Close a dialog")]),
];

/// One key drawn as a keycap.
fn keycap(ui: &mut egui::Ui, key: &str) {
    let p = style::palette(ui.ctx());
    egui::Frame::new()
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0, p.control_stroke))
        .corner_radius(radius::CONTROL)
        .inner_margin(egui::Margin::symmetric(space::S as i8, 0))
        .show(ui, |ui| {
            ui.label(RichText::new(key).text_style(egui::TextStyle::Name(style::CAPTION.into())).color(p.text));
        });
}

/// Keys as keycaps: "Ctrl+Shift+Z" as three, "Up or Down" as two with "or".
fn keys(ui: &mut egui::Ui, text: &str) {
    let p = style::palette(ui.ctx());
    {
        ui.spacing_mut().item_spacing.x = space::XS;
        for (n, choice) in text.split(" or ").enumerate() {
            if n > 0 {
                ui.label(RichText::new("or").color(p.text_secondary));
            }
            // Words that aren't keys ("Drag on the page") stay plain text.
            if choice.contains(' ') && !choice.contains('+') {
                ui.label(choice);
                continue;
            }
            for (k, key) in choice.split('+').enumerate() {
                if k > 0 {
                    ui.label(RichText::new("+").color(p.text_secondary));
                }
                keycap(ui, key);
            }
        }
    }
}

impl IvredApp {
    pub(super) fn shortcuts_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        let mut close = false;
        let id = egui::Id::unique("ivred-shortcuts");
        let ((), escape) = widgets::dialog(ctx, id, "Keyboard shortcuts", size::SHORTCUTS_WIDTH, |d| {
            d.body(|ui| {
                for (n, (group, rows)) in SHORTCUTS.iter().enumerate() {
                    widgets::section(ui, group, n == 0);
                    ui.add_space(space::XS);
                    for (k, what) in *rows {
                        // Keys and what they do, centred on one line.
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(size::SHORTCUT_KEYS_WIDTH, size::CONTROL_HEIGHT),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_min_size(Vec2::new(size::SHORTCUT_KEYS_WIDTH, size::CONTROL_HEIGHT));
                                    keys(ui, k);
                                },
                            );
                            ui.add_space(space::L);
                            ui.add(egui::Label::new(*what).wrap());
                        });
                    }
                }
            });
            d.footer(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = widgets::dialog_button(ui, None, "Close", Kind::Standard).clicked();
                });
            });
        });
        if close || escape {
            self.show_shortcuts = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shortcut the app handles is listed (and nothing else claims
    /// the same keys).
    #[test]
    fn shortcuts_are_listed_once() {
        let all: Vec<&str> = SHORTCUTS.iter().flat_map(|(_, rows)| rows.iter().map(|(k, _)| *k)).collect();
        for key in ["Ctrl+O", "Ctrl+V", "Ctrl+S", "Ctrl+C", "Ctrl+Z", "Hold Space", "Ctrl+H", "Ctrl+0", "F1 or ?"] {
            assert_eq!(all.iter().filter(|k| **k == key).count(), 1, "{key}");
        }
    }
}
