//! The Marks list: everything found, by category (and by page in a PDF),
//! each ticked to be blacked out on export.
//!
//! The list is one Tab stop. While it has focus, the arrow keys move the
//! selection, Space ticks or unticks the selected row (a whole category
//! on a category row), Enter shows it on the document, and Left/Right
//! close and open a PDF page. The focusable element moves with the
//! selected row, so the focus ring is drawn around it and screen readers
//! hear that row ("IBAN IT60***456, to check, checkbox, not checked").

use super::*;
use eframe::egui::{Align2, Role, WidgetInfo, epaint::CircleShape};
use ivred::detect::Group;

/// A row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Row {
    /// A PDF page header.
    Page(usize),
    /// A category (a rule, or the unread areas) on a page.
    Category(Option<usize>, &'static str),
    Item(usize),
}

/// A row as shown, with the items it covers.
struct Spec {
    row: Row,
    items: Vec<usize>,
}

/// The list's one focusable element.
pub(super) fn list_id() -> egui::Id {
    egui::Id::unique("ivred-marks-list")
}

/// What the user asked for this frame.
enum Act {
    Select(Row),
    /// Tick or untick (a category: all of it); open or close a page.
    Toggle(Row),
    /// Show on the document; a page: go to it.
    Show(Row),
}

/// The rows in display order: pages (PDF), then categories in rule order
/// with the unread areas last, each followed by its items. A closed page
/// shows only its header.
fn rows(doc: &Document, registry: &Registry, closed: &std::collections::HashSet<usize>) -> Vec<Spec> {
    let pages: Vec<Option<usize>> = match doc.pdf() {
        Some(b) => (0..b.pages.len()).map(Some).collect(),
        None => vec![None],
    };
    let ids: Vec<&'static str> = registry.rules().iter().map(|r| r.id()).chain([UNREAD_RULE]).collect();
    let mut out = Vec::new();
    for page in pages {
        let on_page: Vec<usize> =
            (0..doc.items.len()).filter(|&i| page.is_none_or(|p| doc.items[i].page == p)).collect();
        if on_page.is_empty() {
            continue;
        }
        if let Some(p) = page {
            out.push(Spec { row: Row::Page(p), items: on_page.clone() });
            if closed.contains(&p) {
                continue;
            }
        }
        for id in &ids {
            let items: Vec<usize> = on_page.iter().copied().filter(|&i| doc.items[i].m.rule_id == *id).collect();
            if items.is_empty() {
                continue;
            }
            out.push(Spec { row: Row::Category(page, id), items: items.clone() });
            out.extend(items.into_iter().map(|i| Spec { row: Row::Item(i), items: vec![i] }));
        }
    }
    out
}

