//! Drawing the four mark states, on the document and as legend swatches.
//! Each state has its own line style, so colour is never the only cue:
//! black fill, solid outline, dashed outline, dotted outline.

use eframe::egui::{Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use ivred::document::MarkState;
use ivred::tokens::{Palette, REDACT, size};

/// A box on the document. Outlines sit just outside `rect`, with a 1 px
/// halo around them so they show on any page colour.
pub fn state_box(painter: &Painter, rect: Rect, state: MarkState, p: &Palette) {
    let w = size::STATE_STROKE;
    let color = match state {
        MarkState::Redacted => {
            painter.rect_filled(rect, 0.0, REDACT);
            return;
        }
        MarkState::Visible => p.state_visible,
        MarkState::Check => p.state_check,
        MarkState::Unread => p.state_unread,
    };
    painter.rect_stroke(rect.expand(w), 0.0, Stroke::new(1.0, p.state_halo), StrokeKind::Outside);
    outline(painter, rect.expand(w / 2.0), state, Stroke::new(w, color));
}

/// The state as a legend swatch in the window: the same line style as on
/// the document, in colours that reach 3:1 on the window's surfaces. For
/// text documents, where marks are highlights rather than outlines, the
/// swatch is filled with the highlight colour too.
pub fn swatch(painter: &Painter, rect: Rect, state: MarkState, p: &Palette, text_doc: bool) {
    let w = size::STATE_STROKE;
    let (color, fill) = match state {
        MarkState::Redacted => {
            painter.rect(rect, 0.0, REDACT, Stroke::new(1.0, p.swatch_redact_edge), StrokeKind::Inside);
            return;
        }
        MarkState::Visible => (p.swatch_visible, p.paper_visible),
        MarkState::Check => (p.swatch_check, p.paper_check),
        MarkState::Unread => (p.swatch_unread, p.paper_visible),
    };
    if text_doc {
        painter.rect_filled(rect, 0.0, fill);
    }
    outline(painter, rect.shrink(w / 2.0), state, Stroke::new(w, color));
}

/// A rectangle outline centred on `rect`'s edge, in the state's line style.
fn outline(painter: &Painter, rect: Rect, state: MarkState, stroke: Stroke) {
    let pattern = match state {
        MarkState::Check => size::DASH,
        MarkState::Unread => size::DOT,
        _ => {
            painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Middle);
            return;
        }
    };
    let corners: [Pos2; 5] =
        [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    painter.extend(Shape::dashed_line(&corners, stroke, pattern.0, pattern.1));
}
