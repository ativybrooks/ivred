//! Windows 11 (Fluent) controls that egui doesn't draw that way itself:
//! checkboxes and radio buttons in the accent colour, buttons with icons,
//! and dialogs in the style of WinUI's ContentDialog.
//!
//! The checkbox and radio button keep egui's own widget for layout, input
//! and screen readers (AccessKit), with its drawing made invisible, and
//! paint the Fluent look over it.

use crate::style;
use eframe::egui::{
    self, Align2, Atom, Atoms, Color32, CornerRadius, Frame, Id, IdSalt, Key, Margin, Modifiers, Pos2, Rect, Response,
    RichText, Role, ScrollArea, Stroke, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo, WidgetText, epaint::CircleShape,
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
    paint_check(ui.painter(), icon_rect(&r), *checked, mixed, r.hovered(), &p);
    r
}

/// Draws a Fluent checkbox in `rect` (also used by list rows, which handle
/// their own input).
pub fn paint_check(painter: &egui::Painter, rect: Rect, checked: bool, mixed: bool, hovered: bool, p: &Palette) {
    let on = checked || mixed;
    let fill = match (on, hovered) {
        (true, false) => p.accent,
        (true, true) => p.accent_hover,
        (false, false) => p.surface,
        (false, true) => p.surface_hover,
    };
    let stroke = if on { Stroke::NONE } else { Stroke::new(1.0, p.control_stroke) };
    painter.rect(rect, CornerRadius::same(radius::CONTROL), fill, stroke, StrokeKind::Inside);
    let mark = Stroke::new(1.5, p.accent_text);
    let at = |x: f32, y: f32| rect.min + rect.size() * Vec2::new(x, y);
    if mixed {
        painter.line_segment([at(0.3, 0.5), at(0.7, 0.5)], mark);
    } else if checked {
        painter.line(vec![at(0.27, 0.52), at(0.43, 0.68), at(0.74, 0.35)], mark);
    }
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

/// A toolbar button: icon and label, or only the icon (`label` is then
/// its accessible name) when the window is too narrow for labels.
pub fn tool_button(ui: &mut Ui, glyph: char, label: &str, kind: Kind, compact: bool) -> Response {
    if compact {
        make_button(ui, Some(glyph), None, label, kind, size::CONTROL_HEIGHT)
    } else {
        make_button(ui, Some(glyph), Some(label), label, kind, 0.0)
    }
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

/// A toggle switch (WinUI ToggleSwitch): "On" or "Off", then the track,
/// accent-filled with a light knob on the right when on. `name` is what
/// screen readers announce; the setting's title is beside it.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let p = style::palette(ui.ctx());
    let font = TextStyle::Body.resolve(ui.style());
    let word = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), p.text).size().x;
    let words = word("Off").max(word("On"));
    let gap = space::M;
    let size = Vec2::new(words + gap + size::SWITCH_WIDTH, size::CONTROL_HEIGHT);
    let (rect, mut r) = ui.allocate_exact_size(size, egui::Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, *on, name));
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    let text_color = if enabled { p.text } else { p.text_disabled };
    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        if *on { "On" } else { "Off" },
        font,
        text_color,
    );
    let track = Rect::from_min_size(
        Pos2::new(rect.right() - size::SWITCH_WIDTH, rect.center().y - size::SWITCH_HEIGHT / 2.0),
        Vec2::new(size::SWITCH_WIDTH, size::SWITCH_HEIGHT),
    );
    let half = size::SWITCH_HEIGHT / 2.0;
    let (fill, stroke, knob) = match (enabled, *on) {
        (false, _) => (Color32::TRANSPARENT, p.text_disabled, p.text_disabled),
        (true, true) => (if r.hovered() { p.accent_hover } else { p.accent }, Color32::TRANSPARENT, p.accent_text),
        (true, false) => {
            (if r.hovered() { p.surface_hover } else { Color32::TRANSPARENT }, p.control_stroke, p.text_secondary)
        }
    };
    painter.rect(track, half, fill, Stroke::new(1.0, stroke), StrokeKind::Inside);
    // The knob grows a little under the pointer, like WinUI's.
    let radius = if r.hovered() && enabled { 7.0 } else { 6.0 };
    let x = egui::lerp((track.left() + half)..=(track.right() - half), t);
    painter.circle_filled(Pos2::new(x, track.center().y), radius, knob);
    r
}

