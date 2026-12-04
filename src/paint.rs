//! Drawing the four box states, on the document and as legend swatches.
//! Each state has its own line style, so colour is never the only cue:
//! black fill, solid outline, dashed outline, dotted outline.

use eframe::egui::{Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use ivred::tokens::{Palette, REDACT, size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxState {
    /// Ticked: blacked out on export.
    Redact,
    /// Unticked: left visible.
    Visible,
    /// Low confidence: check this.
    Check,
    /// Looks like text but OCR could not read it.
    Unread,
}

/// A box on the document. Outlines sit just outside `rect`, with a 1 px
/// halo around them so they show on any page colour.
pub fn state_box(painter: &Painter, rect: Rect, state: BoxState, p: &Palette) {
    let w = size::STATE_STROKE;
    let color = match state {
        BoxState::Redact => {
            painter.rect_filled(rect, 0.0, REDACT);
            return;
        }
        BoxState::Visible => p.state_visible,
        BoxState::Check => p.state_check,
        BoxState::Unread => p.state_unread,
    };
    painter.rect_stroke(rect.expand(w), 0.0, Stroke::new(1.0, p.state_halo), StrokeKind::Outside);
    outline(painter, rect.expand(w / 2.0), state, Stroke::new(w, color));
}

/// A rectangle outline centred on `rect`'s edge, in the state's line style.
fn outline(painter: &Painter, rect: Rect, state: BoxState, stroke: Stroke) {
    let pattern = match state {
        BoxState::Check => size::DASH,
        BoxState::Unread => size::DOT,
        _ => {
            painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Middle);
            return;
        }
    };
    let corners: [Pos2; 5] =
        [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    painter.extend(Shape::dashed_line(&corners, stroke, pattern.0, pattern.1));
}
