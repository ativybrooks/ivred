//! The egui application: toolbar, preview and Detected panel.

use crate::paint;
use crate::style::{self, Look};
use crate::widgets::{self, Kind, Severity};
use marks::Row;

mod history;
mod live;
mod lock;
mod marks;
mod shortcuts;
use eframe::egui::{
    self, Align, Color32, CursorIcon, FontId, Key, Layout, Margin, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, TextFormat, TextureHandle, TextureOptions, Vec2,
    containers::scroll_area::{DragScroll, ScrollSource},
    text::LayoutJob,
};
use history::History;
use ivred::analyse::{self, PageResult};
use ivred::detect::{Confidence, Registry};
use ivred::document::{Document, Item, MarkState, OcrState, PageState, UNREAD_RULE, burned_box};
use ivred::export::{self, Format};
use ivred::flatten;
use ivred::metadata;
use ivred::myinfo::{self, Entry};
use ivred::ocr::{OcrError, OcrPage};
use ivred::pdf;
use ivred::platform::{self, CaptureProtection, FileFilter, WindowId};
use ivred::raster::{self, PixelRect, Rgba};
use ivred::redact::BLOCK;
use ivred::store;
use ivred::text_io::{self, FileKind};
use ivred::tokens::{Mode, Palette, icon, radius, size, space};
use ivred::verify;
use lock::{Lock, PasswordForm, UnlockFor, UnlockPrompt};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use zeroize::Zeroize;

const FILTERS: &[FileFilter] = &[
    FileFilter {
        name: "Supported files",
        extensions: &["txt", "md", "csv", "json", "log", "png", "jpg", "jpeg", "webp", "bmp", "pdf"],
    },
    FileFilter { name: "Text files", extensions: &["txt", "md", "csv", "json", "log"] },
    FileFilter { name: "Images", extensions: &["png", "jpg", "jpeg", "webp", "bmp"] },
    FileFilter { name: "PDF documents", extensions: &["pdf"] },
];

type OcrMessage = (u64, Result<OcrPage, OcrError>);
/// (document generation, page index, analysed page)
type PageMessage = (u64, usize, PageResult);

/// What an export or copy job is doing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Rendering and writing the output.
    Writing,
    /// The verification re-scan of the output.
    Checking,
}

enum ExportMessage {
    /// Stage and pages done in it so far.
    Progress(Stage, usize),
    Done(Result<Checked, String>),
}

/// An output that went through the verification re-scan.
struct Checked {
    bytes: zeroize::Zeroizing<Vec<u8>>,
    /// Copy of an image: the image for the clipboard.
    image: Option<Rgba>,
    report: verify::Report,
}

/// An export (to `path`) or copy running on a worker thread.
struct ExportJob {
    /// The document it was started for; a result for a closed one is dropped.
    gen_: u64,
    rx: mpsc::Receiver<ExportMessage>,
    what: Output,
    path: Option<PathBuf>,
    stage: Stage,
    done: usize,
    total: usize,
}

/// Ticked values the re-scan could still read in an output, which was then
/// not saved or copied.
struct Blocked {
    what: Output,
    findings: Vec<verify::Finding>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Export,
    Copy,
}

pub struct IvredApp {
    hwnd: WindowId,
    /// Fonts, colours and sizes, following the Windows theme.
    pub look: Look,
    /// Export/Copy waiting for the confirm step (marks still need a look).
    confirm_output: Option<Output>,
    /// Focus the confirm step's "Review first" when it next shows, so
    /// Enter never exports by reflex.
    confirm_focus: bool,
    registry: Registry,
    /// Rule on/off switches.
    enabled: HashMap<&'static str, bool>,
    /// Where settings and My info are saved (`None`: nowhere, nothing saved).
    store_dir: Option<PathBuf>,
    /// The settings as last saved, to save again only when they change.
    saved_settings: store::Settings,
    /// The saved My info entries (the registry's My info rule is built from them).
    my_info: Vec<Entry>,
    /// The editor's working copy while it is open.
    my_info_draft: Option<Vec<Entry>>,
    /// Why the saved My info couldn't be read. Nothing overwrites the file
    /// then, except "Delete everything".
    my_info_error: Option<String>,
    confirm_delete_my_info: bool,
    /// Rows whose value looks like several values but the user said to keep
    /// it as one (by value, so deleting rows doesn't move the choice).
    my_info_keep_whole: Vec<zeroize::Zeroizing<String>>,
    /// The My info password: none, locked, or unlocked (the key only).
    lock: Lock,
    /// The open document was searched without My info (it was locked).
    my_info_skipped: bool,
    /// The "Unlock My info" prompt, while it shows.
    unlock: Option<UnlockPrompt>,
    /// Settings' dialog that sets, changes or removes the password.
    password_form: Option<PasswordForm>,
    /// Extra pixels around every image box so no letter edge shows.
    padding: f32,
    /// Widen boxes so their width doesn't reveal the hidden text's length.
    hide_length: bool,
    /// Resolution and page-image encoding of flattened PDF exports.
    pdf_export: flatten::Options,
    /// An export or copy running on a worker thread.
    export_job: Option<ExportJob>,
    /// The last output the verification re-scan blocked, until dismissed.
    blocked: Option<Blocked>,
    /// Where blocked values were read, outlined on the page (page, box).
    readable_marks: Vec<(usize, PixelRect)>,
    doc: Option<Document>,
    /// Incremented per opened document, so a late OCR result for a
    /// previous document is ignored.
    doc_gen: u64,
    ocr_rx: Option<mpsc::Receiver<OcrMessage>>,
    /// Analysed PDF pages arriving from the worker thread.
    page_rx: Option<mpsc::Receiver<PageMessage>>,
    /// Box to scroll into view on the next frame (after "Show").
    scroll_to: Option<PixelRect>,
    /// Text document: byte offset to scroll into view (after "Show").
    text_scroll_to: Option<usize>,
    /// The selected row of the Marks list; its box is outlined on the page.
    selected: Option<Row>,
    /// Scroll the selected row into view on the next frame.
    reveal_selected: bool,
    /// PDF pages closed in the Marks list.
    closed_pages: std::collections::HashSet<usize>,
    error: Option<String>,
    /// Confirmation of the last export/copy, shown in the status bar.
    info: Option<String>,
    /// Where the open document came from (None when pasted). Used for the
    /// export folder and to refuse overwriting the original.
    source: Option<PathBuf>,
    /// Anti-capture switch and what the OS actually granted.
    capture_on: bool,
    capture: CaptureProtection,
    zoom: f32,
    fit_pending: Option<Fit>,
    show_settings: bool,
    /// Cached text preview, rebuilt when the redaction state changes.
    preview: Option<LayoutJob>,
    texture: Option<TextureHandle>,
    /// Image-space start point of a box being drawn.
    drag_from: Option<(f32, f32)>,
    /// Undo and redo of ticks and drawn boxes.
    history: History,
    /// The document is shown without boxes or outlines: Space is held, or
    /// `show_original` is on.
    peek: bool,
    /// The Show original button (Ctrl+H) is on.
    show_original: bool,
    /// The keyboard shortcuts dialog.
    show_shortcuts: bool,
    /// Live mode: the window picker, and the running mirror.
    live_picker: Option<live::Picker>,
    live: Option<live::Live>,
    /// Scripted README demo (harness builds only).
    #[cfg(feature = "harness")]
    pub demo: Option<crate::demo::Demo>,
    /// Screenshots of every screen (harness builds only).
    #[cfg(feature = "harness")]
    shots: Option<crate::shots::Shots>,
    /// Screenshots: show the drop zone as if a file were dragged over.
    #[cfg(feature = "harness")]
    shots_drop: bool,
    /// Screenshots: capture while reading or exporting, which then never ends.
    #[cfg(feature = "harness")]
    shots_frozen: bool,
    /// Screenshots: keeps a fake export's channel open.
    #[cfg(feature = "harness")]
    shots_export_tx: Option<mpsc::Sender<ExportMessage>>,
    /// Screenshots: Settings scrolled to the end.
    #[cfg(feature = "harness")]
    shots_scroll: bool,
    /// Screenshots: show the Caps Lock warning.
    #[cfg(feature = "harness")]
    shots_caps: bool,
    /// Screenshots: as if Space were held.
    #[cfg(feature = "harness")]
    shots_peek: bool,
}

/// How to size the page when a document opens or Fit is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    /// The whole page in the window (images, the Fit button).
    Page,
    /// The page as wide as the window (PDFs, read by scrolling down).
    Width,
}

impl IvredApp {
    pub fn new(hwnd: WindowId, look: Look) -> Self {
        let store_dir = store::dir();
        let settings = store_dir.as_deref().map(store::load_settings).unwrap_or_default();
        let (my_info, lock, my_info_error) = match store_dir.as_deref().map(store::load_my_info) {
            Some(Ok(store::MyInfoFile::Open(entries))) => (entries, Lock::Off, None),
            // Unlocked when a document or the editor is opened.
            Some(Ok(store::MyInfoFile::Locked(sealed))) => (Vec::new(), Lock::Locked(sealed), None),
            Some(Err(e)) => (Vec::new(), Lock::Off, Some(e)),
            None => (Vec::new(), Lock::Off, None),
        };
        let registry = Registry::with_my_info(&my_info);
        let enabled = registry.rules().iter().map(|r| (r.id(), !settings.disabled_rules.contains(r.id()))).collect();
        // Development only: lets the README screenshots be taken. The check
        // is not compiled into release builds, which always start protected.
        #[cfg(debug_assertions)]
        let capture_on = std::env::var_os("IVRED_DEV_ALLOW_CAPTURE").is_none();
        #[cfg(not(debug_assertions))]
        let capture_on = true;
        let capture = platform::set_capture_protection(hwnd, capture_on);
        Self {
            hwnd,
            look,
            confirm_output: None,
            confirm_focus: false,
            registry,
            enabled,
            store_dir,
            padding: settings.padding,
            hide_length: settings.hide_length,
            pdf_export: settings.pdf,
            saved_settings: settings,
            error: my_info_error.clone(),
            my_info,
            my_info_draft: None,
            my_info_error,
            confirm_delete_my_info: false,
            my_info_keep_whole: Vec::new(),
            lock,
            my_info_skipped: false,
            unlock: None,
            password_form: None,
            export_job: None,
            blocked: None,
            readable_marks: Vec::new(),
            doc: None,
            doc_gen: 0,
            ocr_rx: None,
            page_rx: None,
            scroll_to: None,
            text_scroll_to: None,
            selected: None,
            reveal_selected: false,
            closed_pages: Default::default(),
            info: None,
            source: None,
            capture_on,
            capture,
            zoom: 1.0,
            fit_pending: None,
            show_settings: false,
            preview: None,
            texture: None,
            drag_from: None,
            history: History::default(),
            peek: false,
            show_original: false,
            show_shortcuts: false,
            live_picker: None,
            live: None,
            #[cfg(feature = "harness")]
            demo: None,
            #[cfg(feature = "harness")]
            shots: None,
            #[cfg(feature = "harness")]
            shots_drop: false,
            #[cfg(feature = "harness")]
            shots_frozen: false,
            #[cfg(feature = "harness")]
            shots_export_tx: None,
            #[cfg(feature = "harness")]
            shots_scroll: false,
            #[cfg(feature = "harness")]
            shots_caps: false,
            #[cfg(feature = "harness")]
            shots_peek: false,
        }
    }

    /// Screenshot mode: a fixed theme, fake My info, default settings and no
    /// store folder, so nothing of the user's is read, shown or saved.
    #[cfg(feature = "harness")]
    pub fn use_shots(&mut self, ctx: &egui::Context, shots: crate::shots::Shots) {
        self.look.force(ctx, shots.appearance());
        self.store_dir = None;
        self.my_info = crate::shots::fake_my_info();
        self.my_info_error = None;
        self.error = None;
        let settings = store::Settings::default();
        self.padding = settings.padding;
        self.hide_length = settings.hide_length;
        self.pdf_export = settings.pdf;
        self.registry = Registry::with_my_info(&self.my_info);
        self.enabled = self.registry.rules().iter().map(|r| (r.id(), true)).collect();
        self.saved_settings = settings;
        self.shots = Some(shots);
    }

    /// Demo mode: dark theme, no My info, default settings and no store
    /// folder, so the GIF is the same on every PC and nothing of the
    /// user's is read, shown or saved.
    #[cfg(feature = "harness")]
    pub fn use_demo(&mut self, ctx: &egui::Context, demo: crate::demo::Demo) {
        self.look.force(ctx, platform::Appearance { dark: true, high_contrast: None, text_scale: 1.0 });
        self.store_dir = None;
        self.lock = lock::Lock::Off;
        self.my_info = Vec::new();
        self.my_info_error = None;
        self.error = None;
        let settings = store::Settings::default();
        self.padding = settings.padding;
        self.hide_length = settings.hide_length;
        self.pdf_export = settings.pdf;
        self.registry = Registry::with_my_info(&self.my_info);
        self.enabled = self.registry.rules().iter().map(|r| (r.id(), true)).collect();
        self.saved_settings = settings;
        self.demo = Some(demo);
    }