/// A settings card: the alt surface with a border, holding setting rows.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = style::palette(ui.ctx());
    Frame::new()
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0, p.stroke))
        .corner_radius(radius::CONTROL)
        .inner_margin(Margin::symmetric(space::L as i8, space::M as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A line between the rows of a card.
pub fn card_divider(ui: &mut Ui) {
    let p = style::palette(ui.ctx());
    ui.add_space(space::S);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.stroke));
    ui.add_space(space::S);
}

/// One setting: its title and description on the left, wrapped short of
/// the control (`control_width` wide) drawn at the right, both centred on
/// the row. The description has its colour: secondary text, or a status's.
pub fn setting_row<R>(
    ui: &mut Ui,
    title: &str,
    description: Option<(&str, Color32)>,
    control_width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = style::palette(ui.ctx());
    let gap = space::L;
    let width = ui.available_width();
    let text_width = (width - control_width - gap).max(size::CONTROL_HEIGHT);
    let title = ui.painter().layout(title.to_owned(), TextStyle::Body.resolve(ui.style()), p.text, text_width);
    let caption = style::font(ui, style::CAPTION);
    let description = description.map(|(d, color)| ui.painter().layout(d.to_owned(), caption, color, text_width));
    let text_height = title.size().y + description.as_ref().map_or(0.0, |d| space::XS + d.size().y);
    let height = text_height.max(size::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(Vec2::new(width, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(Vec2::new(width, height));
        ui.allocate_ui_with_layout(Vec2::new(text_width, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_size(Vec2::new(text_width, height));
            ui.spacing_mut().item_spacing.y = space::XS;
            ui.add_space((height - text_height) / 2.0);
            ui.label(title);
            if let Some(d) = description {
                ui.label(d);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control).inner
    })
    .inner
}

/// The width a [`switch`] takes.
pub fn switch_width(ui: &Ui) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let word = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), Color32::WHITE).size().x;
    word("Off").max(word("On")) + space::M + size::SWITCH_WIDTH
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

/// A compact button for list rows (24 px high, caption text), placed in
/// `rect` at its right edge.
pub fn row_button(ui: &mut Ui, rect: Rect, label: &str) -> Response {
    let p = style::palette(ui.ctx());
    let text = RichText::new(label).text_style(TextStyle::Name(style::CAPTION.into())).color(p.button_text);
    let b = egui::Button::new(text).min_size(Vec2::new(0.0, size::ROW_BUTTON_HEIGHT));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| ui.add(b),
    )
    .inner
}

/// How serious an info bar's message is (WinUI InfoBar severities).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Success,
}

/// What the user did with an info bar.
#[derive(Default)]
pub struct InfoBarOut {
    /// Which action button was clicked.
    pub action: Option<usize>,
    pub closed: bool,
}