impl IvredApp {
    /// The right-hand panel: the Marks list, then the hand-drawn boxes and
    /// what export strips from the file.
    pub(super) fn marks_panel(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        ui.label(RichText::new("Marks").text_style(egui::TextStyle::Name(style::SUBTITLE.into())).color(p.text));
        ui.label(caption("Ticked marks are blacked out when you export.", &p));
        ui.add_space(space::S);
        if self.doc.is_none() {
            ui.label(RichText::new("Open a file to scan it.").color(p.text_secondary));
            return;
        }
        self.skipped_note(ui);
        self.rules_off_note(ui);
        let Some(doc) = &self.doc else { return };
        // Progress is in the band and problems in info bars over the page.
        if doc.items.is_empty() {
            let unread = doc.image().is_some_and(|b| matches!(b.ocr, OcrState::Failed(_)));
            let note = if doc.analysing() {
                "Marks appear here as the text is read."
            } else if unread {
                "The text wasn't read, so nothing was found. Box anything sensitive by hand."
            } else {
                "Nothing detected."
            };
            ui.add(egui::Label::new(RichText::new(note).color(p.text_secondary)).wrap());
        }

        let rows = rows(doc, &self.registry, &self.closed_pages);
        let list_id = list_id();
        let position = |row: Option<Row>| row.and_then(|r| rows.iter().position(|s| s.row == r));
        // A row that disappeared (a page was closed): select its page.
        if let Some(Row::Item(i) | Row::Category(Some(i), _)) = self.selected
            && position(self.selected).is_none()
        {
            let page = match self.selected {
                Some(Row::Item(_)) => doc.items.get(i).map(|it| it.page),
                _ => Some(i),
            };
            self.selected = page.map(Row::Page).filter(|r| position(Some(*r)).is_some());
        }
        let mut acts = Vec::new();
        let focused = ui.memory(|m| m.has_focus(list_id));
        if focused && !rows.is_empty() {
            let arrows = egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(list_id, arrows));
            let at = position(self.selected);
            let key = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            // Space ticks once per press: a held Space (to see the original)
            // repeats, and would flip the row back and forth.
            let space = || ui.input_mut(|i| first_press(i, Key::Space));
            let last = rows.len() - 1;
            let go = |n: usize| acts.push(Act::Select(rows[n].row));
            let mut go = go;
            match at {
                None if key(Key::ArrowDown) || key(Key::ArrowUp) || key(Key::Home) => go(0),
                None if key(Key::End) => go(last),
                Some(n) if key(Key::ArrowDown) => go((n + 1).min(last)),
                Some(n) if key(Key::ArrowUp) => go(n.saturating_sub(1)),
                Some(_) if key(Key::Home) => go(0),
                Some(_) if key(Key::End) => go(last),
                _ => {}
            }
            if let Some(n) = at {
                let row = rows[n].row;
                let page_open = |p: usize| !self.closed_pages.contains(&p);
                if space() {
                    acts.push(Act::Toggle(row));
                }
                if key(Key::Enter) {
                    acts.push(Act::Show(row));
                }
                if let Row::Page(pg) = row
                    && ((key(Key::ArrowLeft) && page_open(pg)) || (key(Key::ArrowRight) && !page_open(pg)))
                {
                    acts.push(Act::Toggle(row));
                }
            }
        }
        let reveal = std::mem::take(&mut self.reveal_selected) || acts.iter().any(|a| matches!(a, Act::Select(_)));
        // The row that carries keyboard focus: the selected one, else the first.
        let focus_row = self.selected.filter(|r| position(Some(*r)).is_some()).or(rows.first().map(|s| s.row));
        let next_selected = acts.iter().rev().find_map(|a| if let Act::Select(r) = a { Some(*r) } else { None });
        let shown_selected = next_selected.or(self.selected);

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let doc = self.doc.as_ref().expect("checked above");
            ui.spacing_mut().item_spacing.y = 2.0;
            for spec in &rows {
                let selected = shown_selected == Some(spec.row);
                let out = self.mark_row(ui, doc, spec, selected, &p);
                if focus_row == Some(spec.row) {
                    let f = ui.interact(out.rect, list_id, Sense::focusable_noninteractive());
                    let (role, checked, label) = self.describe(doc, spec);
                    f.widget_info(|| match checked {
                        Some(c) => WidgetInfo::selected(role, true, c, &label),
                        None => WidgetInfo::labeled(role, true, &label),
                    });
                    if f.gained_focus() && self.selected.is_none() {
                        acts.push(Act::Select(spec.row));
                    }
                }
                if selected && reveal {
                    ui.scroll_to_rect(out.rect, None);
                }
                acts.extend(out.acts);
                if out.focus {
                    ui.memory_mut(|m| m.request_focus(list_id));
                }
            }
            ui.spacing_mut().item_spacing.y = space::S;
            self.other_sections(ui, &p);
        });
        self.apply_acts(ui.ctx(), &rows, acts);
    }

    /// One row; returns its rect and what was clicked.
    fn mark_row(&self, ui: &mut egui::Ui, doc: &Document, spec: &Spec, selected: bool, p: &Palette) -> RowOut {
        let width = ui.available_width();
        let depth = match spec.row {
            Row::Page(_) => 0.0,
            Row::Category(page, _) => page.map_or(0.0, |_| 1.0),
            Row::Item(_) if doc.pdf().is_some() => 2.0,
            Row::Item(_) => 1.0,
        };
        let indent = space::S + depth * space::XL + size::CHECKBOX + space::S;
        // An item whose value and tag (and, when selected, Show) don't fit
        // on one line puts them on a second line: the value is never cut.
        // Hover never changes the layout, so rows don't jump; a hovered row
        // shows Show only where there is room for it.
        let parts = match spec.row {
            Row::Item(i) => Some(item_parts(ui, doc, i)),
            _ => None,
        };
        let show_width = text_width(ui, "Show", caption_font(ui)) + 2.0 * ui.spacing().button_padding.x;
        let fits = |it: &ItemParts, show: bool| {
            let tag = if it.tag.is_some() { space::S + it.tag_width } else { 0.0 };
            let show = if show { space::S + show_width } else { 0.0 };
            indent + it.value_width + tag + show + space::S <= width
        };
        let show_fits = parts.as_ref().is_some_and(|it| fits(it, true));
        let two_lines =
            parts.as_ref().is_some_and(|it| (it.tag.is_some() && !fits(it, false)) || (selected && !show_fits));
        let height = if two_lines { size::ROW_HEIGHT + size::ROW_BUTTON_HEIGHT + space::XS } else { size::ROW_HEIGHT };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::CLICK);
        let mut out = RowOut { rect, acts: Vec::new(), focus: false };
        let id = ui.make_persistent_id(spec.row);
        let painter = ui.painter_at(rect);
        let hovered = ui.rect_contains_pointer(rect);
        if selected || hovered {
            let fill = if selected { p.selection } else { p.surface_hover };
            painter.rect_filled(rect, radius::CONTROL, fill);
        }
        if selected {
            let (w, h) = size::SELECTION_BAR;
            let bar = Rect::from_center_size(Pos2::new(rect.left() + w / 2.0, rect.center().y), Vec2::new(w, h));
            painter.rect_filled(bar, w / 2.0, p.accent);
        }
        if resp.clicked() {
            out.acts.push(Act::Select(spec.row));
            out.focus = true;
        }
        let mut x = rect.left() + space::S + depth * space::XL;
        // The first line's centre; a second line sits below it.
        let cy = rect.top() + size::ROW_HEIGHT / 2.0;

        // The control at the left: a chevron for pages, a checkbox otherwise.
        let control = Rect::from_min_size(Pos2::new(x, cy - size::CHECKBOX / 2.0), Vec2::splat(size::CHECKBOX));
        let c = ui.interact(control, id.with("control"), Sense::CLICK);
        if c.clicked() {
            out.acts.push(Act::Select(spec.row));
            out.acts.push(Act::Toggle(spec.row));
            out.focus = true;
        }
        let ticked = spec.items.iter().filter(|&&i| doc.items[i].checked).count();
        match spec.row {
            Row::Page(pg) => {
                let open = !self.closed_pages.contains(&pg);
                let glyph = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
                let font = style::icon_font(ui.ctx(), size::CHEVRON);
                let color = if c.hovered() { p.text } else { p.text_secondary };
                painter.text(control.center(), Align2::CENTER_CENTER, glyph, font, color);
            }
            _ => widgets::paint_check(
                &painter,
                control,
                ticked == spec.items.len(),
                ticked > 0 && ticked < spec.items.len(),
                c.hovered(),
                p,
            ),
        }
        #[cfg(feature = "harness")]
        if spec.row == Row::Item(0) {
            crate::demo::mark(ui.ctx(), crate::demo::FIRST_ITEM, control);
        }
        x = control.right() + space::S;

        // What it is.
        let right = rect.right() - space::S;
        match spec.row {
            Row::Page(pg) => {
                let font = style::font(ui, style::BODY_STRONG);
                let end = painter.text(Pos2::new(x, cy), Align2::LEFT_CENTER, format!("Page {}", pg + 1), font, p.text);
                let n = count(spec.items.len(), "mark", "marks");
                painter.text(
                    Pos2::new(end.right() + space::S, cy),
                    Align2::LEFT_CENTER,
                    n,
                    caption_font(ui),
                    p.text_secondary,
                );
            }
            Row::Category(_, rule) => {
                if rule == UNREAD_RULE {
                    let (w, h) = size::SWATCH_SMALL;
                    let r = Rect::from_min_size(Pos2::new(x, cy - h / 2.0), Vec2::new(w, h));
                    paint::swatch(&painter, r, MarkState::Unread, p, false);
                    x += w + space::S;
                } else {
                    let group = Group::of(rule).map_or(0, Group::index);
                    let d = size::CATEGORY_DOT;
                    painter.add(CircleShape::filled(Pos2::new(x + d / 2.0, cy), d / 2.0, p.groups[group]));
                    x += d + space::S;
                }
                let name = if rule == UNREAD_RULE { "Not read by OCR" } else { self.registry.label_of(rule) };
                let n = spec.items.len().to_string();
                let n = painter.text(Pos2::new(right, cy), Align2::RIGHT_CENTER, n, caption_font(ui), p.text_secondary);
                // A narrow panel shortens the name, never the count.
                let mut job = LayoutJob::simple_singleline(name.into(), style::font(ui, style::BODY_STRONG), p.text);
                job.wrap = egui::text::TextWrapping::truncate_at_width((n.left() - space::S - x).max(0.0));
                let galley = painter.layout_job(job);
                painter.galley(Pos2::new(x, cy - galley.size().y / 2.0), galley, p.text);
            }
            Row::Item(i) => {
                let item = &doc.items[i];
                let parts = parts.as_ref().expect("item row");
                // One line: value, then tag and Show at the right. Two
                // lines: the value alone, then the tag under it and Show
                // at the right.
                let line2 = rect.top() + size::ROW_HEIGHT + size::ROW_BUTTON_HEIGHT / 2.0 - space::XS;
                let (tag_y, show_y) = if two_lines { (line2, line2) } else { (cy, cy) };
                let mut end = right;
                if selected || (hovered && (show_fits || two_lines)) {
                    let h = size::ROW_HEIGHT;
                    let area = Rect::from_min_max(
                        Pos2::new(rect.center().x, show_y - h / 2.0),
                        Pos2::new(end, show_y + h / 2.0),
                    );
                    let show = widgets::row_button(ui, area, "Show").on_hover_text("Show it on the document (Enter)");
                    if show.clicked() {
                        out.acts.push(Act::Select(spec.row));
                        out.acts.push(Act::Show(spec.row));
                    }
                    if !two_lines {
                        end = show.rect.left() - space::S;
                    }
                }
                if let Some((swatch_state, word)) = parts.tag {
                    let galley = painter.layout_no_wrap(word.into(), caption_font(ui), p.text_secondary);
                    let (w, h) = size::SWATCH_SMALL;
                    let left = if two_lines { x } else { end - parts.tag_width };
                    let r = Rect::from_min_size(Pos2::new(left, tag_y - h / 2.0), Vec2::new(w, h));
                    paint::swatch(&painter, r, swatch_state, p, doc.text().is_some());
                    let at = Pos2::new(r.right() + space::XS, tag_y - galley.size().y / 2.0);
                    painter.galley(at, galley, p.text_secondary);
                    if !two_lines {
                        end = left - space::S;
                    }
                }
                // Only a value wider than the whole row is clipped.
                let mono = egui::TextStyle::Monospace.resolve(ui.style());
                let clip = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(end.max(x), rect.bottom()));
                painter.with_clip_rect(clip).text(Pos2::new(x, cy), Align2::LEFT_CENTER, &parts.label, mono, p.text);
                let mut tip = String::new();
                if !item.m.kind.is_empty() {
                    tip.push_str(item.m.kind);
                }
                if item.copy_of.is_some() {
                    tip.push_str("\nThe same value appears here too, so it is blacked out here as well. Untick it to leave this copy visible.");
                }
                if item.m.confidence == Confidence::Low && item.m.rule_id != UNREAD_RULE {
                    tip.push_str("\nUnsure: the checksum failed or there is no context. Check it before exporting.");
                }
                if !tip.is_empty() {
                    resp.on_hover_text(tip.trim());
                }
            }
        }
        if let Row::Page(_) = spec.row
            && (selected || hovered)
        {
            let area = Rect::from_min_max(Pos2::new(rect.center().x, rect.top()), Pos2::new(right, rect.bottom()));
            if widgets::row_button(ui, area, "Go to page").clicked() {
                out.acts.push(Act::Select(spec.row));
                out.acts.push(Act::Show(spec.row));
            }
        }
        out
    }

    /// Rules switched off in Settings stay off in every later session, so
    /// the Marks panel says which ones aren't searched for.
    fn rules_off_note(&mut self, ui: &mut egui::Ui) {
        let off: Vec<&str> =
            self.registry.rules().iter().filter(|r| !self.is_enabled()(r.id())).map(|r| r.label()).collect();
        if off.is_empty() {
            return;
        }
        let text = format!(
            "{} {} off in Settings, so not searched for: {}.",
            off.len(),
            if off.len() == 1 { "detection rule is" } else { "detection rules are" },
            off.join(", ")
        );
        let out = widgets::info_bar(ui, Severity::Warning, None, &text, &["Settings"], false);
        if out.action.is_some() {
            self.show_settings = true;
        }
        ui.add_space(space::S);
    }

    /// What a screen reader hears for a row.
    fn describe(&self, doc: &Document, spec: &Spec) -> (Role, Option<bool>, String) {
        let ticked = spec.items.iter().filter(|&&i| doc.items[i].checked).count();
        let all = ticked == spec.items.len();
        match spec.row {
            Row::Page(p) => {
                let state = if self.closed_pages.contains(&p) { "collapsed" } else { "expanded" };
                (Role::Button, None, format!("Page {}, {}, {state}", p + 1, count(spec.items.len(), "mark", "marks")))
            }
            Row::Category(_, rule) => {
                let name = if rule == UNREAD_RULE { "Not read by OCR" } else { self.registry.label_of(rule) };
                let n = count(spec.items.len(), "mark", "marks");
                if ticked > 0 && !all {
                    (Role::CheckBox, None, format!("{name}, {n}, {ticked} ticked"))
                } else {
                    (Role::CheckBox, Some(all), format!("{name}, {n}"))
                }
            }
            Row::Item(i) => {
                let item = &doc.items[i];
                // Unread areas are named "Unread text N" already.
                let rule = if item.m.rule_id == UNREAD_RULE { "" } else { self.registry.label_of(item.m.rule_id) };
                let state = match Document::mark_state(item) {
                    MarkState::Check => ", to check",
                    MarkState::Unread => ", not read",
                    _ => "",
                };
                let page = doc.pdf().map(|_| format!(", page {}", item.page + 1)).unwrap_or_default();
                let name = format!("{rule} {}{state}{page}", item.m.masked);
                (Role::CheckBox, Some(item.checked), name.trim_start().to_string())
            }
        }
    }

    fn apply_acts(&mut self, ctx: &egui::Context, rows: &[Spec], acts: Vec<Act>) {
        let mut changed = false;
        for act in acts {
            match act {
                Act::Select(row) => {
                    self.selected = Some(row);
                    self.reveal_selected = true;
                }
                Act::Toggle(Row::Page(p)) => {
                    if !self.closed_pages.remove(&p) {
                        self.closed_pages.insert(p);
                    }
                }
                Act::Toggle(row) => {
                    let Some(spec) = rows.iter().find(|s| s.row == row) else { continue };
                    let Some(doc) = &mut self.doc else { continue };
                    let all = spec.items.iter().all(|&i| doc.items[i].checked);
                    doc.set_checked(&spec.items, !all);
                    changed = true;
                }
                Act::Show(Row::Page(p)) => {
                    if self.doc.as_ref().is_some_and(|d| d.current_page() != p) {
                        self.show_page(ctx, p);
                    }
                }
                Act::Show(row) => {
                    let Some(spec) = rows.iter().find(|s| s.row == row) else { continue };
                    if let Some(&i) = spec.items.first() {
                        self.show_item(ctx, i);
                    }
                }
            }
        }
        if changed {
            if let Some(doc) = self.doc.as_mut() {
                doc.refresh_copies();
            }
            self.invalidate_preview();
        }
    }

    /// Scrolls the document to an item (going to its page first).
    pub(super) fn show_item(&mut self, ctx: &egui::Context, i: usize) {
        let Some(doc) = &self.doc else { return };
        let Some(item) = doc.items.get(i) else { return };
        if doc.text().is_some() {
            self.text_scroll_to = Some(item.m.range.start);
            return;
        }
        let (page, target) = (item.page, item.boxes.first().copied());
        if doc.current_page() != page {
            self.show_page(ctx, page);
        }
        self.scroll_to = target;
    }

    /// Hand-drawn boxes, image metadata and what a PDF export leaves out.
    fn other_sections(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(doc) = &mut self.doc else { return };
        let page_note = doc.pdf().map(|b| format!(" on page {}", b.current + 1)).unwrap_or_default();
        if let Some(manual) = doc.manual_mut() {
            widgets::section(ui, &format!("Boxes you drew{page_note} ({})", manual.len()), false);
            if manual.is_empty() {
                ui.label(caption("Drag on the page to add a box.", p));
            }
            let mut remove = None;
            egui::Grid::new("manual_boxes").num_columns(3).spacing([space::M, space::XS]).show(ui, |ui| {
                for (i, b) in manual.iter().enumerate() {
                    ui.label(format!("Box {}", i + 1));
                    ui.label(RichText::new(format!("{:.0} × {:.0} px", b.w, b.h)).color(p.text_secondary));
                    if widgets::icon_button(ui, icon::DELETE, &format!("Remove box {}", i + 1)).clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                manual.remove(i);
            }
        }
        if let Some(body) = doc.image() {
            widgets::section(ui, "Image metadata", false);
            if body.metadata.is_empty() {
                ui.label(caption("None found.", p));
            } else {
                ui.label(caption("Always stripped on export:", p));
                for m in &body.metadata {
                    ui.label(format!("• {m}"));
                }
            }
        }
        if doc.pdf().is_some() {
            widgets::section(ui, "PDF contents", false);
            ui.add(
                egui::Label::new(caption(
                    "Export rebuilds the PDF from page images, so document info, XMP metadata, attachments, \
                     scripts, comments, form fields, bookmarks and earlier versions are never copied.",
                    p,
                ))
                .wrap(),
            );
        }
    }
}

struct RowOut {
    rect: Rect,
    acts: Vec<Act>,
    /// The row was clicked: the list takes keyboard focus.
    focus: bool,
}

fn caption(text: &str, p: &Palette) -> RichText {
    RichText::new(text).text_style(egui::TextStyle::Name(style::CAPTION.into())).color(p.text_secondary)
}

fn caption_font(ui: &egui::Ui) -> FontId {
    style::font(ui, style::CAPTION)
}

/// An item row's value and its "Check"/"Not read" tag, with their widths.
struct ItemParts {
    label: String,
    value_width: f32,
    tag: Option<(MarkState, &'static str)>,
    tag_width: f32,
}

fn item_parts(ui: &egui::Ui, doc: &Document, i: usize) -> ItemParts {
    let item = &doc.items[i];
    let label = match item.copy_of {
        Some(s) => format!("copy of {}", doc.items[s].m.masked),
        None => item.m.masked.clone(),
    };
    let tag = match (item.m.rule_id == UNREAD_RULE, item.m.confidence) {
        (true, _) => Some((MarkState::Unread, "Not read")),
        (false, Confidence::Low) => Some((MarkState::Check, "Check")),
        _ => None,
    };
    let tag_width = tag.map_or(0.0, |(_, w)| size::SWATCH_SMALL.0 + space::XS + text_width(ui, w, caption_font(ui)));
    let value_width = text_width(ui, &label, egui::TextStyle::Monospace.resolve(ui.style()));
    ItemParts { label, value_width, tag, tag_width }
}

fn text_width(ui: &egui::Ui, text: &str, font: egui::FontId) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, egui::Color32::PLACEHOLDER).size().x)
}