    #[cfg(feature = "harness")]
    fn shots_before(&mut self, ctx: &egui::Context) {
        use crate::shots::Setup;
        let Some(setup) = self.shots.as_mut().and_then(|s| s.before_frame(ctx)) else { return };
        self.show_settings = false;
        self.my_info_draft = None;
        self.confirm_output = None;
        self.shots_unlock();
        self.shots_scroll = false;
        self.shots_caps = false;
        self.shots_peek = false;
        self.show_original = false;
        if self.enabled.values().any(|on| !on) {
            self.enabled.values_mut().for_each(|on| *on = true);
            self.rescan_open_doc();
        }
        self.show_shortcuts = false;
        self.shots_drop = false;
        self.error = None;
        self.info = None;
        self.blocked = None;
        if std::mem::take(&mut self.shots_frozen) {
            self.export_job = None;
            self.shots_export_tx = None;
        }
        match setup {
            Setup::Close => self.close_doc(),
            Setup::Open(path) => self.open_path(ctx, &path),
            Setup::Drop => self.shots_drop = true,
            Setup::Reading(path) => {
                // The result never arrives: the document stays "reading".
                self.open_path(ctx, &path);
                self.ocr_rx = None;
                self.page_rx = None;
                self.shots_frozen = true;
            }
            Setup::OcrFailed(path) => {
                self.open_path(ctx, &path);
                self.ocr_rx = None;
                let registry = &self.registry;
                if let Some(doc) = &mut self.doc {
                    doc.set_ocr_result(Err(OcrError::NoLanguage), registry, |_| true);
                }
            }
            Setup::Error(message) => self.error = Some(message),
            Setup::Saved => {
                let doc = self.doc.as_ref();
                let suggested = |d: &Document| Format::from_name(&d.name).map(|f| export::suggested_name(&d.name, f));
                let file = doc.and_then(suggested).unwrap_or_default();
                self.info = Some(format!("Saved {file}"));
            }
            Setup::Exporting => {
                let (tx, rx) = mpsc::channel();
                self.export_job = Some(ExportJob {
                    gen_: self.doc_gen,
                    rx,
                    what: Output::Export,
                    path: None,
                    stage: Stage::Checking,
                    done: 0,
                    total: 1,
                });
                self.shots_export_tx = Some(tx);
                self.shots_frozen = true;
            }
            Setup::Blocked => {
                let doc = self.doc.as_ref();
                let item = doc.and_then(|d| d.items.iter().position(|i| i.checked && !i.boxes.is_empty()));
                if let (Some(doc), Some(item)) = (doc, item) {
                    let finding = verify::Finding {
                        item,
                        page: 0,
                        found_in: verify::FoundIn::Ocr,
                        rect: doc.items[item].boxes.first().copied(),
                    };
                    self.blocked = Some(Blocked { what: Output::Export, findings: vec![finding] });
                }
            }
            Setup::Select => {
                let doc = self.doc.as_ref();
                let first = doc.and_then(|d| d.needing_a_look().first().copied()).unwrap_or(0);
                self.selected = Some(Row::Item(first));
                self.reveal_selected = true;
                ctx.memory_mut(|m| m.request_focus(marks::list_id()));
                self.look.show_focus();
            }
            Setup::Confirm => {
                self.confirm_output = Some(Output::Export);
                self.confirm_focus = true;
                self.look.show_focus();
            }
            Setup::MyInfo => self.toggle_my_info(),
            Setup::Settings => self.show_settings = true,
            Setup::Unlock(path) => {
                self.shots_lock();
                self.open_path(ctx, &path);
                self.shots_caps = true;
            }
            Setup::Skipped(path) => {
                self.shots_lock();
                self.open_path(ctx, &path);
                self.unlock = None;
            }
            Setup::Peek => self.shots_peek = true,
            Setup::Original => self.show_original = true,
            Setup::RulesOff => {
                self.enabled.insert("phone", false);
                self.enabled.insert("url", false);
                self.rescan_open_doc();
            }
            Setup::Narrow => self.fit_pending = Some(Fit::Page),
            Setup::Shortcuts => self.show_shortcuts = true,
            Setup::MyInfoEmpty => self.my_info_draft = Some(Vec::new()),
            Setup::Protected => {
                self.shots_protect();
                self.show_settings = true;
                self.shots_scroll = true;
            }
            Setup::Password => {
                self.show_settings = true;
                self.password_form = Some(PasswordForm::shots());
            }
        }
    }

