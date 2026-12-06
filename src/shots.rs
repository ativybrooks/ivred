//! Screenshots of every screen, for design review. Harness builds only
//! (`--features harness`), so it never exists in release builds.
//!
//! `ivred --shots <out_dir> --theme light|dark|hc [--image F] [--review F] [--text F] [--pdf F]`
//! opens each fake input in turn (after the `--review` image, whose marks
//! need a look, a mark selected and the Export confirm step), plus the My info editor (with fake
//! entries) and Settings, and saves `<out_dir>/<theme>-<screen>.png` at
//! 1280 × 800 physical pixels. High contrast uses Windows' Aquatic theme.
//! Nothing of the user's saved settings or My info is shown or saved:
//! fake entries and default settings replace them, and there is no store
//! folder. `tools/make_shots.py` drives this.

use eframe::egui::{self, ColorImage, Vec2, ViewportCommand};
use ivred::myinfo::Entry;
use ivred::platform::Appearance;
use ivred::tokens::WINDOWS_HIGH_CONTRAST;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

const SIZE: Vec2 = Vec2::new(1280.0, 800.0);
/// The smallest window (see `main.rs`), for the narrow screen.
const NARROW: Vec2 = Vec2::new(720.0, 500.0);
/// Seconds of idle before a capture: layout, textures and window fade-in
/// animations settle.
const SETTLE: f64 = 0.8;

/// What a screen needs the app to do first.
#[derive(Clone, Debug)]
pub enum Setup {
    Close,
    Open(PathBuf),
    /// The Export confirm step, for the document opened before.
    Confirm,
    /// The first mark needing a look selected in the Marks list, with
    /// keyboard focus.
    Select,
    /// A file dragged over the window.
    Drop,
    /// The file opened, still being read (frozen there).
    Reading(PathBuf),
    /// The file opened, and OCR found no language installed.
    OcrFailed(PathBuf),
    /// An error message.
    Error(String),
    /// The confirmation after an export.
    Saved,
    /// An export being checked (frozen there).
    Exporting,
    /// The export blocked: a ticked value still readable.
    Blocked,
    MyInfo,
    Settings,
    /// My info protected and locked, then the file opened: the prompt.
    Unlock(PathBuf),
    /// As `Unlock`, with My info skipped for the document.
    Skipped(PathBuf),
    /// Settings, setting a My info password.
    Password,
    /// Settings scrolled to the password switch, with a password set.
    Protected,
    /// The document opened before, as if Space were held.
    Peek,
    /// The document opened before, with Show original on.
    Original,
    /// The document opened before, with two detection rules switched off.
    RulesOff,
    /// The document opened before, in the smallest window.
    Narrow,
    /// The keyboard shortcuts dialog.
    Shortcuts,
    /// The My info editor with no entries.
    MyInfoEmpty,
}

pub struct Shots {
    pub theme: String,
    screens: Vec<(&'static str, Setup)>,
    current: usize,
    applied: bool,
    /// When the app last was busy (or the screen was set up).
    idle_since: f64,
    warmup: u32,
    /// Set when the requested screenshot has arrived: the screen must not
    /// change before then (the capture comes from a later frame).
    captured: Arc<AtomicBool>,
    closing: Option<u32>,
    tx: Option<mpsc::Sender<(String, Arc<ColorImage>)>>,
    writer: Option<JoinHandle<()>>,
}

/// Fake My info entries for the editor screenshot.
pub fn fake_my_info() -> Vec<Entry> {
    vec![
        Entry::new("Name", "Giulia Ferraresi"),
        Entry::new("Phone", "+39 347 555 0192"),
        Entry::new("Email", "giulia.ferraresi@example.com"),
        Entry::new("", "Via dei Tigli 14; 40123 Bologna"),
    ]
}

impl Shots {
    /// `Some` when the command line starts with `--shots`.
    pub fn from_args() -> Option<Self> {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).is_none_or(|a| a != "--shots") {
            return None;
        }
        let usage =
            "usage: ivred --shots <out_dir> --theme light|dark|hc [--image F] [--review F] [--text F] [--pdf F]";
        let Some(out) = args.get(2).map(PathBuf::from) else {
            eprintln!("{usage}");
            std::process::exit(2);
        };
        let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let theme = opt("--theme").unwrap_or_else(|| "light".into());
        let mut screens = vec![("empty", Setup::Close), ("drop", Setup::Drop)];
        for (flag, name) in [("--image", "image"), ("--review", "review"), ("--text", "text"), ("--pdf", "pdf")] {
            if let Some(f) = opt(flag) {
                let path = std::path::absolute(f).expect("valid path");
                screens.push((name, Setup::Open(path.clone())));
                if name == "image" {
                    screens.push(("error", Setup::Error("report.docx can't be opened. IVRed opens images (PNG, JPG, WebP, BMP), PDFs and text files (TXT, MD, CSV, JSON, LOG).".into())));
                }
                if name == "review" {
                    screens.push(("peek", Setup::Peek));
                    screens.push(("original", Setup::Original));
                    screens.push(("rules-off", Setup::RulesOff));
                    screens.push(("selected", Setup::Select));
                    screens.push(("confirm", Setup::Confirm));
                    screens.push(("exporting", Setup::Exporting));
                    screens.push(("blocked", Setup::Blocked));
                    screens.push(("saved", Setup::Saved));
                    screens.push(("drop-open", Setup::Drop));
                    screens.push(("narrow", Setup::Narrow));
                    screens.push(("reading", Setup::Reading(path.clone())));
                    screens.push(("ocr-failed", Setup::OcrFailed(path.clone())));
                    screens.push(("unlock", Setup::Unlock(path.clone())));
                    screens.push(("skipped", Setup::Skipped(path)));
                }
            }
        }
        screens.push(("shortcuts", Setup::Shortcuts));
        screens.push(("myinfo", Setup::MyInfo));
        screens.push(("myinfo-empty", Setup::MyInfoEmpty));
        screens.push(("settings", Setup::Settings));
        screens.push(("password", Setup::Password));
        screens.push(("protected", Setup::Protected));
        std::fs::create_dir_all(&out).expect("create shots dir");

