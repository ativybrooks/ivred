//! Windows 11 (Fluent) controls that egui doesn't draw that way itself:
//! checkboxes and radio buttons in the accent colour, and expanders with
//! Segoe Fluent Icons chevrons.
//!
//! The checkbox and radio button keep egui's own widget for layout, input
//! and screen readers (AccessKit), with its drawing made invisible, and
//! paint the Fluent look over it.

use crate::style;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Pos2, Rect, Response, Role, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetText, collapsing_header::CollapsingState, epaint::CircleShape,
};
use ivred::tokens::{Palette, icon, radius, size};

/// A checkbox: accent fill and a check mark when ticked.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: impl Into<WidgetText>) -> Response {
    tri_checkbox(ui, checked, false, text)
}

/// A checkbox that can also show "some ticked" (`mixed`): accent fill and a dash.
pub fn tri_checkbox(ui: &mut Ui, checked: &mut bool, mixed: bool, text: impl Into<WidgetText>) -> Response {
    let p = style::palette(ui.ctx());
    let r = ui
        .scope(|ui| {
            hide_egui_drawing(ui, &p);
            ui.add(egui::Checkbox::new(checked, text).indeterminate(mixed))
        })
        .inner;
    let rect = icon_rect(&r);
    let on = *checked || mixed;
    let fill = match (on, r.hovered()) {
        (true, false) => p.accent,
        (true, true) => p.accent_hover,
        (false, false) => p.surface,
        (false, true) => p.surface_hover,
    };
    let stroke = if on { Stroke::NONE } else { Stroke::new(1.0, p.control_stroke) };
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(radius::CONTROL), fill, stroke, StrokeKind::Inside);
    let mark = Stroke::new(1.5, p.accent_text);
    let at = |x: f32, y: f32| rect.min + rect.size() * Vec2::new(x, y);
    if mixed {
        painter.line_segment([at(0.3, 0.5), at(0.7, 0.5)], mark);
    } else if *checked {
        painter.line(vec![at(0.27, 0.52), at(0.43, 0.68), at(0.74, 0.35)], mark);
    }
    r
}

/// A radio button for `value`: an accent ring with a dot when selected.
pub fn radio_value<T: PartialEq>(ui: &mut Ui, current: &mut T, value: T, text: impl Into<WidgetText>) -> Response {
    let p = style::palette(ui.ctx());
    let selected = *current == value;
    let mut r = ui
        .scope(|ui| {
            hide_egui_drawing(ui, &p);
            ui.radio(selected, text)
        })
        .inner;
    if r.clicked() && !selected {
        *current = value;
        r.mark_changed();
    }
    let rect = icon_rect(&r);
    let painter = ui.painter();
    let c = rect.center();
    let radius = rect.width() / 2.0;
    if selected {
        painter.add(CircleShape::filled(c, radius, if r.hovered() { p.accent_hover } else { p.accent }));
        let dot = if r.hovered() { 0.35 } else { 0.28 };
        painter.add(CircleShape::filled(c, radius * dot * 2.0, p.accent_text));
    } else {
        let fill = if r.hovered() { p.surface_hover } else { p.surface };
        painter.add(CircleShape { center: c, radius: radius - 0.5, fill, stroke: Stroke::new(1.0, p.control_stroke) });
    }
    r
}

/// The header row of an expandable section: a chevron (right when closed,
/// down when open), then `header`. Call [`Expander::body`] next.
pub fn expander<R>(
    ui: &mut Ui,
    id: Id,
    default_open: bool,
    name: &str,
    header: impl FnOnce(&mut Ui) -> R,
) -> Expander<R> {
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, default_open);
    let open = state.is_open();
    let row = ui.horizontal(|ui| {
        let prev = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.x = 0.0;
        let toggle = state.show_toggle_button(ui, paint_chevron);
        let verb = if open { "Collapse" } else { "Expand" };
        toggle.widget_info(|| WidgetInfo::selected(Role::Button, true, open, format!("{verb} {name}")));
        ui.spacing_mut().item_spacing = prev;
        header(ui)
    });
    Expander { state, row: row.response, inner: row.inner }
}

/// An expander whose header is shown; its body comes next.
#[must_use = "show the body"]
pub struct Expander<R> {
    state: CollapsingState,
    row: Response,
    inner: R,
}

impl<R> Expander<R> {
    /// Shows `body` indented below the header while open, and returns what
    /// the header returned.
    pub fn body(mut self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) -> R {
        self.state.show_body_indented(&self.row, ui, body);
        self.inner
    }
}

fn paint_chevron(ui: &mut Ui, openness: f32, r: &Response) {
    let p = style::palette(ui.ctx());
    let glyph = if openness > 0.5 { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
    let color = if r.hovered() { p.text } else { p.text_secondary };
    let font = style::icon_font(ui.ctx(), size::CHEVRON);
    ui.painter().text(r.rect.center(), Align2::CENTER_CENTER, glyph, font, color);
}

/// Makes egui's own checkbox or radio drawing invisible (the label keeps
/// the normal text colour), so the Fluent version can be painted over it.
fn hide_egui_drawing(ui: &mut Ui, p: &Palette) {
    let v = ui.visuals_mut();
    v.override_text_color = Some(p.text);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.bg_fill = Color32::TRANSPARENT;
        w.weak_bg_fill = Color32::TRANSPARENT;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke.color = Color32::TRANSPARENT;
        w.expansion = 0.0;
    }
}

/// Where egui puts the box of a checkbox or the circle of a radio button.
fn icon_rect(r: &Response) -> Rect {
    let side = size::CHECKBOX;
    Rect::from_center_size(Pos2::new(r.rect.left() + side / 2.0, r.rect.center().y), Vec2::splat(side))
}