    fn is_enabled(&self) -> impl Fn(&str) -> bool + '_ {
        |id| self.enabled.get(id).copied().unwrap_or(true)
    }

    fn close_doc(&mut self) {
        self.invalidate_preview();
        self.texture = None;
        self.doc = None; // Zeroizing buffers are wiped on drop.
        self.source = None;
        self.info = None;
        self.ocr_rx = None;
        self.page_rx = None; // the worker stops at its next page
        self.export_job = None; // its result is dropped (and wiped) unsaved
        self.blocked = None;
        self.readable_marks.clear();
        self.scroll_to = None;
        self.text_scroll_to = None;
        self.selected = None;
        self.closed_pages.clear();
        self.drag_from = None;
        self.my_info_skipped = false;
        self.history.clear();
        // A new document starts with its marks showing.
        self.show_original = false;
        self.doc_gen += 1;
    }

    fn set_text_doc(&mut self, name: String, text: zeroize::Zeroizing<String>) {
        self.close_doc();
        self.scanning();
        self.doc = Some(Document::from_text(name, text, &self.registry, self.is_enabled()));
        self.zoom = 1.0;
        self.error = None;
        self.opened();
    }

    fn set_image_doc(&mut self, ctx: &egui::Context, name: String, bytes: &[u8]) {
        let image = match raster::decode_image(bytes) {
            Ok(img) => img,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        self.close_doc();
        self.texture = Some(upload_texture(ctx, &image));

        // OCR runs on a worker thread so the window stays responsive.
        let (tx, rx) = mpsc::channel();
        let (gen_, ocr_input, repaint) = (self.doc_gen, image.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = platform::ocr(&ocr_input);
            drop(ocr_input);
            let _ = tx.send((gen_, result));
            repaint.request_repaint();
        });
        self.ocr_rx = Some(rx);

        self.doc = Some(Document::from_image(name, image, metadata::list(bytes)));
        self.fit_pending = Some(Fit::Page);
        self.error = None;
        self.opened();
    }

    /// Opens a PDF: shows the first page at once and analyses every page on
    /// a worker thread (text layer + OCR), page by page. PDFium is loaded
    /// here, on the first PDF; if it is missing or refused, only PDFs are
    /// off and the message says so.
    fn set_pdf_doc(&mut self, ctx: &egui::Context, name: String, bytes: zeroize::Zeroizing<Vec<u8>>) {
        let pages = match pdf::page_count(&bytes) {
            Ok(0) => return self.error = Some("This PDF has no pages.".into()),
            Ok(n) => n,
            Err(e) => return self.error = Some(e.to_string()),
        };
        self.close_doc();
        let (tx, rx) = mpsc::channel();
        let (gen_, input, repaint) = (self.doc_gen, bytes.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = analyse::pdf_pages(&input, |i, page| {
                let open = tx.send((gen_, i, page)).is_ok();
                repaint.request_repaint();
                open // stop when the document was closed
            });
            if let Err(e) = result {
                let _ = tx.send((gen_, usize::MAX, Err(e.to_string())));
                repaint.request_repaint();
            }
        });
        self.page_rx = Some(rx);
        self.doc = Some(Document::from_pdf(name, bytes, pages));
        self.show_page(ctx, 0);
        // Pages are read top to bottom: open them as wide as the window.
        self.fit_pending = Some(Fit::Width);
        self.error = None;
        self.opened();
    }

    /// Renders `page` for the preview (the same resolution the analysis uses,
    /// so boxes line up).
    fn show_page(&mut self, ctx: &egui::Context, page: usize) {
        let Some(body) = self.doc.as_mut().and_then(Document::pdf_mut) else { return };
        if page >= body.pages.len() {
            return;
        }
        body.current = page;
        self.drag_from = None;
        match pdf::render_page(&body.bytes, page, analyse::ANALYSIS_DPI) {
            Ok(img) => {
                body.pages[page].size.get_or_insert((img.width, img.height));
                self.texture = Some(upload_texture(ctx, &img));
            }
            Err(e) => {
                self.texture = None;
                self.error = Some(e.to_string());
            }
        }
    }

    fn poll_pages(&mut self) {
        #[cfg(feature = "harness")]
        if self.demo.as_ref().is_some_and(|d| !d.ocr_allowed()) {
            return; // the demo shows the spinner for a fixed time
        }
        let Some(rx) = &self.page_rx else { return };
        let mut got = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            got.push(msg);
        }
        for (gen_, page, result) in got {
            if gen_ != self.doc_gen {
                continue;
            }
            self.scanning();
            let Some(mut doc) = self.doc.take() else { return };
            if page == usize::MAX {
                // The document itself could not be read: every page still
                // pending is marked failed, never left looking clean.
                let n = doc.pdf().map_or(0, |b| b.pages.len());
                let err = result.err().unwrap_or_default();
                for i in 0..n {
                    if doc.pdf().is_some_and(|b| matches!(b.pages[i].state, PageState::Pending)) {
                        doc.set_page_scan(i, Err(err.clone()), &self.registry, self.is_enabled());
                    }
                }
            } else {
                doc.set_page_scan(page, result, &self.registry, self.is_enabled());
            }
            self.history.arrived(Some(&doc));
            self.doc = Some(doc);
        }
    }

    fn poll_ocr(&mut self) {
        #[cfg(feature = "harness")]
        if self.demo.as_ref().is_some_and(|d| !d.ocr_allowed()) {
            return; // the demo shows the spinner for a fixed time
        }
        let Some(rx) = &self.ocr_rx else { return };
        let Ok((gen_, result)) = rx.try_recv() else { return };
        self.ocr_rx = None;
        if gen_ != self.doc_gen {
            return;
        }
        self.scanning();
        if let Some(mut doc) = self.doc.take() {
            doc.set_ocr_result(result, &self.registry, self.is_enabled());
            self.history.arrived(Some(&doc));
            self.doc = Some(doc);
        }
    }

    fn invalidate_preview(&mut self) {
        if let Some(mut job) = self.preview.take() {
            job.text.zeroize();
        }
    }

    pub fn open_path(&mut self, ctx: &egui::Context, path: &Path) {
        let name = path.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
        match text_io::kind_of(path) {
            Some(FileKind::Text) => {
                match text_io::read_file(path, text_io::MAX_TEXT_BYTES).and_then(|b| text_io::decode_text(&b)) {
                    Ok(text) => self.set_text_doc(name, text),
                    Err(e) => self.error = Some(e),
                }
            }
            Some(FileKind::Image) => match text_io::read_file(path, raster::MAX_IMAGE_BYTES) {
                Ok(bytes) => self.set_image_doc(ctx, name, &bytes),
                Err(e) => self.error = Some(e),
            },
            Some(FileKind::Pdf) => match text_io::read_file(path, pdf::MAX_PDF_BYTES) {
                Ok(bytes) => self.set_pdf_doc(ctx, name, bytes),
                Err(e) => self.error = Some(e),
            },
            None => self.error = Some(unsupported(&name)),
        }
        if self.error.is_none() {
            self.source = Some(path.to_path_buf());
        }
    }

    /// Export/Copy wait for OCR: until it finishes nothing is detected yet.
    fn output_ready(&self) -> Result<(), &'static str> {
        match &self.doc {
            None => Err("Open a file or paste something first"),
            Some(d) if d.analysing() => Err("Waiting for text recognition to finish"),
            Some(_) if self.export_job.is_some() => Err("Wait for the current export or copy to finish"),
            Some(d) if d.pdf().is_some_and(|b| b.pages.iter().any(|p| matches!(p.state, PageState::Failed(_)))) => {
                Err("A page couldn't be read, so this PDF can't be exported safely")
            }
            Some(_) => Ok(()),
        }
    }

    /// Copy is for images and text; a PDF is exported as a file.
    fn copy_ready(&self) -> Result<(), &'static str> {
        self.output_ready()?;
        if self.doc.as_ref().is_some_and(|d| d.pdf().is_some()) {
            return Err("PDFs can't be copied: use Export");
        }
        Ok(())
    }

    /// The image with every checked box burned in.
    fn burned_image(&self, doc: &Document) -> Option<Rgba> {
        doc.image().map(|b| export::burn_boxes(&b.image, &doc.redaction_boxes(self.hide_length), self.padding))
    }

    /// Reminder appended to confirmations when unread areas were left visible.
    fn unread_note(doc: &Document) -> String {
        match doc.counts().unread {
            0 => String::new(),
            n => format!(" ({} left visible)", count(n, "unread area", "unread areas")),
        }
    }

    /// Export or Copy, through the confirm step when marks still need a look.
    fn request(&mut self, ctx: &egui::Context, what: Output) {
        let ready = if what == Output::Copy { self.copy_ready() } else { self.output_ready() };
        if ready.is_err() {
            return;
        }
        self.readable_marks.clear();
        if self.doc.as_ref().is_some_and(|d| d.counts().needing_a_look() > 0) {
            self.confirm_output = Some(what);
            self.confirm_focus = true;
            self.look.show_focus();
            return;
        }
        self.run(ctx, what);
    }

    fn run(&mut self, ctx: &egui::Context, what: Output) {
        match what {
            Output::Export => self.export(ctx),
            Output::Copy => self.copy(ctx),
        }
    }

    /// The Export (or Copy) confirm step, when marks still need a look:
    /// lists the "to check" and "not read" marks, each with Show, and the
    /// marks left unticked.
    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(what) = self.confirm_output else { return };
        let Some(doc) = &self.doc else {
            self.confirm_output = None;
            return;
        };
        let p = self.look.palette;
        let counts = doc.counts();
        let look = doc.needing_a_look();
        let text_doc = doc.text().is_some();
        let pdf = doc.pdf().is_some();
        let verb = if what == Output::Export { "Export" } else { "Copy" };
        let title = format!("{} a look", count(look.len(), "mark still needs", "marks still need"));
        let (mut go, mut black_out, mut review) = (false, false, false);
        let mut jump: Option<(usize, Option<PixelRect>)> = None;
        let rule_label = |id: &str| self.registry.rules().iter().find(|r| r.id() == id).map_or("", |r| r.label());
        let id = egui::Id::unique("ivred-confirm-output");
        let ((), escape) = widgets::dialog(ctx, id, &title, size::DIALOG_WIDTH, |d| {
            d.body(|ui| {
                ui.add(
                    egui::Label::new(format!(
                        "{verb} will black out the {} in a copy. Before you {}, check these:",
                        count(counts.redacted, "ticked mark", "ticked marks"),
                        verb.to_lowercase()
                    ))
                    .wrap(),
                );
                ui.add_space(space::S);
                for &i in &look {
                    let item = &doc.items[i];
                    let state = Document::mark_state(item);
                    let page = if pdf { format!(", page {}", item.page + 1) } else { String::new() };
                    let (head, rest) = match state {
                        MarkState::Unread => ("Text OCR couldn't read:", format!("{}{page}", item.m.masked)),
                        _ => ("To check:", format!("{} {}{page}", rule_label(item.m.rule_id), item.m.masked)),
                    };
                    let row = egui::Frame::new()
                        .fill(p.caution_bg)
                        .stroke(if p.mode == Mode::HighContrast { Stroke::new(1.0, p.caution) } else { Stroke::NONE })
                        .corner_radius(radius::CONTROL)
                        .inner_margin(Margin::symmetric(space::M as i8, space::XS as i8));
                    row.show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            glyph(ui, icon::WARNING, p.caution);
                            swatch(ui, state, &p, text_doc, size::SWATCH_SMALL);
                            let mut job = LayoutJob::default();
                            let strong = style::font(ui, style::BODY_STRONG);
                            let body = egui::TextStyle::Body.resolve(ui.style());
                            job.append(head, 0.0, TextFormat::simple(strong, p.text));
                            job.append(&format!(" {rest}"), 0.0, TextFormat::simple(body, p.text));
                            wrapped(ui, job, !text_doc);
                            if !text_doc {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let show = widgets::button(ui, None, "Show", Kind::Standard)
                                        .on_hover_text("Close this and show it on the page");
                                    if show.clicked() {
                                        jump = Some((item.page, item.boxes.first().copied()));
                                    }
                                });
                            }
                        });
                    });
                    ui.add_space(space::XS);
                }
                if counts.visible > 0 {
                    let names: Vec<String> = doc
                        .items
                        .iter()
                        .filter(|i| Document::mark_state(i) == MarkState::Visible)
                        .take(3)
                        .map(|i| format!("{} {}", rule_label(i.m.rule_id), i.m.masked))
                        .collect();
                    let more = if counts.visible > names.len() { ", …" } else { "" };
                    ui.add_space(space::XS);
                    ui.horizontal(|ui| {
                        swatch(ui, MarkState::Visible, &p, text_doc, size::SWATCH_SMALL);
                        let verb = if counts.visible == 1 { "is" } else { "are" };
                        ui.add(
                            egui::Label::new(format!(
                                "{} {verb} unticked and will stay readable: {}{more}",
                                count(counts.visible, "mark", "marks"),
                                names.join(", ")
                            ))
                            .wrap(),
                        );
                    });
                }
            });
            d.footer(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // Right to left: the Windows order reads Export, Black
                    // out these and export, Review first.
                    let first = widgets::dialog_button(ui, None, "Review first", Kind::Standard)
                        .on_hover_text("Go back to the marks without exporting or copying");
                    if std::mem::take(&mut self.confirm_focus) {
                        first.request_focus();
                    }
                    review = first.clicked();
                    // The safe action is the accent one; focus still starts
                    // on Review first, so Enter never acts by reflex.
                    let safe = format!("Black out these and {}", verb.to_lowercase());
                    let icon = if what == Output::Export { icon::EXPORT } else { icon::COPY };
                    black_out = widgets::dialog_button(ui, Some(icon), &safe, Kind::Accent)
                        .on_hover_text("Tick every mark listed above, so each is blacked out too")
                        .clicked();
                    go = widgets::dialog_button(ui, None, verb, Kind::Standard)
                        .on_hover_text("Leave the marks listed above as they are")
                        .clicked();
                });
            });
        });
        if black_out && let Some(doc) = &mut self.doc {
            doc.tick_needing_a_look();
            self.invalidate_preview();
        }
        if go || black_out {
            self.confirm_output = None;
            self.run(ctx, what);
        } else if review || escape || jump.is_some() {
            self.confirm_output = None;
        }
        if let Some((page, target)) = jump {
            if self.doc.as_ref().is_some_and(|d| d.current_page() != page) {
                self.show_page(ctx, page);
            }
            self.scroll_to = target;
        }
    }

    fn export(&mut self, ctx: &egui::Context) {
        if self.output_ready().is_err() {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let formats: Vec<Format> = if doc.image().is_some() {
            Format::IMAGE.to_vec()
        } else if doc.pdf().is_some() {
            vec![Format::Pdf]
        } else {
            vec![Format::Txt]
        };
        let filters: Vec<FileFilter> = formats
            .iter()
            .map(|f| FileFilter {
                name: f.label(),
                extensions: match f {
                    Format::Png => &["png"],
                    Format::Jpg => &["jpg", "jpeg"],
                    Format::Webp => &["webp"],
                    Format::Txt => &["txt"],
                    Format::Pdf => &["pdf"],
                },
            })
            .collect();
        let preferred = Format::from_name(&doc.name).unwrap_or(formats[0]);
        let selected = formats.iter().position(|f| *f == preferred).unwrap_or(0);
        let folder = self.source.as_deref().and_then(Path::parent);
        let name = export::available_name(folder, &export::suggested_name(&doc.name, preferred));
        let Some((path, index)) = self.pick_save_file(&filters, selected, folder, &name) else {
            return; // cancelled
        };
        let format = formats.get(index).copied().unwrap_or(preferred);

        let needles = verify::needles(doc);
        let passes = doc.check_passes();
        if let Some(body) = doc.pdf() {
            let pages: Vec<flatten::PageBoxes> = (0..body.pages.len())
                .map(|i| flatten::PageBoxes {
                    boxes: doc.redaction_boxes_on(i, self.hide_length),
                    size: body.pages[i].size.unwrap_or((1, 1)),
                })
                .collect();
            let (bytes, options, pad, total) = (body.bytes.clone(), self.pdf_export, self.padding, pages.len());
            return self.start_job(ctx, Output::Export, Some(path), total, move |progress| {
                let out = flatten::flatten(&bytes, &pages, pad, options, |n| progress(Stage::Writing, n))
                    .map_err(|e| e.to_string())?;
                drop(bytes);
                let threads = verify::ocr_threads();
                let report = verify::check_pdf(&out, &needles, &passes, threads, platform::ocr_with, |n| {
                    progress(Stage::Checking, n)
                })
                .map_err(|e| e.to_string())?;
                Ok(Checked { bytes: out, image: None, report })
            });
        }
        if doc.image().is_some() {
            let Some(burned) = self.burned_image(doc) else { return };
            return self.start_job(ctx, Output::Export, Some(path), 1, move |progress| {
                let bytes = export::encode_image(&burned, format)?;
                drop(burned);
                progress(Stage::Writing, 1);
                // The file as written (JPEG and WebP are lossy) is what's checked.
                let written = raster::decode_image(&bytes)?;
                let report = verify::check_image(&written, &needles, platform::ocr).map_err(|e| e.to_string())?;
                Ok(Checked { bytes, image: None, report })
            });
        }
        let Some(text) = doc.redacted_text() else { return };
        let report = verify::Report { findings: verify::check_text(&text, &needles), ocr_checked: true };
        let bytes = zeroize::Zeroizing::new(text.as_bytes().to_vec());
        self.finish(Output::Export, Some(path), Checked { bytes, image: None, report });
    }

    /// Writes an export (never over the original) and reports it.
    fn save(&mut self, path: &Path, bytes: &[u8], detail: &str) {
        let Some(doc) = &self.doc else { return };
        match export::write_output(self.source.as_deref(), path, bytes) {
            Ok(()) => {
                let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.info = Some(format!("Saved {file}{detail}{}", Self::unread_note(doc)));
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Runs `work` (write the output, then check it) on a worker thread;
    /// [`Self::poll_export`] saves or copies the result.
    fn start_job(
        &mut self,
        ctx: &egui::Context,
        what: Output,
        path: Option<PathBuf>,
        total: usize,
        work: impl FnOnce(&dyn Fn(Stage, usize)) -> Result<Checked, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let progress = |stage, n| {
                let _ = tx.send(ExportMessage::Progress(stage, n));
                repaint.request_repaint();
            };
            let result = work(&progress);
            let _ = tx.send(ExportMessage::Done(result));
            repaint.request_repaint();
        });
        self.export_job = Some(ExportJob { gen_: self.doc_gen, rx, what, path, stage: Stage::Writing, done: 0, total });
        self.info = None;
    }

    fn poll_export(&mut self) {
        let Some(job) = &mut self.export_job else { return };
        let mut finished = None;
        while let Ok(msg) = job.rx.try_recv() {
            match msg {
                ExportMessage::Progress(stage, n) => (job.stage, job.done) = (stage, n),
                ExportMessage::Done(r) => finished = Some(r),
            }
        }
        let Some(result) = finished else { return };
        let job = self.export_job.take().expect("checked above");
        if job.gen_ != self.doc_gen {
            return;
        }
        match result {
            Ok(checked) => self.finish(job.what, job.path, checked),
            Err(e) => self.error = Some(e),
        }
    }

    /// Saves or copies a checked output, or blocks it when ticked values
    /// are still readable in it.
    fn finish(&mut self, what: Output, path: Option<PathBuf>, checked: Checked) {
        let Checked { bytes, image, report } = checked;
        if !report.findings.is_empty() {
            self.readable_marks = report.findings.iter().filter_map(|f| f.rect.map(|r| (f.page, r))).collect();
            self.blocked = Some(Blocked { what, findings: report.findings });
            self.info = None;
            return;
        }
        let unchecked = if report.ocr_checked { "" } else { " (not OCR-checked: no OCR language installed)" };
        match (what, path) {
            (Output::Export, Some(path)) => {
                let pages = self.doc.as_ref().and_then(Document::pdf).map(|b| b.pages.len());
                let size = match pages {
                    Some(n) => format!(" ({}, {:.1} MB)", count(n, "page", "pages"), bytes.len() as f64 / 1_048_576.0),
                    None => String::new(),
                };
                self.save(&path, &bytes, &format!("{size}{unchecked}"));
            }
            (Output::Copy, _) => {
                let Some(doc) = &self.doc else { return };
                let result = match &image {
                    Some(img) => platform::copy_image(self.hwnd, &bytes, img),
                    None => platform::copy_text(self.hwnd, std::str::from_utf8(&bytes).unwrap_or_default()),
                };
                match result {
                    Ok(()) => {
                        self.info =
                            Some(format!("Copied, kept out of clipboard history{unchecked}{}", Self::unread_note(doc)));
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            (Output::Export, None) => {}
        }
    }

    /// The "still readable" dialog after a blocked export or copy.
    fn blocked_dialog(&mut self, ctx: &egui::Context) {
        let Some(blocked) = &self.blocked else { return };
        let Some(doc) = &self.doc else { return };
        let (verb, done) = match blocked.what {
            Output::Export => ("export", "saved"),
            Output::Copy => ("copy", "copied"),
        };
        let mut close = false;
        let mut jump: Option<(usize, PixelRect)> = None;
        let n = blocked.findings.len();
        let title = format!("{} still readable", count(n, "value is", "values are"));
        let id = egui::Id::unique("ivred-blocked");
        let ((), escape) = widgets::dialog(ctx, id, &title, size::DIALOG_WIDTH, |d| {
            d.body(|ui| {
                ui.add(
                    egui::Label::new(format!(
                        "The {verb} was checked before it was {done}, and these ticked values can still be read in \
                         it, so nothing was {done}. Cover each one with a box (they're outlined in red) and try \
                         again."
                    ))
                    .wrap(),
                );
                ui.add_space(space::S);
                let p = self.look.palette;
                for f in &blocked.findings {
                    let Some(item) = doc.items.get(f.item) else { continue };
                    let rule =
                        self.registry.rules().iter().find(|r| r.id() == item.m.rule_id).map_or("", |r| r.label());
                    let output = if blocked.what == Output::Copy { "copied" } else { "exported" };
                    let found = f.found_in.describe(output, doc.pdf().is_some(), f.page);
                    let row = egui::Frame::new()
                        .fill(p.critical_bg)
                        .stroke(if p.mode == Mode::HighContrast { Stroke::new(1.0, p.critical) } else { Stroke::NONE })
                        .corner_radius(radius::CONTROL)
                        .inner_margin(Margin::symmetric(space::M as i8, space::XS as i8));
                    row.show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            glyph(ui, icon::ERROR, p.critical);
                            let mut job = LayoutJob::default();
                            let strong = style::font(ui, style::BODY_STRONG);
                            let body = egui::TextStyle::Body.resolve(ui.style());
                            let value = format!("{rule} {}", item.m.masked);
                            job.append(&value, 0.0, TextFormat::simple(strong, p.text));
                            job.append(&format!(" {found}"), 0.0, TextFormat::simple(body, p.text));
                            wrapped(ui, job, f.rect.is_some());
                            if let Some(r) = f.rect {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let show = widgets::button(ui, None, "Show", Kind::Standard)
                                        .on_hover_text("Close this and show it on the page");
                                    if show.clicked() {
                                        jump = Some((f.page, r));
                                    }
                                });
                            }
                        });
                    });
                    ui.add_space(space::XS);
                }
            });
            d.footer(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = widgets::dialog_button(ui, None, "Close", Kind::Standard).clicked();
                });
            });
        });
        if close || escape || jump.is_some() {
            self.blocked = None;
        }
        if let Some((page, r)) = jump {
            if self.doc.as_ref().is_some_and(|d| d.current_page() != page) {
                self.show_page(ctx, page);
            }
            self.scroll_to = Some(r);
        }
    }

    fn pick_save_file(
        &self,
        filters: &[FileFilter],
        selected: usize,
        folder: Option<&Path>,
        name: &str,
    ) -> Option<(PathBuf, usize)> {
        #[cfg(feature = "harness")]
        if let Some(demo) = &self.demo {
            return Some((demo.export_dir().join(name), selected));
        }
        platform::pick_save_file(self.hwnd, filters, selected, folder, name)
    }

    fn copy(&mut self, ctx: &egui::Context) {
        if self.copy_ready().is_err() {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let needles = verify::needles(doc);
        if doc.image().is_some() {
            let Some(burned) = self.burned_image(doc) else { return };
            return self.start_job(ctx, Output::Copy, None, 1, move |progress| {
                let png = export::encode_image(&burned, Format::Png)?;
                progress(Stage::Writing, 1);
                let report = verify::check_image(&burned, &needles, platform::ocr).map_err(|e| e.to_string())?;
                Ok(Checked { bytes: png, image: Some(burned), report })
            });
        }
        let Some(text) = doc.redacted_text() else { return };
        let report = verify::Report { findings: verify::check_text(&text, &needles), ocr_checked: true };
        let bytes = zeroize::Zeroizing::new(text.as_bytes().to_vec());
        self.finish(Output::Copy, None, Checked { bytes, image: None, report });
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(path) = platform::pick_open_file(self.hwnd, FILTERS) {
            self.open_path(ctx, &path);
        }
    }

    /// Text wins when the clipboard holds both (e.g. cells copied from a
    /// spreadsheet also carry a picture of the cells).
    fn paste(&mut self, ctx: &egui::Context) {
        match platform::clipboard_text(self.hwnd) {
            Ok(Some(text)) if !text.is_empty() => return self.set_text_doc("clipboard.txt".into(), text),
            Err(e) => return self.error = Some(e),
            _ => {}
        }
        match platform::clipboard_image(self.hwnd) {
            Ok(Some(bytes)) => self.set_image_doc(ctx, "clipboard.png".into(), &bytes),
            Ok(None) => self.error = Some("The clipboard has no text or image to paste.".into()),
            Err(e) => self.error = Some(e),
        }
    }

    /// A dialog is open over the window.
    fn dialog_open(&self) -> bool {
        self.show_settings
            || self.show_shortcuts
            || self.live_picker.is_some()
            || self.my_info_draft.is_some()
            || self.confirm_output.is_some()
            || self.blocked.is_some()
            || self.unlock.is_some()
            || self.password_form.is_some()
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        // Keys a focused text field or an open dialog handles itself are
        // left to it (a text field has its own undo). A focused list or
        // button doesn't use them.
        let free = !self.dialog_open() && !ctx.text_edit_focused();
        let (open, paste, save, copy, dropped, zoom) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::V),
                i.consume_key(Modifiers::COMMAND, Key::S),
                i.consume_key(Modifiers::COMMAND, Key::C),
                i.raw.dropped_files.first().map(|f| f.path().to_path_buf()),
                i.zoom_delta(),
            )
        });
        if free {
            let (undo, redo, zoom_in, zoom_out, fit, help, original) = ctx.input_mut(|i| {
                // Ctrl+Shift+Z first: Ctrl+Z also matches it.
                let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y);
                (
                    i.consume_key(Modifiers::COMMAND, Key::Z),
                    redo,
                    i.consume_key(Modifiers::COMMAND, Key::Equals) || i.consume_key(Modifiers::COMMAND, Key::Plus),
                    i.consume_key(Modifiers::COMMAND, Key::Minus),
                    i.consume_key(Modifiers::COMMAND, Key::Num0),
                    i.consume_key(Modifiers::NONE, Key::F1) || i.consume_key(Modifiers::NONE, Key::Questionmark),
                    i.consume_key(Modifiers::COMMAND, Key::H),
                )
            });
            if undo {
                self.undo();
            }
            if redo {
                self.redo();
            }
            if zoom_in {
                self.set_zoom(self.zoom * 1.25);
            }
            if zoom_out {
                self.set_zoom(self.zoom / 1.25);
            }
            if fit {
                self.fit();
            }
            if help {
                self.show_shortcuts = true;
            }
            if original && self.doc.is_some() {
                self.show_original = !self.show_original;
            }
        }
        // Hold Space to see the original. A focused control (the Marks
        // list, a button) keeps Space for itself.
        let focused = ctx.memory(|m| m.focused().is_some());
        let held = free && !focused && self.doc.is_some() && ctx.input(|i| i.key_down(Key::Space));
        let peek = held || (self.show_original && self.doc.is_some());
        #[cfg(feature = "harness")]
        let peek = peek || self.shots_peek;
        if peek != self.peek {
            self.peek = peek;
            self.invalidate_preview();
        }
        if open {
            self.open_dialog(ctx);
        }
        if paste {
            self.paste(ctx);
        }
        if save {
            self.request(ctx, Output::Export);
        }
        if copy {
            self.request(ctx, Output::Copy);
        }
        if let Some(path) = dropped {
            self.open_path(ctx, &path);
        }
        if zoom != 1.0 {
            self.set_zoom(self.zoom * zoom);
        }
    }

    /// Fits the page in the window (images and PDFs), or back to 100% (text).
    fn fit(&mut self) {
        if self.texture.is_some() {
            self.fit_pending = Some(Fit::Page);
        } else {
            self.set_zoom(1.0);
        }
    }

    fn undo(&mut self) {
        if let Some(doc) = &mut self.doc
            && self.history.undo(doc)
        {
            self.after_history();
        }
    }

    fn redo(&mut self) {
        if let Some(doc) = &mut self.doc
            && self.history.redo(doc)
        {
            self.after_history();
        }
    }

    /// After undo or redo: copies may have come or gone.
    fn after_history(&mut self) {
        let len = self.doc.as_ref().map_or(0, |d| d.items.len());
        if let Some(Row::Item(i)) = self.selected
            && i >= len
        {
            self.selected = None;
        }
        self.drag_from = None;
        self.invalidate_preview();
    }

    fn set_zoom(&mut self, z: f32) {
        let z = z.clamp(0.05, 8.0);
        if (z - self.zoom).abs() > f32::EPSILON {
            self.zoom = z;
            self.invalidate_preview();
        }
    }

    /// The command bar: file commands and zoom on the left, My info and
    /// Settings on the right. Export lives in the band below.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.look.palette;
        // Icons only when the window is too narrow for the labels.
        let compact = ui.available_width() < size::TOOLBAR_LABELS_WIDTH;
        ui.horizontal(|ui| {
            ui.set_min_height(size::CONTROL_HEIGHT);
            if widgets::tool_button(ui, icon::OPEN, "Open", Kind::Standard, compact)
                .on_hover_text("Open a file (Ctrl+O)")
                .clicked()
            {
                self.open_dialog(&ctx);
            }
            let paste = widgets::tool_button(ui, icon::PASTE, "Paste", Kind::Standard, compact)
                .on_hover_text("Paste text or an image from the clipboard (Ctrl+V)");
            if paste.clicked() {
                self.paste(&ctx);
            }
            let live_on = self.live.is_some();
            let live = widgets::tool_button(
                ui,
                icon::LIVE,
                "Live",
                if live_on { Kind::Accent } else { Kind::Standard },
                compact,
            )
            .on_hover_text(if live_on {
                "Stop Live mode"
            } else {
                "Live mode: a copy of another window with what IVRed finds blacked out, to share in a call"
            });
            if live.clicked() {
                if live_on { self.stop_live() } else { self.open_live_picker() }
            }
            ui.separator();
            ui.add_enabled_ui(self.texture.is_some() || self.doc.as_ref().is_some_and(|d| d.text().is_some()), |ui| {
                if widgets::icon_button(ui, icon::ZOOM_OUT, "Zoom out (Ctrl+minus or Ctrl+scroll)").clicked() {
                    self.set_zoom(self.zoom / 1.25);
                }
                ui.label(RichText::new(format!("{:.0}%", self.zoom * 100.0)).color(p.text_secondary));
                if widgets::icon_button(ui, icon::ZOOM_IN, "Zoom in (Ctrl+plus or Ctrl+scroll)").clicked() {
                    self.set_zoom(self.zoom * 1.25);
                }
            });
            ui.add_enabled_ui(self.texture.is_some(), |ui| {
                let fit = widgets::tool_button(ui, icon::FIT, "Fit", Kind::Standard, compact)
                    .on_hover_text("Fit the page in the window (Ctrl+0)");
                if fit.clicked() {
                    self.fit_pending = Some(Fit::Page);
                }
            });
            ui.separator();
            let undo = ui
                .add_enabled_ui(self.history.can_undo(), |ui| widgets::icon_button(ui, icon::UNDO, "Undo (Ctrl+Z)"))
                .inner;
            if undo.clicked() {
                self.undo();
            }
            let redo = ui
                .add_enabled_ui(self.history.can_redo(), |ui| widgets::icon_button(ui, icon::REDO, "Redo (Ctrl+Y)"))
                .inner;
            if redo.clicked() {
                self.redo();
            }
            ui.separator();
            let on = self.show_original;
            let kind = if on { Kind::Accent } else { Kind::Standard };
            let original = ui
                .add_enabled_ui(self.doc.is_some(), |ui| {
                    widgets::tool_button(ui, icon::REVEAL, "Show original", kind, compact)
                })
                .inner
                .on_hover_text(if on {
                    "Showing the original: click to show the marks again (Ctrl+H)"
                } else {
                    "Hide all boxes to compare with the original, until clicked again (Ctrl+H)"
                });
            original.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, self.doc.is_some(), on, "Show original")
            });
            #[cfg(feature = "harness")]
            crate::demo::mark(ui.ctx(), crate::demo::ORIGINAL, original.rect);
            if original.clicked() {
                self.show_original = !on;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let settings = widgets::tool_button(ui, icon::SETTINGS, "Settings", Kind::Standard, compact)
                    .on_hover_text("Settings: detection rules, boxes, PDF export and privacy");
                if settings.clicked() {
                    self.show_settings = !self.show_settings;
                }
                if widgets::icon_button(ui, icon::KEYBOARD, "Keyboard shortcuts (F1)").clicked() {
                    self.show_shortcuts = true;
                }
                let my_info = widgets::tool_button(ui, icon::MY_INFO, "My info", Kind::Standard, compact)
                    .on_hover_text("My info: your own details, always found and redacted");
                if my_info.clicked() {
                    self.toggle_my_info();
                }
            });
        });
    }

    /// The band under the toolbar: how many marks are in each state, with
    /// the swatch and line style each has on the document (so the counts are
    /// the legend), then Copy and Export. "To check" and "not read" turn
    /// into warnings while above zero.
    fn band(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        let ctx = ui.ctx().clone();
        let Some(doc) = &self.doc else { return };
        let counts = doc.counts();
        let text_doc = doc.text().is_some();
        egui::Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.stroke))
            .corner_radius(radius::OVERLAY)
            .inner_margin(Margin::symmetric(space::L as i8, space::M as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let note = ui.available_width() >= size::BAND_NOTE_WIDTH;
                let band_width = ui.available_width();
                ui.horizontal(|ui| {
                    ui.set_min_height(size::BAND_HEIGHT - 2.0 * space::M);
                    ui.spacing_mut().item_spacing.x = space::S;
                    let chips = [
                        (MarkState::Redacted, counts.redacted, "blacked out", "Ticked marks and boxes you drew: blacked out when you export."),
                        (MarkState::Visible, counts.visible, "left visible", "Unticked marks: they stay readable in the export."),
                        (MarkState::Check, counts.check, "to check", "Unsure matches (a checksum failed or there is no context). Check each one, then tick it to black it out."),
                        (MarkState::Unread, counts.unread, "not read", "Areas that look like text but no OCR pass could read. They may hold sensitive data."),
                    ];
                    for (state, n, label, tip) in chips {
                        if state == MarkState::Unread && text_doc {
                            continue; // text has no OCR
                        }
                        let warn = n > 0 && matches!(state, MarkState::Check | MarkState::Unread);
                        if chip_words(band_width, warn) {
                            band_chip(ui, &p, state, n, label, warn, text_doc).on_hover_text(tip);
                        } else {
                            band_chip(ui, &p, state, n, "", warn, text_doc).on_hover_text(format!("{n} {label}. {tip}"));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ready = self.output_ready();
                        let export = ui
                            .add_enabled_ui(ready.is_ok(), |ui| widgets::button(ui, Some(icon::EXPORT), "Export", Kind::Accent))
                            .inner
                            .on_hover_text("Save a blacked-out copy (Ctrl+S). The original is never changed.")
                            .on_disabled_hover_text(ready.err().unwrap_or_default());
                        #[cfg(feature = "harness")]
                        crate::demo::mark(ui.ctx(), crate::demo::EXPORT, export.rect);
                        if export.clicked() {
                            self.request(&ctx, Output::Export);
                        }
                        let copy_ready = self.copy_ready();
                        let copy = ui
                            .add_enabled_ui(copy_ready.is_ok(), |ui| widgets::button(ui, Some(icon::COPY), "Copy", Kind::Standard))
                            .inner
                            .on_hover_text("Copy the blacked-out result (Ctrl+C), kept out of clipboard history")
                            .on_disabled_hover_text(copy_ready.err().unwrap_or_default());
                        if copy.clicked() {
                            self.request(&ctx, Output::Copy);
                        }
                        if let Some((what, fraction)) = self.progress() {
                            let block = Vec2::new(size::PROGRESS_WIDTH, ui.available_height());
                            ui.allocate_ui_with_layout(block, Layout::top_down(Align::Min), |ui| {
                                ui.label(RichText::new(&what).color(p.text));
                                ui.add_space(space::XS);
                                widgets::progress_bar(ui, fraction, size::PROGRESS_WIDTH, &what);
                            });
                        } else if note {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "Export applies the ticked marks to a copy.\nThe original file is not changed.",
                                    )
                                    .text_style(egui::TextStyle::Name(style::CAPTION.into()))
                                    .color(p.text_secondary),
                                )
                                .halign(Align::Max),
                            );
                        }
                    });
                });
            });
    }

    /// The text as it is in the file, while Space is held.
    fn plain_text_preview(&self, text: &str) -> LayoutJob {
        let p = self.look.palette;
        let font = FontId::monospace(size::TEXT_DOC_FONT * self.zoom);
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        job.append(
            &text.replace('\r', ""),
            0.0,
            TextFormat { font_id: font, color: p.paper_text, ..Default::default() },
        );
        job
    }

    fn build_text_preview(&self, doc: &Document, text: &str) -> LayoutJob {
        let p = self.look.palette;
        let font = FontId::monospace(size::TEXT_DOC_FONT * self.zoom);
        let plain = TextFormat { font_id: font.clone(), color: p.paper_text, ..Default::default() };
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        let push = |job: &mut LayoutJob, s: &str, fmt: TextFormat| {
            if s.contains('\r') {
                job.append(&s.replace('\r', ""), 0.0, fmt);
            } else {
                job.append(s, 0.0, fmt);
            }
        };

        // Matches may overlap (a low-confidence one around a high-confidence
        // one), so split the text at every match boundary and style each
        // segment: checked wins (black), then unchecked high, then low.
        let mut cuts: Vec<usize> = vec![0, text.len()];
        cuts.extend(doc.items.iter().flat_map(|i| [i.m.range.start, i.m.range.end]));
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let seg = w[0]..w[1];
            let covering = doc.items.iter().filter(|i| i.m.range.start <= seg.start && seg.end <= i.m.range.end);
            let (mut checked, mut high, mut low) = (false, false, false);
            for i in covering {
                checked |= i.checked;
                high |= i.m.confidence == Confidence::High;
                low |= i.m.confidence == Confidence::Low;
            }
            let s = &text[seg];
            if checked {
                // Exactly what the export will contain: one █ per char, black.
                let blocks: String = s.chars().map(|c| if c == '\n' || c == '\r' { c } else { BLOCK }).collect();
                let fmt = TextFormat { color: p.paper_redact, background: p.paper_redact, ..plain.clone() };
                push(&mut job, &blocks, fmt);
            } else if high || low {
                let bg = if high { p.paper_visible } else { p.paper_check };
                push(&mut job, s, TextFormat { color: p.paper_highlight_text, background: bg, ..plain.clone() });
            } else {
                push(&mut job, s, plain.clone());
            }
        }
        job
    }

    fn preview_area(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        let Some(doc) = &self.doc else {
            self.empty_state(ui);
            return;
        };
        if let Some(text) = doc.text() {
            if self.preview.is_none() {
                self.preview =
                    Some(if self.peek { self.plain_text_preview(text) } else { self.build_text_preview(doc, text) });
            }
            let job = self.preview.clone().expect("built above");
            // Light "paper" so the black boxes stand out in both themes.
            egui::Frame::new().fill(p.paper).inner_margin(space::M).corner_radius(radius::CONTROL).show(ui, |ui| {
                ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                    // Not selectable: the preview must not become a way to copy text out.
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let shown = ui.add(egui::Label::new(galley.clone()).selectable(false).extend());
                    if let Some(byte) = self.text_scroll_to.take() {
                        // The preview drops CRs; blacked-out text keeps one block per char.
                        let at = text.get(..byte).map_or(0, |t| t.chars().filter(|&c| c != '\r').count());
                        let r = galley.pos_from_cursor(egui::text::CCursor::new(at));
                        ui.scroll_to_rect(r.translate(shown.rect.min.to_vec2()).expand(space::XL), Some(Align::Center));
                    }
                });
            });
        } else {
            let is_pdf = doc.pdf().is_some();
            if is_pdf {
                egui::Panel::top("page_bar").show_separator_line(false).show(ui, |ui| self.page_bar(ui));
            }
            // Permanent reminder: OCR is never a guarantee.
            let note = if is_pdf {
                "Note: text in pictures and scans is read by OCR, which can miss text. Check every page."
            } else {
                "Note: OCR can miss text, check the image before exporting."
            };
            egui::Panel::bottom("ocr_note").show_separator_line(false).show(ui, |ui| {
                ui.colored_label(p.caution, note);
            });
            self.image_preview(ui);
        }
        if self.peek {
            self.peek_note(ui);
        }
    }

    /// While Space is held: says the marks are hidden, over the page.
    fn peek_note(&self, ui: &egui::Ui) {
        let p = self.look.palette;
        let area = ui.max_rect();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let text = if self.show_original {
            "Original: press Ctrl+H or Show original to show the marks again"
        } else {
            "Original: release Space to show the marks again"
        };
        let galley = ui.painter().layout_no_wrap(text.into(), font, p.text);
        let size = galley.size() + Vec2::new(2.0 * space::L, 2.0 * space::S);
        // At the bottom, where it covers the least of the page.
        let rect =
            Rect::from_min_size(Pos2::new(area.center().x - size.x / 2.0, area.bottom() - size.y - space::XXL), size);
        let painter =
            ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("ivred_peek")));
        painter.rect(rect, radius::OVERLAY, p.surface, Stroke::new(1.0, p.stroke), StrokeKind::Inside);
        painter.galley(rect.min + Vec2::new(space::L, space::S), galley, p.text);
    }

    fn image_preview(&mut self, ui: &mut egui::Ui) {
        let Self {
            doc: Some(doc),
            texture: Some(texture),
            zoom,
            fit_pending,
            padding,
            hide_length,
            drag_from,
            scroll_to,
            readable_marks,
            look,
            selected,
            peek,
            ..
        } = self
        else {
            return;
        };
        let peek = *peek;
        let Some((iw, ih)) = doc.canvas_size() else { return };
        let page = doc.current_page();
        if let Some(fit) = fit_pending.take() {
            let avail = ui.available_size() - Vec2::splat(space::L);
            let width = avail.x / iw as f32;
            *zoom = match fit {
                Fit::Page => width.min(avail.y / ih as f32),
                // Leave room for the vertical scroll bar the tall page brings.
                Fit::Width => (avail.x - ui.spacing().scroll.allocated_width()) / iw as f32,
            }
            .clamp(0.05, 1.0);
        }
        let zoom = *zoom;
        let pad = *padding;
        let p = look.palette;
        let length = doc.length_context(page, *hide_length);
        // Checked boxes are shown exactly as they will be burned.
        let shown = |item: &Item, b: &PixelRect| if item.checked { burned_box(item, *b, length.as_ref()) } else { *b };

        let no_drag_scroll = ScrollSource { drag: DragScroll::Never, ..Default::default() };
        ScrollArea::both().auto_shrink(false).scroll_source(no_drag_scroll).show(ui, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(iw as f32, ih as f32) * zoom, Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            painter.image(texture.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

            // The exact pixel area that will be burned in, in screen space.
            let burn_rect = |r: &PixelRect| {
                let (x0, y0, x1, y1) = r.padded_pixels(pad, iw, ih);
                Rect::from_min_max(
                    rect.min + Vec2::new(x0 as f32, y0 as f32) * zoom,
                    rect.min + Vec2::new(x1 as f32, y1 as f32) * zoom,
                )
            };
            let to_image = |p: Pos2| {
                (((p.x - rect.min.x) / zoom).clamp(0.0, iw as f32), ((p.y - rect.min.y) / zoom).clamp(0.0, ih as f32))
            };

            if let Some(target) = scroll_to.take() {
                ui.scroll_to_rect(burn_rect(&target), Some(Align::Center));
            }
            // Middle-button drag moves the page around.
            if resp.dragged_by(egui::PointerButton::Middle) {
                ui.scroll_with_delta(resp.drag_delta());
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            if peek {
                // The original: no boxes, outlines or editing.
                *drag_from = None;
                return;
            }
            for item in doc.items.iter().filter(|i| i.page == page) {
                for b in item.boxes.iter().map(|b| shown(item, b)) {
                    let b = &b;
                    paint::state_box(&painter, burn_rect(b), Document::mark_state(item), &p);
                }
            }
            for b in doc.manual() {
                paint::state_box(&painter, burn_rect(b), MarkState::Redacted, &p);
            }
            // The mark selected in the Marks list.
            if let Some(Row::Item(i)) = selected
                && let Some(item) = doc.items.get(*i).filter(|it| it.page == page)
            {
                for b in item.boxes.iter().map(|b| shown(item, b)) {
                    let r = burn_rect(&b).expand(size::STATE_STROKE + space::XS);
                    painter.rect_stroke(
                        r,
                        radius::CONTROL,
                        Stroke::new(size::STATE_STROKE, p.accent),
                        StrokeKind::Outside,
                    );
                }
            }
            // Where a blocked export could still read a ticked value.
            for (_, b) in readable_marks.iter().filter(|(p, _)| *p == page) {
                painter.rect_stroke(
                    burn_rect(b),
                    0.0,
                    Stroke::new(size::ALERT_STROKE, p.critical),
                    StrokeKind::Outside,
                );
            }

            // Draw a new box by dragging.
            if resp.drag_started_by(egui::PointerButton::Primary) {
                *drag_from = ui.input(|i| i.pointer.press_origin()).map(to_image);
            }
            let current = resp.interact_pointer_pos().map(to_image);
            if let (Some(from), Some(to)) = (*drag_from, current)
                && resp.dragged_by(egui::PointerButton::Primary)
            {
                let r = PixelRect::from_corners(from, to);
                let screen = Rect::from_min_max(
                    rect.min + Vec2::new(r.x, r.y) * zoom,
                    rect.min + Vec2::new(r.right(), r.bottom()) * zoom,
                );
                painter.rect_stroke(screen, 0.0, Stroke::new(size::DRAWING_STROKE, p.drawing), StrokeKind::Outside);
            }
            if resp.drag_stopped()
                && let (Some(from), Some(to)) = (drag_from.take(), current)
            {
                let r = PixelRect::from_corners(from, to);
                if r.w >= 3.0
                    && r.h >= 3.0
                    && let Some(manual) = doc.manual_mut()
                {
                    manual.push(r);
                }
            }

            // Click a box to remove it: manual boxes are deleted, detected
            // ones are unchecked (and re-checked on a second click).
            if resp.clicked()
                && let Some((x, y)) = resp.interact_pointer_pos().map(to_image)
            {
                let hit = |r: &PixelRect| {
                    let (x0, y0, x1, y1) = r.padded_pixels(pad, iw, ih);
                    x >= x0 as f32 && x <= x1 as f32 && y >= y0 as f32 && y <= y1 as f32
                };
                let manual_hit = doc.manual().iter().rposition(&hit);
                if let (Some(i), Some(manual)) = (manual_hit, doc.manual_mut()) {
                    manual.remove(i);
                } else if let Some(i) =
                    doc.items.iter().position(|it| it.page == page && it.boxes.iter().any(|b| hit(&shown(it, b))))
                {
                    doc.set_checked(&[i], !doc.items[i].checked);
                    doc.refresh_copies();
                }
            }
            resp.on_hover_cursor(CursorIcon::Crosshair);
        });
    }

    /// Prev / Next and the page counter above a PDF.
    fn page_bar(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        let Some(body) = self.doc.as_ref().and_then(Document::pdf) else { return };
        let (current, count) = (body.current, body.pages.len());
        let state = match &body.pages[current].state {
            PageState::Pending => Some((p.caution, "analysing…".to_string())),
            PageState::Failed(e) => Some((p.critical, format!("could not be read: {e}"))),
            PageState::Done { ocr: OcrState::Failed(e), .. } => Some((p.critical, format!("OCR failed: {e}"))),
            PageState::Done { .. } => None,
        };
        let mut go = None;
        ui.horizontal(|ui| {
            let prev = ui.add_enabled_ui(current > 0, |ui| widgets::icon_button(ui, icon::PREVIOUS, "Previous page"));
            if prev.inner.clicked() {
                go = Some(current - 1);
            }
            ui.label(format!("Page {} of {count}", current + 1));
            let next = ui.add_enabled_ui(current + 1 < count, |ui| widgets::icon_button(ui, icon::NEXT, "Next page"));
            if next.inner.clicked() {
                go = Some(current + 1);
            }
            if let Some((color, text)) = state {
                ui.colored_label(color, text);
            }
        });
        if let Some(page) = go {
            let ctx = ui.ctx().clone();
            self.show_page(&ctx, page);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        ui.horizontal(|ui| {
            ui.set_min_height(size::STATUS_HEIGHT);
            let caption = |text: String| {
                RichText::new(text).text_style(egui::TextStyle::Name(style::CAPTION.into())).color(p.text_secondary)
            };
            ui.spacing_mut().item_spacing.x = space::XL;
            let Some(doc) = &self.doc else {
                let my_info = if self.locked() {
                    "My info: locked".to_string()
                } else {
                    format!("My info: {}", count(self.my_info.len(), "entry", "entries"))
                };
                ui.label(caption(my_info));
                ui.label(caption("Fully offline. Only your settings and My info are saved.".into()));
                return;
            };
            ui.label(caption(doc.name.clone()));
            for part in status_parts(doc) {
                ui.label(caption(part));
            }
            let hint = "Drag on the page to add a box. Click a box to remove it. Hold Space or press Ctrl+H to see the original.";
            // Only when it fits: F1 lists the same.
            let font = style::font(ui, style::CAPTION);
            let width = ui.painter().layout_no_wrap(hint.into(), font, p.text_secondary).size().x;
            if self.texture.is_some() && width + space::XL <= ui.available_width() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(caption(hint.into()));
                });
            }
        });
    }

    fn current_settings(&self) -> store::Settings {
        store::Settings {
            padding: self.padding,
            hide_length: self.hide_length,
            pdf: self.pdf_export,
            disabled_rules: self.enabled.iter().filter(|(_, on)| !**on).map(|(id, _)| id.to_string()).collect(),
        }
    }

    /// Saves the settings if they changed since the last save.
    fn save_settings(&mut self) {
        let now = self.current_settings();
        if now == self.saved_settings {
            return;
        }
        if let Some(dir) = &self.store_dir
            && let Err(e) = store::save_settings(dir, &now)
        {
            self.error = Some(e);
        }
        self.saved_settings = now;
    }

    fn toggle_my_info(&mut self) {
        if self.my_info_draft.is_none() && self.locked() {
            self.ask_unlock(UnlockFor::Editor);
            return;
        }
        self.touch_my_info();
        self.confirm_delete_my_info = false;
        self.my_info_keep_whole.clear();
        self.my_info_draft = match self.my_info_draft.take() {
            Some(_) => None,
            None => Some(self.my_info.clone()),
        };
    }

    /// Rebuilds detection with the saved My info and re-runs it on the open
    /// document, so new entries are found without opening it again. Returns
    /// how many My info items the document now has (`None`: no document).
    fn apply_my_info(&mut self) -> Option<usize> {
        self.registry = Registry::with_my_info(&self.my_info);
        self.enabled.entry(myinfo::RULE_ID).or_insert(true);
        let mut doc = self.doc.take()?;
        self.my_info_skipped = false;
        self.scanning();
        // New marks for the whole document: earlier ticks can't be put back.
        self.history.clear();
        doc.rescan(&self.registry, self.is_enabled());
        let found = doc.items.iter().filter(|i| i.m.rule_id == myinfo::RULE_ID).count();
        self.doc = Some(doc);
        self.invalidate_preview();
        Some(found)
    }

    fn save_my_info(&mut self, entries: Vec<Entry>) {
        let entries: Vec<Entry> = entries.iter().map(Entry::trimmed).filter(|e| !e.value.is_empty()).collect();
        let Some(dir) = self.store_dir.clone() else {
            self.error = Some("My info can't be saved: Windows didn't say where the AppData folder is.".into());
            return;
        };
        self.touch_my_info();
        match store::save_my_info(&dir, &entries, self.key()) {
            Ok(()) => {
                let saved = format!("My info saved ({} {}).", entries.len(), plural(entries.len(), "entry", "entries"));
                self.my_info = entries;
                self.my_info_draft = None;
                self.my_info_keep_whole.clear();
                self.info = Some(match self.apply_my_info() {
                    Some(n) => format!("{saved} Searched the open document again: {n} found."),
                    None => saved,
                });
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn delete_my_info(&mut self) {
        let result = self.store_dir.as_deref().map_or(Ok(()), store::delete_my_info);
        match result {
            Ok(()) => {
                self.my_info.clear();
                self.lock = Lock::Off;
                self.my_info_draft = None;
                self.my_info_error = None;
                self.confirm_delete_my_info = false;
                self.info = Some("My info deleted.".into());
                self.apply_my_info();
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The folder named in My info and Settings as where they are saved.
    /// The screenshot harness saves nothing, but shows a typical path.
    fn shown_store_dir(&self) -> Option<PathBuf> {
        #[cfg(feature = "harness")]
        if self.shots.is_some() {
            return Some(PathBuf::from(r"C:\Users\you\AppData\Roaming\ivred"));
        }
        self.store_dir.clone()
    }

    /// The My info editor: the only place values are shown in full.
    fn my_info_window(&mut self, ctx: &egui::Context) {
        let p = self.look.palette;
        let Some(mut draft) = self.my_info_draft.take() else { return };
        let (mut save, mut cancel, mut delete_all) = (false, false, false);
        let mut remove = None;
        let (mut split, mut keep_whole) = (None, None);
        let how = if self.protected() {
            ", encrypted with your password and for your Windows user (DPAPI)"
        } else {
            ", encrypted for your Windows user (DPAPI)"
        };
        let place = saved_in(self.shown_store_dir().as_deref(), "Your entries are", how);
        let id = egui::Id::unique("ivred-my-info");
        let ((), escape) = widgets::dialog(ctx, id, "My info", size::MY_INFO_WIDTH, |d| {
            d.body(|ui| {
                ui.add(
                    egui::Label::new(
                        "Your own details (names, address, usernames, numbers). They are always found and redacted, \
                         also with different case or spacing, in reverse order, and with a few OCR or typing errors.",
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{place} Values are shown in full only here; everywhere else they are masked."
                        ))
                        .text_style(egui::TextStyle::Name(style::CAPTION.into()))
                        .color(p.text_secondary),
                    )
                    .wrap(),
                );
                ui.add_space(space::M);
                if let Some(e) = &self.my_info_error {
                    ui.colored_label(p.critical, e);
                    ui.label("Delete everything to start a new list.");
                    return;
                }
                // Text pasted this frame: a single-line field joins its
                // lines with spaces, so keep it to split by line.
                let pasted: Option<zeroize::Zeroizing<String>> = ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Paste(t) => Some(zeroize::Zeroizing::new(t.clone())),
                        _ => None,
                    })
                });
                if draft.is_empty() {
                    widgets::card(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(space::S);
                            ui.label(
                                RichText::new("No entries yet")
                                    .text_style(egui::TextStyle::Name(style::BODY_STRONG.into())),
                            );
                            ui.label(
                                RichText::new(
                                    "Add your name, email addresses, phone numbers, address or usernames: one value \
                                     per entry.",
                                )
                                .color(p.text_secondary),
                            );
                            ui.add_space(space::S);
                        });
                    });
                    ui.add_space(space::M);
                } else {
                    // Column headings over the two fields.
                    let caption = |t: &str| {
                        RichText::new(t)
                            .text_style(egui::TextStyle::Name(style::CAPTION.into()))
                            .color(p.text_secondary)
                    };
                    ui.horizontal(|ui| {
                        let start = ui.cursor().left();
                        ui.label(caption("Label (optional)"));
                        let to_value = start + size::MY_INFO_LABEL_WIDTH + ui.spacing().item_spacing.x;
                        ui.add_space((to_value - ui.cursor().left()).max(0.0));
                        ui.label(caption("Value"));
                    });
                }
                for (i, e) in draft.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut *e.label)
                                    .hint_text("e.g. Name")
                                    .char_limit(myinfo::MAX_LABEL_LEN)
                                    .desired_width(size::MY_INFO_LABEL_WIDTH),
                            );
                            let value = ui.add(
                                egui::TextEdit::singleline(&mut *e.value)
                                    .hint_text("One value, e.g. Mario Rossi")
                                    .char_limit(myinfo::MAX_VALUE_LEN)
                                    .desired_width(size::MY_INFO_VALUE_WIDTH),
                            );
                            if value.changed()
                                && let Some(p) = &pasted
                                && let Some(v) = myinfo::mark_pasted_lines(&e.value, p)
                            {
                                e.value = v;
                            }
                            if widgets::icon_button(ui, icon::DELETE, "Delete this entry").clicked() {
                                remove = Some(i);
                            }
                        });
                        match e.problem() {
                            Some(problem) if !e.value.is_empty() => {
                                let text = format!("Not searched: this value is {problem}.");
                                widgets::info_bar(ui, Severity::Warning, None, &text, &[], false);
                            }
                            Some(_) => {}
                            None => {
                                let parts = myinfo::split_values(&e.value);
                                let kept = self.my_info_keep_whole.iter().any(|k| **k == *e.value);
                                if !parts.is_empty() && !kept {
                                    let text = format!(
                                        "This looks like {} values. Each entry is matched as a whole, so put one \
                                         value per entry.",
                                        parts.len()
                                    );
                                    let label = format!("Split into {} entries", parts.len());
                                    ui.add_space(space::XS);
                                    let actions = [label.as_str(), "Keep as one"];
                                    match widgets::info_bar(ui, Severity::Warning, None, &text, &actions, false).action
                                    {
                                        Some(0) => split = Some(i),
                                        Some(_) => keep_whole = Some(i),
                                        None => {}
                                    }
                                } else {
                                    let examples = myinfo::match_examples(&e.value, 4);
                                    let shown: Vec<&str> = examples.iter().map(|x| x.as_str()).collect();
                                    let typos =
                                        myinfo::typos_allowed(ivred::fold::normalize(e.value.trim()).0.chars().count());
                                    // Digits are never treated as typos.
                                    let more = match typos {
                                        _ if !e.value.chars().any(char::is_alphabetic) => String::new(),
                                        0 => String::new(),
                                        n => format!(" (also with up to {})", count(n as usize, "typo", "typos")),
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("Matches: {}…{more}", shown.join(", ")))
                                                .text_style(egui::TextStyle::Name(style::CAPTION.into()))
                                                .color(p.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                        }
                        ui.add_space(space::S);
                    });
                }
                let room = draft.len() < myinfo::MAX_ENTRIES;
                ui.add_enabled_ui(room, |ui| {
                    let add = widgets::button(ui, Some(icon::ADD), "Add entry", Kind::Standard)
                        .on_hover_text("One value per entry: a name, an email, a phone number…");
                    if add.clicked() {
                        draft.push(Entry::default());
                    }
                });
            });
            d.footer(|ui| {
                if self.confirm_delete_my_info {
                    ui.colored_label(p.critical, "Delete every entry and the saved file?");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::dialog_button(ui, None, "Keep", Kind::Standard).clicked() {
                            self.confirm_delete_my_info = false;
                        }
                        delete_all = widgets::dialog_button(ui, None, "Delete everything", Kind::Danger).clicked();
                    });
                    return;
                }
                if widgets::button(ui, None, "Delete everything…", Kind::DangerText).clicked() {
                    self.confirm_delete_my_info = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    cancel = widgets::dialog_button(ui, None, "Cancel", Kind::Standard).clicked();
                    let editable = self.my_info_error.is_none();
                    save = ui
                        .add_enabled_ui(editable, |ui| widgets::dialog_button(ui, None, "Save", Kind::Accent))
                        .inner
                        .clicked();
                });
            });
        });
        if escape {
            // Escape first backs out of the delete question, then cancels.
            if self.confirm_delete_my_info {
                self.confirm_delete_my_info = false;
            } else {
                cancel = true;
            }
        }
        if let Some(i) = split {
            let parts = myinfo::split_values(&draft[i].value);
            myinfo::split_entry(&mut draft, i, &parts);
        } else if let Some(i) = keep_whole {
            self.my_info_keep_whole.push(draft[i].value.clone());
        } else if let Some(i) = remove {
            draft.remove(i);
        }
        if delete_all {
            self.delete_my_info();
        } else if save {
            self.save_my_info(draft);
        } else if !cancel {
            self.my_info_draft = Some(draft);
        } else {
            self.confirm_delete_my_info = false;
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let p = self.look.palette;
        let mut rescan = false;
        let mut close = false;
        let id = egui::Id::unique("ivred-settings");
        let ((), escape) = widgets::dialog(ctx, id, "Settings", size::SETTINGS_WIDTH, |d| {
            d.body(|ui| self.settings_body(ui, &mut rescan, &p));
            d.footer(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = widgets::dialog_button(ui, None, "Close", Kind::Standard).clicked();
                });
            });
        });
        if close || escape {
            self.show_settings = false;
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_settings();
        }
        if rescan {
            self.rescan_open_doc();
        }
    }

    /// A rule was switched on or off: the open document is searched again,
    /// with new marks and a new undo history.
    fn rescan_open_doc(&mut self) {
        let Some(mut doc) = self.doc.take() else { return };
        self.scanning();
        self.history.clear();
        doc.rescan(&self.registry, self.is_enabled());
        self.doc = Some(doc);
        self.invalidate_preview();
    }

    /// Settings as Windows 11 lays them out: sections of cards, each
    /// setting's title and description beside its control.
    fn settings_body(&mut self, ui: &mut egui::Ui, rescan: &mut bool, p: &ivred::tokens::Palette) {
        let secondary = p.text_secondary;
        let switch = widgets::switch_width(ui);
        ui.spacing_mut().item_spacing.y = space::S;

        widgets::section(ui, "Detection", true);
        widgets::card(ui, |ui| {
            let about = "Untick one to stop looking for it. An open document is searched again.";
            widgets::setting_row(ui, "What to look for", Some((about, secondary)), 0.0, |_| {});
            ui.add_space(space::S);
            // Two columns, so the whole dialog fits a small window.
            let rules = self.registry.rules();
            let half = rules.len().div_ceil(2);
            egui::Grid::new("rules").num_columns(2).spacing([space::XL, space::XS]).show(ui, |ui| {
                for row in 0..half {
                    for rule in [rules.get(row), rules.get(row + half)].into_iter().flatten() {
                        let on = self.enabled.entry(rule.id()).or_insert(true);
                        let tip = "Untick to stop looking for this in documents (the open one is searched again)";
                        *rescan |= widgets::checkbox(ui, on, rule.label()).on_hover_text(tip).changed();
                    }
                    ui.end_row();
                }
            });
        });

        widgets::section(ui, "Boxes", false);
        widgets::card(ui, |ui| {
            let about = "Extra space around each black box, in pixels of the document.";
            widgets::setting_row(ui, "Padding around each box", Some((about, secondary)), size::NUMBER_WIDTH, |ui| {
                ui.add_sized(
                    Vec2::new(size::NUMBER_WIDTH, size::CONTROL_HEIGHT),
                    egui::DragValue::new(&mut self.padding).range(0.0..=store::MAX_PADDING).speed(0.1).suffix(" px"),
                )
                .on_hover_text("Drag sideways or double-click to type")
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, "Padding around each box"));
            });
            widgets::card_divider(ui);
            let about = "Widens each box to a fixed step (about four characters), or to the end of the line, so \
                         its width doesn't tell how long the hidden text is. Boxes may cover some neighbouring text.";
            widgets::setting_row(ui, "Hide length", Some((about, secondary)), switch, |ui| {
                widgets::switch(ui, &mut self.hide_length, "Hide length");
            });
        });

        widgets::section(ui, "PDF export", false);
        widgets::card(ui, |ui| {
            let about = "Higher is sharper and makes larger files.";
            widgets::setting_row(ui, "Resolution", Some((about, secondary)), 0.0, |_| {});
            ui.horizontal(|ui| {
                for dpi in flatten::DPIS {
                    widgets::radio_value(ui, &mut self.pdf_export.dpi, dpi, format!("{dpi} dpi"));
                }
            });
            widgets::card_divider(ui);
            let about = "Smaller per page stores text pages losslessly and scans or photos as JPEG.";
            widgets::setting_row(ui, "Page images", Some((about, secondary)), 0.0, |_| {});
            ui.horizontal(|ui| {
                for images in [flatten::PageImages::Auto, flatten::PageImages::Jpeg, flatten::PageImages::Lossless] {
                    widgets::radio_value(ui, &mut self.pdf_export.images, images, images.label());
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Each page is saved as an image, so text in the export can't be selected or searched, and the \
                     file may be larger than the original.",
                )
                .text_style(egui::TextStyle::Name(style::CAPTION.into()))
                .color(secondary),
            )
            .wrap(),
        );

        widgets::section(ui, "Privacy", false);
        widgets::card(ui, |ui| {
            let (color, status) = match self.capture {
                CaptureProtection::Excluded => (p.success, "On: screenshots and screen sharing don't see this window."),
                CaptureProtection::Blackout => (
                    p.caution,
                    "On (fallback): this Windows version is older than 10 2004, so captures show the window as a \
                     black rectangle instead of hiding it.",
                ),
                CaptureProtection::Off => (p.caution, "Off: screenshots and screen sharing can see this window."),
                CaptureProtection::Unavailable => (p.critical, "Not available: Windows refused capture protection."),
            };
            let title = "Hide this window from screenshots and screen sharing";
            let changed = widgets::setting_row(ui, title, Some((status, color)), switch, |ui| {
                widgets::switch(ui, &mut self.capture_on, title).changed()
            });
            if changed {
                self.capture = platform::set_capture_protection(self.hwnd, self.capture_on);
            }
            widgets::card_divider(ui);
            self.password_settings(ui);
        });
        #[cfg(feature = "harness")]
        if self.shots_scroll {
            ui.scroll_to_cursor(Some(Align::Max));
        }
        ui.add_space(space::S);
        let note = format!(
            "{} File names and document contents never are.",
            saved_in(self.shown_store_dir().as_deref(), "These settings are", "")
        );
        ui.add(
            egui::Label::new(
                RichText::new(note).text_style(egui::TextStyle::Name(style::CAPTION.into())).color(secondary),
            )
            .wrap(),
        );
    }

    /// Over an open document, a file dragged onto the window shows the
    /// drop zone: dropping opens it in place of the document.
    fn drop_overlay(&self, ctx: &egui::Context) {
        let p = self.look.palette;
        if self.doc.is_none() || !self.files_hovered(ctx) {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("ivred_drop")));
        let rect = ctx.content_rect();
        painter.rect_filled(rect, 0.0, p.bg.gamma_multiply(0.94));
        let zone = rect.shrink(space::XL);
        paint_drop_zone(&painter, zone, true, &p);
        let center = zone.center();
        let font = style::icon_font(ctx, size::DROP_ICON);
        let icon_y = center.y - space::XXL - space::L;
        painter.text(Pos2::new(center.x, icon_y), egui::Align2::CENTER_CENTER, icon::DOWNLOAD, font, p.accent);
        let font = ctx.global_style().text_styles[&egui::TextStyle::Name(style::TITLE.into())].clone();
        painter.text(center, egui::Align2::CENTER_CENTER, "Drop to open", font, p.text);
        let font = egui::TextStyle::Body.resolve(&ctx.global_style());
        let note = "It replaces the open document. Your marks and boxes on it are not kept.";
        let note_y = center.y + space::XL + space::S;
        painter.text(Pos2::new(center.x, note_y), egui::Align2::CENTER_CENTER, note, font, p.text_secondary);
    }

    /// A file is being dragged over the window.
    fn files_hovered(&self, ctx: &egui::Context) -> bool {
        #[cfg(feature = "harness")]
        if self.shots_drop {
            return true;
        }
        !ctx.input(|i| i.raw.hovered_files.is_empty())
    }

    /// What is running, for the band: a description and how far along it
    /// is (`None`: unknown).
    fn progress(&self) -> Option<(String, Option<f32>)> {
        let doc = self.doc.as_ref()?;
        if let Some(job) = &self.export_job {
            let n = (job.done + 1).min(job.total);
            let fraction = (job.total > 1).then(|| job.done as f32 / job.total as f32);
            let pages = doc.pdf().is_some();
            let (doing, check) = match job.what {
                Output::Export => ("Exporting", "Checking the export"),
                Output::Copy => ("Copying", "Checking the copy"),
            };
            let what = match (job.stage, pages) {
                (Stage::Writing, true) => format!("{doing}: page {n} of {}…", job.total),
                (Stage::Checking, true) => format!("{check}: page {n} of {}…", job.total),
                (Stage::Writing, false) => format!("{doing}…"),
                (Stage::Checking, false) => format!("{check}…"),
            };
            return Some((what, fraction));
        }
        if let Some(body) = doc.pdf() {
            let total = body.pages.len();
            let done = body.pages.iter().filter(|p| !matches!(p.state, PageState::Pending)).count();
            return (done < total)
                .then(|| (format!("Reading pages: {done} of {total}…"), Some(done as f32 / total as f32)));
        }
        doc.analysing().then(|| ("Reading text (OCR)…".to_string(), None))
    }

    /// Messages over the document: the last error or confirmation, then
    /// what couldn't be read in the open document.
    fn notices(&self) -> Vec<Notice> {
        let mut out = Vec::new();
        if let Some(e) = &self.error {
            out.push(Notice {
                severity: Severity::Error,
                title: None,
                message: e.clone(),
                dismiss: Some(Dismiss::Error),
            });
        }
        if let Some(info) = &self.info {
            out.push(Notice {
                severity: Severity::Success,
                title: None,
                message: info.clone(),
                dismiss: Some(Dismiss::Info),
            });
        }
        if let Some(doc) = &self.doc {
            out.extend(doc_problems(doc));
        }
        out
    }

    fn notice_bars(&mut self, ui: &mut egui::Ui, notices: Vec<Notice>) {
        for (i, n) in notices.iter().enumerate() {
            if i > 0 {
                ui.add_space(space::XS);
            }
            let out = widgets::info_bar(ui, n.severity, n.title.as_deref(), &n.message, &[], n.dismiss.is_some());
            match n.dismiss {
                Some(Dismiss::Error) if out.closed => self.error = None,
                Some(Dismiss::Info) if out.closed => self.info = None,
                _ => {}
            }
        }
    }

    /// No document: the whole window is the drop zone, with Open and Paste
    /// and the kinds of files that can be opened.
    fn empty_state(&mut self, ui: &mut egui::Ui) {
        let p = self.look.palette;
        let ctx = ui.ctx().clone();
        let hovered = self.files_hovered(&ctx);
        let zone = ui.available_rect_before_wrap().shrink2(Vec2::new(0.0, space::XS));
        paint_drop_zone(ui.painter(), zone, hovered, &p);
        let content_width = size::EMPTY_STATE_WIDTH.min(zone.width() - 2.0 * space::XL);
        let content = Rect::from_center_size(zone.center(), Vec2::new(content_width, size::EMPTY_STATE_HEIGHT));
        ui.scope_builder(egui::UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Center)), |ui| {
            let font = style::icon_font(&ctx, size::DROP_ICON);
            let color = if hovered { p.accent } else { p.text_secondary };
            ui.label(RichText::new(icon::DOWNLOAD.to_string()).font(font).color(color));
            ui.add_space(space::L);
            let title = if hovered { "Drop to open" } else { "Drop a file here to redact it" };
            ui.label(RichText::new(title).text_style(egui::TextStyle::Name(style::TITLE.into())).color(p.text));
            ui.add_space(space::S);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "IVRed finds personal data and secrets, marks them for you to review, then exports a \
                         blacked-out copy. Nothing leaves this computer.",
                    )
                    .color(p.text_secondary),
                )
                .halign(Align::Center)
                .wrap(),
            );
            ui.add_space(space::XL);
            let buttons = ui.horizontal(|ui| {
                // Centre the pair: egui lays out from the left.
                let open_w = widgets::button_width(ui, Some(icon::OPEN), "Open file");
                let paste_w = widgets::button_width(ui, Some(icon::PASTE), "Paste");
                let used = open_w + paste_w + ui.spacing().item_spacing.x;
                ui.add_space(((ui.available_width() - used) / 2.0).max(0.0));
                let open = widgets::button(ui, Some(icon::OPEN), "Open file", Kind::Standard)
                    .on_hover_text("Open a file (Ctrl+O)")
                    .on_hover_text("Open a file (Ctrl+O)");
                let paste = widgets::button(ui, Some(icon::PASTE), "Paste", Kind::Standard)
                    .on_hover_text("Paste text or an image from the clipboard (Ctrl+V)")
                    .on_hover_text("Paste text or an image from the clipboard (Ctrl+V)");
                (open.clicked(), paste.clicked())
            });
            let (open, paste) = buttons.inner;
            ui.add_space(space::XXL);
            let kinds = [
                ("Images", "PNG, JPG, WebP, BMP"),
                ("PDF", "Text, forms and scans"),
                ("Text", "TXT, MD, CSV, JSON, LOG"),
            ];
            ui.columns(kinds.len(), |cols| {
                for (col, (name, what)) in cols.iter_mut().zip(kinds) {
                    col.vertical_centered(|ui| {
                        ui.label(RichText::new(name).text_style(egui::TextStyle::Name(style::BODY_STRONG.into())));
                        ui.label(
                            RichText::new(what)
                                .text_style(egui::TextStyle::Name(style::CAPTION.into()))
                                .color(p.text_secondary),
                        );
                    });
                }
            });
            if open {
                self.open_dialog(&ctx);
            }
            if paste {
                self.paste(&ctx);
            }
        });
    }
}

