//! Turns the design tokens into egui's fonts and style, follows Windows'
//! light/dark, high-contrast and text-size settings, and provides the type
//! ramp and the keyboard focus ring.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id, LayerId, Margin, Order, Shadow,
    Stroke, StrokeKind, TextStyle, Theme, Vec2,
    epaint::text::{Blob, FontTweak, VariationCoords},
};
use ivred::platform::{self, Appearance};
use ivred::tokens::{Palette, radius, size, space, text};
use std::sync::Arc;

/// Font families registered by [`load_fonts`].
const TEXT: &str = "text";
const TEXT_SEMIBOLD: &str = "text-semibold";
const SMALL: &str = "small";
const DISPLAY: &str = "display-semibold";
const ICONS: &str = "icons";

/// Text styles beyond egui's built-in ones.
pub const CAPTION: &str = "caption";
pub const BODY_STRONG: &str = "body-strong";
pub const SUBTITLE: &str = "subtitle";
pub const TITLE: &str = "title";
pub const ICON: &str = "icon";
pub const ICON_LARGE: &str = "icon-large";

/// How often Windows' appearance settings are read again.
const POLL_SECONDS: f64 = 2.0;

/// The current theme: the palette in use and what it was built from.
pub struct Look {
    pub palette: Palette,
    appearance: Appearance,
    /// Fixed by the screenshot harness: Windows settings are not followed.
    forced: bool,
    last_poll: f64,
    /// The last focus came from the keyboard (Tab, arrows): show the ring.
    keyboard_focus: bool,
}

impl Look {
    /// Loads the fonts and applies the theme Windows is set to.
    pub fn new(ctx: &egui::Context) -> Self {
        load_fonts(ctx);
        let appearance = platform::appearance();
        let look = Self {
            palette: palette_for(&appearance),
            appearance,
            forced: false,
            last_poll: 0.0,
            keyboard_focus: false,
        };
        look.apply(ctx);
        look
    }

    /// A fixed appearance (screenshot harness).
    #[cfg(feature = "harness")]
    pub fn force(&mut self, ctx: &egui::Context, appearance: Appearance) {
        self.forced = true;
        self.appearance = appearance;
        self.palette = palette_for(&appearance);
        self.apply(ctx);
    }

    /// Call once per frame: follows changes to the Windows settings and
    /// tracks whether focus is being moved with the keyboard.
    pub fn update(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if !self.forced && now - self.last_poll >= POLL_SECONDS {
            self.last_poll = now;
            let current = platform::appearance();
            if current != self.appearance {
                self.appearance = current;
                self.palette = palette_for(&current);
                self.apply(ctx);
            }
        }
        if !self.forced {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(POLL_SECONDS));
        }
        ctx.input(|i| {
            if i.pointer.any_pressed() {
                self.keyboard_focus = false;
            }
            let nav =
                [egui::Key::Tab, egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight];
            if nav.iter().any(|&k| i.key_pressed(k)) {
                self.keyboard_focus = true;
            }
        });
    }

    /// Shows the focus ring from now on, as after a key press: for focus
    /// moved by the app (a dialog's default button).
    pub fn show_focus(&mut self) {
        self.keyboard_focus = true;
    }

    fn apply(&self, ctx: &egui::Context) {
        let style = build_style(&self.palette, self.appearance.text_scale);
        let current = Current { palette: self.palette, text_scale: self.appearance.text_scale };
        ctx.data_mut(|d| d.insert_temp(Id::unique(CURRENT), current));
        let theme = if self.palette.mode == ivred::tokens::Mode::Light { Theme::Light } else { Theme::Dark };
        // Both entries get the same style, so egui's own theme switch can't
        // pick a different one.
        ctx.set_style_of(Theme::Light, style.clone());
        ctx.set_style_of(Theme::Dark, style);
        ctx.set_theme(theme);
    }

    /// Draws the Windows focus ring (two rings) around the widget with
    /// keyboard focus. Call at the end of the frame.
    pub fn focus_ring(&self, ctx: &egui::Context) {
        if !self.keyboard_focus {
            return;
        }
        let Some(id) = ctx.memory(|m| m.focused()) else { return };
        let Some(r) = ctx.read_response(id) else { return };
        let p = &self.palette;
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("ivred-focus-ring")));
        let (outer, inner) = size::FOCUS;
        let cr = CornerRadius::same(radius::CONTROL);
        painter.rect_stroke(r.rect, cr, Stroke::new(inner, p.focus_inner), StrokeKind::Outside);
        painter.rect_stroke(r.rect.expand(inner), cr, Stroke::new(outer, p.focus_outer), StrokeKind::Outside);
    }
}