        let (tx, rx) = mpsc::channel::<(String, Arc<ColorImage>)>();
        let writer = std::thread::spawn(move || {
            for (name, img) in rx {
                let [w, h] = img.resolution();
                let buf = image::RgbaImage::from_raw(w as u32, h as u32, img.as_raw().to_vec()).expect("frame size");
                buf.save(out.join(format!("{name}.png"))).expect("write shot");
            }
        });
        Some(Self {
            theme,
            screens,
            current: 0,
            applied: false,
            idle_since: 0.0,
            warmup: 0,
            captured: Arc::new(AtomicBool::new(true)),
            closing: None,
            tx: Some(tx),
            writer: Some(writer),
        })
    }

    /// The fixed appearance for `--theme`.
    pub fn appearance(&self) -> Appearance {
        let high_contrast = (self.theme == "hc").then_some(WINDOWS_HIGH_CONTRAST[0].1);
        Appearance { dark: self.theme == "dark", high_contrast, text_scale: 1.0 }
    }

    /// Before the frame: sizes the window, then returns the setup for the
    /// next screen once (the app applies it).
    pub fn before_frame(&mut self, ctx: &egui::Context) -> Option<Setup> {
        ctx.request_repaint();
        if !self.captured.load(Ordering::SeqCst) {
            return None;
        }
        if let Some(n) = &mut self.closing {
            *n += 1;
            if *n > 4 {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            return None;
        }
        let native = ctx.native_pixels_per_point().unwrap_or(1.0);
        let size = match self.screens.get(self.current) {
            Some((_, Setup::Narrow)) => NARROW,
            _ => SIZE,
        };
        if self.warmup < 400 && (ctx.content_rect().size() - size).length() > 0.5 {
            ctx.set_zoom_factor(1.0 / native);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            self.warmup += 1;
            return None;
        }
        let (_, setup) = self.screens.get(self.current)?;
        if self.applied {
            return None;
        }
        self.applied = true;
        self.idle_since = ctx.input(|i| i.time);
        Some(setup.clone())
    }

    /// After the frame: captures the screen once the app is idle.
    pub fn after_frame(&mut self, ctx: &egui::Context, busy: bool) {
        if self.closing.is_some() || !self.applied || !self.captured.load(Ordering::SeqCst) {
            return;
        }
        let Some((name, _)) = self.screens.get(self.current) else {
            self.closing = Some(0);
            return;
        };
        let now = ctx.input(|i| i.time);
        if busy {
            self.idle_since = now;
            return;
        }
        if now - self.idle_since < SETTLE {
            return;
        }
        let file = format!("{}-{name}", self.theme);
        let tx = self.tx.clone();
        let captured = self.captured.clone();
        captured.store(false, Ordering::SeqCst);
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
            if let Some(tx) = tx {
                let _ = tx.send((file, img));
            }
            captured.store(true, Ordering::SeqCst);
        })));
        self.current += 1;
        self.applied = false;
        if self.current == self.screens.len() {
            self.closing = Some(0);
        }
    }
}

impl Drop for Shots {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        println!("shots: {} screens", self.current);
    }
}