/// Why a file can't be opened, with what can.
fn unsupported(name: &str) -> String {
    format!(
        "{name} can't be opened. IVRed opens images (PNG, JPG, WebP, BMP), PDFs and text files \
         (TXT, MD, CSV, JSON, LOG)."
    )
}

/// A message shown in an info bar over the document.
#[derive(Debug, PartialEq)]
struct Notice {
    severity: Severity,
    title: Option<String>,
    message: String,
    /// What closing it clears; `None`: it stays while the document is open.
    dismiss: Option<Dismiss>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dismiss {
    Error,
    Info,
}

/// What couldn't be read in a document: OCR that didn't run on an image,
/// PDF pages that couldn't be rendered or read.
fn doc_problems(doc: &Document) -> Vec<Notice> {
    let warning = |title: String, message: String| Notice {
        severity: Severity::Warning,
        title: Some(title),
        message,
        dismiss: None,
    };
    if let Some(body) = doc.image() {
        if let OcrState::Failed(e) = &body.ocr {
            return vec![warning("Text in this image wasn't read.".into(), e.to_string())];
        }
        return Vec::new();
    }
    let Some(body) = doc.pdf() else { return Vec::new() };
    let failed: Vec<String> = body
        .pages
        .iter()
        .enumerate()
        .filter_map(|(i, page)| match &page.state {
            PageState::Failed(e) => Some(format!("Page {}: {e}", i + 1)),
            PageState::Done { ocr: OcrState::Failed(e), .. } => Some(format!("Page {}: {e}", i + 1)),
            _ => None,
        })
        .collect();
    if failed.is_empty() {
        return Vec::new();
    }
    let title = format!("{} couldn't be read.", count(failed.len(), "page", "pages"));
    vec![warning(title, format!("{} Check by eye and box anything sensitive by hand.", failed.join(" ")))]
}

/// The dashed outline of the drop zone; accent and tinted while a file is
/// dragged over it.
fn paint_drop_zone(painter: &egui::Painter, rect: Rect, active: bool, p: &Palette) {
    painter.rect_filled(rect, radius::OVERLAY, if active { p.selection } else { p.surface });
    let color = if active { p.accent } else { p.control_stroke };
    let width = if active { 2.0 } else { 1.0 };
    let points = rounded_rect_points(rect, f32::from(radius::OVERLAY));
    let (dash, gap) = size::DROP_DASH;
    painter.extend(egui::Shape::dashed_line(&points, Stroke::new(width, color), dash, gap));
}

/// The outline of a rounded rectangle as a closed polyline.
fn rounded_rect_points(rect: Rect, r: f32) -> Vec<Pos2> {
    use std::f32::consts::FRAC_PI_2;
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -FRAC_PI_2),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0),
        (Pos2::new(rect.left() + r, rect.bottom() - r), FRAC_PI_2),
        (Pos2::new(rect.left() + r, rect.top() + r), 2.0 * FRAC_PI_2),
    ];
    let mut points = vec![Pos2::new(rect.left() + r, rect.top())];
    for (c, start) in corners {
        for k in 0..=6 {
            let a = start + FRAC_PI_2 * k as f32 / 6.0;
            points.push(c + r * Vec2::new(a.cos(), a.sin()));
        }
    }
    points.push(points[0]);
    points
}