/// Where the palette in use is kept for the widgets ([`palette`]).
const CURRENT: &str = "ivred-current-look";

#[derive(Clone, Copy)]
struct Current {
    palette: Palette,
    text_scale: f32,
}

fn current(ctx: &egui::Context) -> Current {
    ctx.data(|d| d.get_temp(Id::unique(CURRENT))).unwrap_or(Current { palette: Palette::LIGHT, text_scale: 1.0 })
}

/// The palette in use.
pub fn palette(ctx: &egui::Context) -> Palette {
    current(ctx).palette
}

/// Segoe Fluent Icons at `size` points, scaled with the Windows text size.
pub fn icon_font(ctx: &egui::Context, size: f32) -> FontId {
    FontId::new(size * current(ctx).text_scale, family(ICONS))
}

fn palette_for(a: &Appearance) -> Palette {
    match (a.high_contrast, a.dark) {
        (Some(sys), _) => Palette::high_contrast(sys),
        (None, true) => Palette::DARK,
        (None, false) => Palette::LIGHT,
    }
}

/// A font file from `C:\Windows\Fonts`: the first of `names` that exists.
fn system_font(names: &[&str]) -> Option<Vec<u8>> {
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    names.iter().find_map(|n| std::fs::read(dir.join("Fonts").join(n)).ok())
}