/// Takes every press of `key` without modifiers from this frame's input,
/// and says whether one of them was a new press (not a key repeat).
fn first_press(input: &mut egui::InputState, key: Key) -> bool {
    let mut first = false;
    input.events.retain(|e| match e {
        egui::Event::Key { key: k, pressed: true, repeat, modifiers, .. } if *k == key && modifiers.is_none() => {
            first |= !*repeat;
            false
        }
        _ => true,
    });
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holding Space repeats it: the row is ticked or unticked once, not
    /// flipped back and forth until the key is let go.
    #[test]
    fn held_space_toggles_once() {
        let space = |repeat| egui::Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        };
        let mut input = egui::InputState::default();
        input.events = vec![space(false), space(true), space(true)];
        assert!(first_press(&mut input, Key::Space));
        assert!(input.events.is_empty(), "the repeats are used up too");
        input.events = vec![space(true), space(true)];
        assert!(!first_press(&mut input, Key::Space), "still held: no new press");
    }

    #[test]
    fn rows_group_items_by_category_and_close_pages() {
        let text =
            zeroize::Zeroizing::new("mail a@example.com and b@example.com, IBAN IT60X0542811101000000123456".into());
        let registry = Registry::with_default_rules();
        let doc = Document::from_text("a.txt".into(), text, &registry, |_| true);
        let shown: Vec<Row> = rows(&doc, &registry, &Default::default()).iter().map(|s| s.row).collect();
        let email: Vec<usize> = (0..doc.items.len()).filter(|&i| doc.items[i].m.rule_id == "email").collect();
        assert_eq!(email.len(), 2);
        let at = shown.iter().position(|r| *r == Row::Category(None, "email")).unwrap();
        assert_eq!(shown[at + 1..at + 3], [Row::Item(email[0]), Row::Item(email[1])]);
        assert!(shown.contains(&Row::Category(None, "iban")));
        assert!(!shown.iter().any(|r| matches!(r, Row::Page(_))), "text has no pages");
    }
}