/// Uploads the image for display, downscaled if it exceeds the GPU's
/// texture size limit (boxes are positioned in original pixels regardless).
fn upload_texture(ctx: &egui::Context, img: &Rgba) -> TextureHandle {
    let max = ctx.input(|i| i.max_texture_side) as u32;
    let color = if img.width <= max && img.height <= max {
        egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.pixels)
    } else {
        let s = max as f32 / img.width.max(img.height) as f32;
        let (w, h) = (((img.width as f32 * s) as u32).max(1), ((img.height as f32 * s) as u32).max(1));
        let view = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(img.width, img.height, &img.pixels[..])
            .expect("buffer matches dimensions");
        let small = zeroize::Zeroizing::new(
            image::imageops::resize(&view, w, h, image::imageops::FilterType::Triangle).into_raw(),
        );
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &small)
    };
    ctx.load_texture("ivred-image", color, TextureOptions::LINEAR)
}

impl eframe::App for IvredApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.look.update(&ctx);
        #[cfg(feature = "harness")]
        self.shots_before(&ctx);
        self.poll_ocr();
        self.poll_pages();
        self.poll_export();
        self.auto_lock(&ctx);
        self.handle_input(&ctx);

        let bg = self.look.palette.bg;
        let margin = |top: f32, bottom: f32| Margin {
            left: space::M as i8,
            right: space::M as i8,
            top: top as i8,
            bottom: bottom as i8,
        };
        egui::Panel::top("toolbar")
            .frame(egui::Frame::new().fill(bg).inner_margin(margin(space::S, space::S)))
            .show_separator_line(false)
            .show(ui, |ui| self.toolbar(ui));
        if self.doc.is_some() {
            egui::Panel::top("band")
                .frame(egui::Frame::new().fill(bg).inner_margin(margin(0.0, space::S)))
                .show_separator_line(false)
                .show(ui, |ui| self.band(ui));
        }
        let notices = self.notices();
        if !notices.is_empty() {
            egui::Panel::top("notices")
                .frame(egui::Frame::new().fill(bg).inner_margin(margin(0.0, space::S)))
                .show_separator_line(false)
                .show(ui, |ui| self.notice_bars(ui, notices));
        }
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        let p = self.look.palette;
        if self.doc.is_some() {
            egui::Panel::right("marks")
                .default_size(size::MARKS_PANEL_WIDTH)
                .size_range(marks_panel_range(ctx.content_rect().width()))
                .frame(egui::Frame::new().fill(bg).inner_margin(margin(0.0, space::S)))
                .show_separator_line(false)
                .show(ui, |ui| {
                    // The list sits on a card, like the band.
                    egui::Frame::new()
                        .fill(p.surface)
                        .stroke(Stroke::new(1.0, p.stroke))
                        .corner_radius(radius::OVERLAY)
                        .inner_margin(Margin::same(space::L as i8))
                        .show(ui, |ui| {
                            ui.set_min_size(ui.available_size());
                            ui.with_layout(Layout::top_down(Align::Min), |ui| self.marks_panel(ui));
                        });
                });
        }
        egui::CentralPanel::default_margins().show(ui, |ui| self.preview_area(ui));

        self.settings_window(&ctx);
        self.my_info_window(&ctx);
        self.password_dialog(&ctx);
        self.unlock_dialog(&ctx);
        self.shortcuts_dialog(&ctx);
        self.live_picker_dialog(&ctx);
        self.live_window(&ctx);
        self.confirm_dialog(&ctx);
        self.blocked_dialog(&ctx);
        self.drop_overlay(&ctx);
        self.look.focus_ring(&ctx);
        // Everything changed this frame is one undo step.
        self.history.observe(self.doc.as_ref());

        #[cfg(feature = "harness")]
        if let Some(demo) = &mut self.demo {
            let ocr_done =
                self.doc.as_ref().is_some_and(|d| (d.image().is_some() || d.pdf().is_some()) && !d.analysing());
            demo.after_frame(&ctx, ocr_done, self.export_job.is_some());
        }
        #[cfg(feature = "harness")]
        if let Some(shots) = &mut self.shots {
            let busy = self.doc.as_ref().is_some_and(Document::analysing) || self.export_job.is_some();
            shots.after_frame(&ctx, busy && !self.shots_frozen);
        }
    }

    #[cfg(feature = "harness")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(demo) = &mut self.demo {
            demo.input(ctx, raw_input);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.close_doc();
    }
}