fn tweak(coords: &[(&'static [u8; 4], f32)]) -> FontTweak {
    FontTweak { coords: VariationCoords::new(coords.iter().copied()), ..Default::default() }
}

/// Segoe UI Variable (Windows 11) at the weights and optical sizes of the
/// type ramp, falling back to Segoe UI (Windows 10); Segoe Fluent Icons,
/// falling back to Segoe MDL2 Assets; Cascadia Mono, falling back to
/// Consolas. egui's bundled fonts stay last for anything missing. Nothing
/// is bundled: the fonts are read from Windows at startup.
fn load_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let fallbacks_prop = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallbacks_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let mut add = |name: &str, data: FontData| {
        defs.font_data.insert(name.to_owned(), Arc::new(data));
    };
    let mut have = Vec::new();
    if let Some(var) = system_font(&["SegUIVar.ttf"]) {
        let shared: Blob = Arc::new(var);
        let face = |c: &[(&'static [u8; 4], f32)]| FontData::from_blob(shared.clone(), 0).tweak(tweak(c));
        add(TEXT, face(&[(b"wght", 400.0), (b"opsz", 10.5)]));
        add(TEXT_SEMIBOLD, face(&[(b"wght", text::SEMIBOLD), (b"opsz", 10.5)]));
        add(SMALL, face(&[(b"wght", 400.0), (b"opsz", 8.0)]));
        add(DISPLAY, face(&[(b"wght", text::SEMIBOLD), (b"opsz", 36.0)]));
        have.extend([TEXT, TEXT_SEMIBOLD, SMALL, DISPLAY]);
    } else {
        if let Some(regular) = system_font(&["segoeui.ttf"]) {
            add(TEXT, FontData::from_owned(regular.clone()));
            add(SMALL, FontData::from_owned(regular));
            have.extend([TEXT, SMALL]);
        }
        if let Some(semibold) = system_font(&["seguisb.ttf", "segoeuib.ttf"]) {
            add(TEXT_SEMIBOLD, FontData::from_owned(semibold.clone()));
            add(DISPLAY, FontData::from_owned(semibold));
            have.extend([TEXT_SEMIBOLD, DISPLAY]);
        }
    }
    if let Some(icons) = system_font(&["SegoeIcons.ttf", "segmdl2.ttf"]) {
        add(ICONS, FontData::from_owned(icons));
        have.push(ICONS);
    }
    let mono = system_font(&["CascadiaMono.ttf", "consola.ttf"]);
    if let Some(m) = mono {
        add("mono", FontData::from_owned(m));
    }

    // Each family: its own face first, then the text face, then egui's.
    let chain = |first: &str| {
        let mut v: Vec<String> = [first, TEXT].iter().filter(|n| have.contains(n)).map(|n| n.to_string()).collect();
        v.dedup();
        v.extend(fallbacks_prop.iter().cloned());
        v
    };
    for name in [TEXT_SEMIBOLD, SMALL, DISPLAY, ICONS] {
        defs.families.insert(FontFamily::Name(name.into()), chain(name));
    }
    defs.families.insert(FontFamily::Proportional, chain(TEXT));
    let mut m: Vec<String> = defs.font_data.contains_key("mono").then(|| "mono".to_string()).into_iter().collect();
    m.extend(fallbacks_mono);
    defs.families.insert(FontFamily::Monospace, m);
    ctx.set_fonts(defs);
}

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

fn build_style(p: &Palette, scale: f32) -> egui::Style {
    let mut style = egui::Style::default();
    let f = |(size, _): (f32, f32)| size * scale;
    style.text_styles = [
        (TextStyle::Small, FontId::new(f(text::CAPTION), family(SMALL))),
        (TextStyle::Body, FontId::new(f(text::BODY), FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(f(text::BODY), FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(f(text::SUBTITLE), family(DISPLAY))),
        (TextStyle::Monospace, FontId::new(f(text::MONO), FontFamily::Monospace)),
        (TextStyle::Name(CAPTION.into()), FontId::new(f(text::CAPTION), family(SMALL))),
        (TextStyle::Name(BODY_STRONG.into()), FontId::new(f(text::BODY), family(TEXT_SEMIBOLD))),
        (TextStyle::Name(SUBTITLE.into()), FontId::new(f(text::SUBTITLE), family(DISPLAY))),
        (TextStyle::Name(TITLE.into()), FontId::new(f(text::TITLE), family(DISPLAY))),
        (TextStyle::Name(ICON.into()), FontId::new(text::ICON * scale, family(ICONS))),
        (TextStyle::Name(ICON_LARGE.into()), FontId::new(text::ICON_LARGE * scale, family(ICONS))),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(space::S, space::S);
    s.button_padding = Vec2::new(space::M, space::XS);
    s.interact_size = Vec2::new(space::XXL, size::CONTROL_HEIGHT);
    s.window_margin = Margin::same(space::XL as i8);
    s.menu_margin = Margin::same(space::XS as i8);
    s.indent = space::XL;
    s.icon_width = size::CHECKBOX;
    s.icon_width_inner = size::CHECKBOX - 8.0;
    s.icon_spacing = space::S;
    s.tooltip_width = 320.0;
    // Scroll bars take their own space and show whenever there is more to
    // see, rather than floating in only on hover.
    // No fade at the edges: a half-faded row looks like a drawing fault.
    s.scroll = egui::style::ScrollStyle {
        foreground_color: true,
        fade: egui::style::ScrollFadeStyle { strength: 0.0, size: 0.0 },
        ..egui::style::ScrollStyle::solid()
    };

    let v = &mut style.visuals;
    v.dark_mode = p.mode != ivred::tokens::Mode::Light;
    v.override_text_color = None;
    v.weak_text_color = Some(p.text_secondary);
    v.hyperlink_color = p.accent;
    v.faint_bg_color = p.surface_alt;
    v.extreme_bg_color = p.surface;
    v.text_edit_bg_color = Some(p.surface);
    v.warn_fg_color = p.caution;
    v.error_fg_color = p.critical;
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, p.stroke);
    v.window_corner_radius = CornerRadius::same(radius::OVERLAY);
    v.menu_corner_radius = CornerRadius::same(radius::OVERLAY);
    let shadow = if p.mode == ivred::tokens::Mode::HighContrast {
        Shadow::NONE
    } else {
        Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(60) }
    };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.accent_text);
    v.text_cursor.stroke = Stroke::new(2.0, p.text);
    v.disabled_alpha = 0.5;
    v.collapsing_header_frame = false;
    v.slider_trailing_fill = true;
    v.indent_has_left_vline = false;

    let cr = CornerRadius::same(radius::CONTROL);
    let w = &mut v.widgets;
    // Labels, separators, frames.
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.stroke);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = cr;
    // Buttons and checkboxes at rest, hovered, pressed.
    for (wv, fill) in [(&mut w.inactive, p.button), (&mut w.hovered, p.surface_hover), (&mut w.active, p.selection)] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0, p.control_stroke);
        wv.fg_stroke = Stroke::new(1.5, p.button_text);
        wv.corner_radius = cr;
        wv.expansion = 0.0;
    }
    w.open = w.active;
    style
}

/// The font of one of the named text styles ([`CAPTION`], [`SUBTITLE`]…).
pub fn font(ui: &egui::Ui, name: &str) -> FontId {
    TextStyle::Name(name.into()).resolve(ui.style())
}
