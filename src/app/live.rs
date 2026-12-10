//! Live mode in the app: picking a window, and the mirror window that shows
//! it redacted. The work happens in `ivred::live`.

use super::{IvredApp, Lock};
use crate::style;
use crate::widgets::{self, Kind};
use eframe::egui::{self, Align, Layout, RichText, ViewportBuilder, ViewportId};
use ivred::live::{Find, Frame, Session, Status, TextReader};
use ivred::platform::{self, WindowId};
use ivred::tokens::{size, space};
use std::sync::Arc;
use std::time::Duration;

/// How often the mirror looks for a new frame.
const REFRESH: Duration = Duration::from_millis(50);

pub struct Live {
    session: Session,
    title: String,
    texture: Option<egui::TextureHandle>,
    shown: Option<Arc<Frame>>,
}

/// The window picker: the windows found when it opened, and the choice.
pub struct Picker {
    windows: Vec<(WindowId, String)>,
    chosen: Option<WindowId>,
}

impl IvredApp {
    pub(super) fn open_live_picker(&mut self) {
        self.live_picker = Some(Picker { windows: platform::list_windows(), chosen: None });
    }

    pub(super) fn stop_live(&mut self) {
        self.live = None;
    }

    fn start_live(&mut self, id: WindowId, title: String) {
        let enabled = self.enabled.iter().filter(|(_, on)| **on).map(|(id, _)| id.to_string()).collect();
        let registry = ivred::detect::Registry::with_my_info(&self.my_info);
        let text = move || platform::WindowText::new(id).map(|t| Box::new(move |f: Find| t.read(f)) as TextReader);
        let session =
            Session::start(move || platform::capture_window(id), ivred::live::ocr_frame, text, registry, enabled);
        self.live = Some(Live { session, title, texture: None, shown: None });
    }

    pub(super) fn live_picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(picker) = &mut self.live_picker else { return };
        let locked = matches!(self.lock, Lock::Locked(_));
        let p = style::palette(ctx);
        let (mut cancel, mut start) = (false, false);
        let id = egui::Id::unique("ivred-live-picker");
        let ((), escape) = widgets::dialog(ctx, id, "Live mode", size::LIVE_WIDTH, |d| {
            d.body(|ui| {
                ui.add(
                    egui::Label::new(
                        "IVRed shows a copy of a window with what it finds blacked out, a few times a \
                         second. Share the \"IVRed Live\" window in your call instead of the original. \
                         Values IVRed doesn't recognise stay visible: look at the copy before you share it.",
                    )
                    .wrap(),
                );
                ui.add_space(space::M);
                if locked {
                    ui.label(
                        RichText::new(
                            "My info is locked: open My info and unlock it first, so your own details are hidden too.",
                        )
                        .color(p.text_secondary),
                    );
                }
                if picker.windows.is_empty() {
                    ui.label(RichText::new("No other windows are open.").color(p.text_secondary));
                }
                egui::ScrollArea::vertical().max_height(size::DIALOG_LIST_HEIGHT).show(ui, |ui| {
                    for (wid, title) in &picker.windows {
                        let selected = picker.chosen == Some(*wid);
                        if ui.selectable_label(selected, title.as_str()).clicked() {
                            picker.chosen = Some(*wid);
                        }
                    }
                });
            });
            d.footer(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = widgets::dialog_button(ui, None, "Cancel", Kind::Standard).clicked();
                    let ready = picker.chosen.is_some() && !locked;
                    start = ui
                        .add_enabled_ui(ready, |ui| widgets::dialog_button(ui, None, "Start", Kind::Accent))
                        .inner
                        .clicked();
                });
            });
        });
        if start && let Some(id) = picker.chosen {
            let title = picker.windows.iter().find(|(w, _)| *w == id).map(|(_, t)| t.clone()).unwrap_or_default();
            self.live_picker = None;
            self.start_live(id, title);
        } else if cancel || escape {
            self.live_picker = None;
        }
    }

    /// The mirror: its own window, the only one of IVRed's that screen
    /// sharing can see. It shows redacted frames only.
    pub(super) fn live_window(&mut self, ctx: &egui::Context) {
        let Some(live) = &mut self.live else { return };
        let builder = ViewportBuilder::default()
            .with_title(format!("IVRed Live: {}", live.title))
            .with_inner_size([960.0, 600.0]);
        let mut close = false;
        ctx.show_viewport_immediate(ViewportId::from_hash_of("ivred-live"), builder, |ui, _| {
            close = ui.input(|i| i.viewport().close_requested());
            egui::CentralPanel::default().frame(egui::Frame::new().fill(egui::Color32::BLACK)).show(ui, |ui| {
                match live.session.status() {
                    Status::Live(frame) => {
                        if !live.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, &frame)) {
                            let img = egui::ColorImage::from_rgba_unmultiplied(
                                [frame.image.width as usize, frame.image.height as usize],
                                &frame.image.pixels,
                            );
                            match &mut live.texture {
                                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                                None => {
                                    live.texture =
                                        Some(ui.ctx().load_texture("ivred-live", img, egui::TextureOptions::LINEAR))
                                }
                            }
                            live.shown = Some(frame);
                        }
                        if let Some(t) = &live.texture {
                            ui.centered_and_justified(|ui| ui.add(egui::Image::new(t).shrink_to_fit()));
                        }
                    }
                    // Nothing of the window is shown until a redacted frame exists.
                    Status::Starting => {
                        ui.centered_and_justified(|ui| ui.label(RichText::new("Starting…").color(egui::Color32::GRAY)));
                    }
                    Status::Paused(why) => {
                        live.texture = None;
                        live.shown = None;
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new(format!("Paused. {why}")).color(egui::Color32::GRAY))
                        });
                    }
                }
            });
        });
        ctx.request_repaint_after(REFRESH);
        if close {
            self.stop_live();
        }
    }
}