/// `one` for 1, `many` otherwise ("entry", "entries").
fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

/// The number and the noun: "1 entry", "3 entries".
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "<what> saved in <folder><how>.", or why nothing can be saved.
fn saved_in(dir: Option<&Path>, what: &str, how: &str) -> String {
    match dir {
        Some(d) => format!("{what} saved in {}{how}.", d.display()),
        None => format!("{what} not saved: Windows didn't say where the AppData folder is."),
    }
}

/// A Segoe Fluent Icons glyph at icon size, as a non-interactive element.
/// A dialog row's text, wrapped short of the Show button at its right
/// (when `show`), so the button never covers it.
fn wrapped(ui: &mut egui::Ui, job: LayoutJob, show: bool) {
    let button = if show { widgets::button_width(ui, None, "Show") + ui.spacing().item_spacing.x } else { 0.0 };
    let width = (ui.available_width() - button).max(size::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.add(egui::Label::new(job).wrap());
    });
}

fn glyph(ui: &mut egui::Ui, glyph: char, color: Color32) {
    let font = style::icon_font(ui.ctx(), ivred::tokens::text::ICON);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(font.size), Sense::hover());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, font, color);
}

/// A mark state's legend swatch of `size` (width, height).
fn swatch(ui: &mut egui::Ui, state: MarkState, p: &Palette, text_doc: bool, size: (f32, f32)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size.0, size.1), Sense::hover());
    paint::swatch(ui.painter(), rect, state, p, text_doc);
}