/// A message bar in the style of WinUI's InfoBar: a tinted background, the
/// severity's icon (so colour is never the only cue), an optional bold
/// title, the message (wrapped), an optional action button and, when
/// `closable`, a close button.
pub fn info_bar(
    ui: &mut Ui,
    severity: Severity,
    title: Option<&str>,
    message: &str,
    actions: &[&str],
    closable: bool,
) -> InfoBarOut {
    let p = style::palette(ui.ctx());
    let (fill, color, glyph) = match severity {
        Severity::Error => (p.critical_bg, p.critical, icon::ERROR),
        Severity::Warning => (p.caution_bg, p.caution, icon::WARNING),
        Severity::Success => (p.success_bg, p.success, icon::COMPLETED),
    };
    let mut out = InfoBarOut::default();
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, p.stroke))
        .corner_radius(radius::CONTROL)
        .inner_margin(margin(space::L, space::S, space::S, space::S))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let gap = ui.spacing().item_spacing.x;
            let action_width: f32 = actions.iter().map(|l| button_width(ui, None, l) + gap).sum();
            let close_width = if closable { size::CONTROL_HEIGHT + gap } else { 0.0 };
            let icon_width = text::ICON + space::XS + gap;
            // In a narrow place (the Marks panel) the action goes under the
            // message, so the message keeps a readable width.
            let stacked = !actions.is_empty() && ui.available_width() - icon_width - action_width - close_width < 240.0;
            let reserve = close_width + if stacked { 0.0 } else { action_width };
            let mut job = egui::text::LayoutJob::default();
            let body =
                egui::TextFormat { font_id: TextStyle::Body.resolve(ui.style()), color: p.text, ..Default::default() };
            if let Some(title) = title {
                let strong = egui::TextFormat { font_id: style::font(ui, style::BODY_STRONG), ..body.clone() };
                job.append(title, 0.0, strong);
                job.append("  ", 0.0, body.clone());
            }
            job.append(message, 0.0, body);
            // The icon and the first line of the message sit in the middle
            // of a button's height; further lines go below.
            let pad = ((size::CONTROL_HEIGHT - ui.text_style_height(&TextStyle::Body)) / 2.0).max(0.0);
            // `horizontal_top` keeps the bar as tall as its content (a
            // right-to-left layout directly here would fill the height).
            ui.horizontal_top(|ui| {
                ui.set_min_height(size::CONTROL_HEIGHT);
                ui.vertical(|ui| {
                    ui.add_space(pad);
                    let font = style::icon_font(ui.ctx(), text::ICON);
                    ui.label(RichText::new(glyph.to_string()).font(font).color(color));
                });
                ui.add_space(space::XS);
                let width = (ui.available_width() - reserve).max(size::CONTROL_HEIGHT);
                ui.allocate_ui_with_layout(Vec2::new(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.add_space(pad);
                    ui.add(egui::Label::new(job).wrap());
                    if stacked {
                        ui.add_space(space::S);
                        ui.horizontal_wrapped(|ui| {
                            for (i, label) in actions.iter().enumerate() {
                                if button(ui, None, label, Kind::Standard).clicked() {
                                    out.action = Some(i);
                                }
                            }
                        });
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if closable {
                        out.closed = icon_button_flat(ui, icon::CLOSE, "Close").clicked();
                    }
                    if !stacked {
                        // Right to left: the last action goes rightmost.
                        for (i, label) in actions.iter().enumerate().rev() {
                            if button(ui, None, label, Kind::Standard).clicked() {
                                out.action = Some(i);
                            }
                        }
                    }
                });
            });
        });
    out
}

/// The width `button` will take, to centre a row of buttons.
pub fn button_width(ui: &Ui, glyph: Option<char>, label: &str) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let text = ui.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER).size().x);
    let icon = if glyph.is_some() { text::ICON + ui.spacing().icon_spacing } else { 0.0 };
    (text + icon + 2.0 * ui.spacing().button_padding.x).max(size::CONTROL_HEIGHT)
}

/// A borderless icon button (the close button of an info bar).
fn icon_button_flat(ui: &mut Ui, glyph: char, name: &str) -> Response {
    let p = style::palette(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size::CONTROL_HEIGHT), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, radius::CONTROL, p.surface_hover);
    }
    let font = style::icon_font(ui.ctx(), text::ICON);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, font, p.text);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    resp.on_hover_text(name)
}

/// A WinUI progress bar: a 1 px rail with a 3 px accent bar. `fraction`
/// `None` is indeterminate (a moving segment). `label` is what screen
/// readers hear.
pub fn progress_bar(ui: &mut Ui, fraction: Option<f32>, width: f32, label: &str) -> Response {
    let p = style::palette(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, size::PROGRESS_HEIGHT), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let cy = rect.center().y;
    let rail = Rect::from_min_max(Pos2::new(rect.left(), cy - 0.5), Pos2::new(rect.right(), cy + 0.5));
    painter.rect_filled(rail, 0.0, p.control_stroke);
    let bar = |x0: f32, x1: f32| {
        let r = Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom()));
        painter.rect_filled(r, size::PROGRESS_HEIGHT / 2.0, p.accent);
    };
    match fraction {
        Some(f) => bar(rect.left(), rect.left() + rect.width() * f.clamp(0.0, 1.0)),
        None => {
            // A segment 40% wide crossing the rail every 2 seconds.
            let t = (ui.input(|i| i.time) / 2.0).fract() as f32;
            let w = rect.width() * 0.4;
            let x0 = rect.left() - w + (rect.width() + w) * t;
            bar(x0.max(rect.left()), (x0 + w).min(rect.right()));
            ui.ctx().request_repaint();
        }
    }
    let text = match fraction {
        Some(f) => format!("{label}, {:.0}%", f * 100.0),
        None => label.to_owned(),
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, &text));
    resp
}
