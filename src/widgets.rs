//! Windows 11 (Fluent) controls that egui doesn't draw that way itself:
//! checkboxes and radio buttons in the accent colour, expanders with
//! Segoe Fluent Icons chevrons, buttons with icons, and dialogs in the
//! style of WinUI's ContentDialog.
//!
//! The checkbox and radio button keep egui's own widget for layout, input
//! and screen readers (AccessKit), with its drawing made invisible, and
//! paint the Fluent look over it.

use crate::style;
use eframe::egui::{
    self, Align2, Atom, Atoms, Color32, CornerRadius, Frame, Id, IdSalt, Key, Margin, Modifiers, Pos2, Rect, Response,
    RichText, Role, ScrollArea, Stroke, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo, WidgetText,
    collapsing_header::CollapsingState, epaint::CircleShape,
};
use ivred::tokens::{Palette, icon, radius, size, space, text};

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

/// What a button looks like.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A neutral button.
    Standard,
    /// The primary action: accent fill.
    Accent,
    /// Confirms a destructive action: critical fill.
    Danger,
    /// Starts a destructive action (which asks first): critical text.
    DangerText,
}

/// A button with an optional icon before the label.
pub fn button(ui: &mut Ui, glyph: Option<char>, label: &str, kind: Kind) -> Response {
    make_button(ui, glyph, Some(label), label, kind, 0.0)
}

/// An icon-only button; `name` is its tooltip and accessible name.
pub fn icon_button(ui: &mut Ui, glyph: char, name: &str) -> Response {
    make_button(ui, Some(glyph), None, name, Kind::Standard, size::CONTROL_HEIGHT).on_hover_text(name)
}

/// A button in a dialog footer: at least the standard dialog button width.
pub fn dialog_button(ui: &mut Ui, glyph: Option<char>, label: &str, kind: Kind) -> Response {
    make_button(ui, glyph, Some(label), label, kind, size::DIALOG_BUTTON_WIDTH)
}

fn make_button(ui: &mut Ui, glyph: Option<char>, label: Option<&str>, name: &str, kind: Kind, width: f32) -> Response {
    let p = style::palette(ui.ctx());
    let kind = if ui.is_enabled() { kind } else { Kind::Standard };
    let hovered = ui.ctx().read_response(ui.next_auto_id()).is_some_and(|r| r.hovered());
    let (fill, color) = match kind {
        Kind::Standard => (None, p.button_text),
        Kind::Accent => (Some(if hovered { p.accent_hover } else { p.accent }), p.accent_text),
        Kind::Danger => (Some(p.critical), p.critical_text),
        Kind::DangerText => (None, p.critical),
    };
    let font = style::icon_font(ui.ctx(), text::ICON);
    let icon_id = IdSalt::new("ivred-button-icon");
    let mut atoms = Atoms::default();
    if glyph.is_some() {
        atoms.push_right(Atom::custom(icon_id, Vec2::splat(font.size)));
    }
    if let Some(label) = label {
        atoms.push_right(RichText::new(label).color(color));
    }
    let mut b = egui::Button::new(atoms).min_size(Vec2::new(width, size::CONTROL_HEIGHT));
    if let Some(fill) = fill {
        b = b.fill(fill).stroke(Stroke::NONE);
    }
    let out = b.atom_ui(ui);
    if let (Some(g), Some(rect)) = (glyph, out.rect(icon_id)) {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, g, font, color);
    }
    if label.is_none() {
        out.response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    }
    out.response
}

/// A heading inside a dialog or panel (body strong), with space above
/// unless it is the first thing.
pub fn section(ui: &mut Ui, title: &str, first: bool) {
    if !first {
        ui.add_space(space::L);
    }
    ui.label(RichText::new(title).text_style(TextStyle::Name(style::BODY_STRONG.into())));
}

/// A dialog in the style of WinUI's ContentDialog: the title at the top
/// left, the content (which scrolls when the window is too small), and a
/// footer with the buttons, the primary one in the accent colour. `add`
/// calls [`DialogUi::body`] and then [`DialogUi::footer`].
///
/// Returns what `add` returned, and whether Escape was pressed (the
/// caller treats it as Cancel or Close). Clicking outside does nothing,
/// so an edit can't be lost by a stray click.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: Id,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut DialogUi<'_>) -> R,
) -> (R, bool) {
    let p = style::palette(ctx);
    let shadow = ctx.global_style().visuals.window_shadow;
    let frame = Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.stroke))
        .corner_radius(CornerRadius::same(radius::OVERLAY))
        .shadow(shadow);
    let title_height = text::SUBTITLE.1;
    let max_body = ctx.content_rect().height()
        - 2.0 * size::DIALOG_MARGIN
        - size::DIALOG_FOOTER_HEIGHT
        - (space::XL + title_height + space::M)
        - space::XL;
    let width = width.min(ctx.content_rect().width() - 2.0 * size::DIALOG_MARGIN);
    let modal = egui::Modal::new(id).frame(frame).backdrop_color(p.smoke).show(ctx, |ui| {
        ui.set_width(width);
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        Frame::new().inner_margin(margin(space::XL, space::XL, space::XL, space::M)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(title).text_style(TextStyle::Name(style::SUBTITLE.into())).color(p.text));
        });
        add(&mut DialogUi { ui, spacing, max_body: max_body.max(size::CONTROL_HEIGHT * 2.0) })
    });
    let escape =
        modal.is_top_modal && !modal.any_popup_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    (modal.inner, escape)
}

/// The parts of a [`dialog`].
pub struct DialogUi<'a> {
    ui: &'a mut Ui,
    spacing: Vec2,
    max_body: f32,
}

impl DialogUi<'_> {
    /// The content, below the title.
    pub fn body<R>(&mut self, add: impl FnOnce(&mut Ui) -> R) -> R {
        let (spacing, max_body) = (self.spacing, self.max_body);
        Frame::new()
            .inner_margin(margin(space::XL, space::XL, 0.0, space::XL))
            .show(self.ui, |ui| {
                ui.spacing_mut().item_spacing = spacing;
                ScrollArea::vertical()
                    .max_height(max_body)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // Leave room for the scroll bar on the right.
                        ui.set_max_width(ui.available_width() - space::S);
                        add(ui)
                    })
                    .inner
            })
            .inner
    }

    /// The button row at the bottom. `add` lays out left to right: put any
    /// left-hand content first, then the buttons in
    /// `ui.with_layout(Layout::right_to_left(..))`, the rightmost first.
    pub fn footer<R>(&mut self, add: impl FnOnce(&mut Ui) -> R) -> R {
        let p = style::palette(self.ui.ctx());
        let spacing = self.spacing;
        let bottom = radius::OVERLAY;
        let r = Frame::new()
            .fill(p.surface_alt)
            .corner_radius(CornerRadius { nw: 0, ne: 0, sw: bottom, se: bottom })
            .inner_margin(Margin::same(space::XL as i8))
            .show(self.ui, |ui| {
                ui.spacing_mut().item_spacing = spacing;
                ui.set_min_width(ui.available_width());
                ui.horizontal(add).inner
            });
        let top = r.response.rect;
        self.ui.painter().hline(top.x_range(), top.top(), Stroke::new(1.0, p.stroke));
        r.inner
    }
}

fn margin(left: f32, right: f32, top: f32, bottom: f32) -> Margin {
    Margin { left: left as i8, right: right as i8, top: top as i8, bottom: bottom as i8 }
}