/// One count in the band: swatch, number and label, as a warning (caution
/// colours and icon) when `warn`.
fn band_chip(
    ui: &mut egui::Ui,
    p: &Palette,
    state: MarkState,
    n: usize,
    label: &str,
    warn: bool,
    text_doc: bool,
) -> egui::Response {
    let mut frame = egui::Frame::new()
        .corner_radius(radius::CONTROL)
        .inner_margin(Margin::symmetric(space::M as i8, space::S as i8));
    if warn {
        frame = frame.fill(p.caution_bg);
        if p.mode == Mode::HighContrast {
            frame = frame.stroke(Stroke::new(1.0, p.caution));
        }
    }
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                swatch(ui, state, p, text_doc, size::SWATCH);
                let (number, words) = if warn { (p.caution, p.caution) } else { (p.text, p.text_secondary) };
                let mut job = LayoutJob::default();
                let body = egui::TextStyle::Body.resolve(ui.style());
                job.append(&n.to_string(), 0.0, TextFormat::simple(style::font(ui, style::SUBTITLE), number));
                let label = if label.is_empty() { String::new() } else { format!(" {label}") };
                job.append(&label, 0.0, TextFormat { valign: Align::Center, ..TextFormat::simple(body, words) });
                ui.label(job);
                if warn {
                    glyph(ui, icon::WARNING, p.caution);
                }
            });
        })
        .response
}

/// How wide the Marks panel may be: at most a share of the window, so a
/// narrow window keeps the page readable.
fn marks_panel_range(window: f32) -> egui::Rangef {
    let most = (window * size::MARKS_PANEL_SHARE).max(size::MARKS_PANEL_MIN_WIDTH);
    egui::Rangef::new(size::MARKS_PANEL_MIN_WIDTH, most)
}

/// Whether a band count keeps its words ("1 to check"): always for a
/// warning, otherwise only when the band is wide enough.
fn chip_words(band_width: f32, warn: bool) -> bool {
    warn || band_width >= size::BAND_WORDS_WIDTH
}

/// What the status bar says about a document after its name.
fn status_parts(doc: &Document) -> Vec<String> {
    let boxes = |n: usize| count(n, "manual box", "manual boxes");
    let mut parts = if let Some(b) = doc.image() {
        vec![format!("{} × {} px", b.image.width, b.image.height), boxes(b.manual.len())]
    } else if let Some(b) = doc.pdf() {
        vec![count(b.pages.len(), "page", "pages"), boxes(b.pages.iter().map(|p| p.manual.len()).sum())]
    } else if let Some(t) = doc.text() {
        vec![count(t.lines().count(), "line", "lines")]
    } else {
        Vec::new()
    };
    let languages = ocr_languages(doc);
    if !languages.is_empty() {
        parts.push(format!("OCR language: {}", languages.join(", ")));
    }
    parts
}

/// The languages OCR read the document in, once known (several when PDF
/// pages differ).
fn ocr_languages(doc: &Document) -> Vec<&str> {
    fn done(s: &OcrState) -> Option<&str> {
        match s {
            OcrState::Done { language, .. } if !language.is_empty() => Some(language.as_str()),
            _ => None,
        }
    }
    let mut languages: Vec<&str> = if let Some(b) = doc.image() {
        done(&b.ocr).into_iter().collect()
    } else if let Some(b) = doc.pdf() {
        b.pages
            .iter()
            .filter_map(|p| match &p.state {
                PageState::Done { ocr, .. } => done(ocr),
                _ => None,
            })
            .collect()
    } else {
        Vec::new()
    };
    languages.sort_unstable();
    languages.dedup();
    languages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_panel_leaves_most_of_a_narrow_window_to_the_page() {
        // The minimum window: the panel takes at most 40%.
        let narrow = marks_panel_range(720.0);
        assert!(narrow.max <= 720.0 * 0.4 + 0.5);
        assert!(narrow.min <= narrow.max);
        // A wide window still fits the default width.
        assert!(marks_panel_range(1280.0).contains(size::MARKS_PANEL_WIDTH));
        // Never below the minimum, however small the window.
        assert_eq!(marks_panel_range(300.0).max, size::MARKS_PANEL_MIN_WIDTH);
    }

    #[test]
    fn warning_counts_keep_their_words_when_narrow() {
        let narrow = 720.0 - 2.0 * space::L;
        assert!(chip_words(narrow, true), "1 to check / 1 not read stay");
        assert!(!chip_words(narrow, false), "plain counts drop their words");
        assert!(chip_words(size::BAND_WORDS_WIDTH, false));
    }

    #[test]
    fn counts_use_the_singular_for_one() {
        assert_eq!(count(0, "page", "pages"), "0 pages");
        assert_eq!(count(1, "page", "pages"), "1 page");
        assert_eq!(count(2, "manual box", "manual boxes"), "2 manual boxes");
    }

    #[test]
    fn status_bar_counts_pages_and_boxes() {
        let img = Rgba { width: 1100, height: 640, pixels: zeroize::Zeroizing::new(vec![0; 1100 * 640 * 4]) };
        let mut doc = Document::from_image("a.png".into(), img, Vec::new());
        assert_eq!(status_parts(&doc), ["1100 × 640 px", "0 manual boxes"]);
        doc.manual_mut().unwrap().push(PixelRect::new(1.0, 1.0, 5.0, 5.0));
        assert_eq!(status_parts(&doc), ["1100 × 640 px", "1 manual box"]);
        let ocr =
            ivred::ocr::OcrPage { language: "it-IT".into(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() };
        doc.set_ocr_result(Ok(ocr), &Registry::with_default_rules(), |_| true);
        assert_eq!(status_parts(&doc), ["1100 × 640 px", "1 manual box", "OCR language: it-IT"]);
        let text = zeroize::Zeroizing::new("one line".to_string());
        let doc = Document::from_text("a.txt".into(), text, &Registry::with_default_rules(), |_| true);
        assert_eq!(status_parts(&doc), ["1 line"]);
    }

    #[test]
    fn unread_images_and_pages_get_a_warning() {
        let img = Rgba { width: 10, height: 10, pixels: zeroize::Zeroizing::new(vec![0; 10 * 10 * 4]) };
        let mut doc = Document::from_image("a.png".into(), img, Vec::new());
        assert!(doc_problems(&doc).is_empty(), "nothing to say while reading");
        doc.set_ocr_result(Err(OcrError::NoLanguage), &Registry::with_default_rules(), |_| true);
        let problems = doc_problems(&doc);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].severity, Severity::Warning);
        assert_eq!(problems[0].title.as_deref(), Some("Text in this image wasn't read."));
        assert!(problems[0].message.contains("Optical character recognition"));
        assert_eq!(problems[0].dismiss, None, "stays while the document is open");
    }

    #[test]
    fn unsupported_files_say_what_opens() {
        let m = unsupported("report.docx");
        assert!(m.starts_with("report.docx can't be opened."));
        for kind in ["PNG", "PDFs", "TXT"] {
            assert!(m.contains(kind), "{m}");
        }
    }

    #[test]
    fn drop_zone_outline_is_closed_and_inside() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(300.0, 200.0));
        let points = rounded_rect_points(rect, 8.0);
        assert_eq!(points.first(), points.last());
        assert!(points.iter().all(|q| rect.expand(0.01).contains(*q)));
    }

    #[test]
    fn saved_in_names_the_real_folder() {
        let dir = Path::new("D:/profiles/someone/ivred");
        assert_eq!(
            saved_in(Some(dir), "These settings are", ""),
            "These settings are saved in D:/profiles/someone/ivred."
        );
        assert!(saved_in(None, "Your entries are", "").contains("not saved"));
    }
}
